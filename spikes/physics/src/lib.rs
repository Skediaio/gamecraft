//! The physics spike of the M4 proposal (`docs/design/physics.md`).
//!
//! One rigid-body scene ([`scene`]), stepped at the engine's fixed step, with the pose of
//! every body hashed bit for bit at every checkpoint: boxes drop onto a bumpy triangle-mesh
//! ground beside a tilted slab and a block, tumble, bounce and pile up for 600 ticks. The same
//! code runs natively (x86_64, SSE) and as wasm32 in Node; when the two reports agree at every
//! checkpoint, the library is deterministic across the two targets, which is what AGENTS.md
//! rules 3 and 10 ask of it.
//!
//! The library is a backend behind one trait ([`Backend`]): Rapier (`rapier-f32`, `rapier-f64`,
//! `strict` for its `enhanced-determinism`) or Box3D (`box3d`, `double` for its large-world
//! mode). The scene is built with sums, products and square roots only, never with a sine or a
//! cosine: the input must be the same bits on every target, or a difference says nothing about
//! the solver.
//!
//! Not a workspace member, not part of the engine, and no engine crate depends on it.

#[cfg(all(feature = "rapier-f32", feature = "rapier-f64"))]
compile_error!("enable `rapier-f32` or `rapier-f64`, not both");
#[cfg(all(any(feature = "rapier-f32", feature = "rapier-f64"), feature = "box3d"))]
compile_error!("enable one backend: `rapier-f32`, `rapier-f64` or `box3d`");
#[cfg(not(any(feature = "rapier-f32", feature = "rapier-f64", feature = "box3d")))]
compile_error!("enable a backend: `rapier-f32`, `rapier-f64` or `box3d`");
#[cfg(all(feature = "double", not(feature = "box3d")))]
compile_error!("`double` is the large-world mode of `box3d`");

#[cfg(target_family = "wasm")]
mod wasm;

/// Rapier, whichever scalar: the same API in `rapier3d` and `rapier3d-f64`.
#[cfg(feature = "rapier-f32")]
pub use rapier3d as rapier;
#[cfg(feature = "rapier-f64")]
pub use rapier3d_f64 as rapier;

pub mod backend;
#[cfg(feature = "box3d")]
mod box3d_backend;
#[cfg(any(feature = "rapier-f32", feature = "rapier-f64"))]
mod rapier_backend;
pub mod scene;

pub use backend::{Backend, BodyState, Penetration};

/// The library under test, by the backend features.
#[cfg(feature = "box3d")]
pub use box3d_backend::Box3d as Active;
#[cfg(any(feature = "rapier-f32", feature = "rapier-f64"))]
pub use rapier_backend::Rapier as Active;

/// The engine's fixed step, `gamecraft_sim::TICK_HZ`.
pub const TICK_HZ: f64 = 60.0;
/// Ticks a report steps: ten seconds.
pub const TICKS: u64 = 600;
/// A checkpoint every this many ticks, as `gamecraft-wasmcheck` hashes every 60.
pub const EVERY: u64 = 60;
/// Bodies of the standard scene.
pub const BODIES: u32 = 200;

/// FNV-1a over the bytes of the state: the same function on every target.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x100_0000_01b3);
        }
    }

    fn bool(&mut self, v: bool) {
        self.u64(u64::from(v));
    }
}

/// The poses at one checkpoint: the tick and two hashes, over the poses (the task's) and
/// over the poses with the velocities and the sleeping flags (the finer one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Checkpoint {
    /// The tick.
    pub tick: u64,
    /// FNV-1a over the bits of every body's translation and rotation, in index order.
    pub pose: u64,
    /// The same with the linear and angular velocities and the sleeping flag of each body.
    pub full: u64,
}

/// The state at the end of a run: what the bodies do and how deep they interpenetrate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndState {
    /// Dynamic bodies asleep.
    pub sleeping: usize,
    /// The largest linear speed, metres per second.
    pub max_speed_mps: f64,
    /// The interpenetration, when the library tells.
    pub penetration: Option<Penetration>,
}

/// Step times of a native run: wasm has no clock and the Node driver times the call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// Steps timed.
    pub steps: u64,
    /// Their sum.
    pub total_ms: f64,
    /// Their mean.
    pub mean_ms: f64,
    /// The slowest.
    pub max_ms: f64,
}

/// What a run reports.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Dynamic bodies.
    pub bodies: usize,
    /// One per checkpoint, in tick order.
    pub checkpoints: Vec<Checkpoint>,
    /// The state after the last tick.
    pub end: EndState,
    /// The step times, natively.
    pub timing: Option<Timing>,
    /// One line per checkpoint when dumped: every body's bits, to find a first difference.
    pub dump: Vec<String>,
}

fn hash_bodies(bodies: &[BodyState], with_velocity: bool) -> u64 {
    let mut hash = Fnv::new();
    hash.u64(bodies.len() as u64);
    for body in bodies {
        for v in body.pose {
            hash.u64(v);
        }
        if with_velocity {
            for v in body.velocity {
                hash.u64(v);
            }
            hash.bool(body.sleeping);
        }
    }
    hash.0
}

/// One line of a dump: every dynamic body's translation and rotation as bits, by index.
fn dump_line(bodies: &[BodyState], tick: u64) -> String {
    let mut line = format!("{{\"tick\":{tick},\"bodies\":[");
    for (n, body) in bodies.iter().enumerate() {
        if n > 0 {
            line.push(',');
        }
        line.push_str(&format!("[{}", body.index));
        for v in body.pose {
            line.push_str(&format!(",\"{v:x}\""));
        }
        line.push(']');
    }
    line.push_str("]}");
    line
}

#[cfg(not(target_family = "wasm"))]
fn now() -> Option<std::time::Instant> {
    Some(std::time::Instant::now())
}

#[cfg(target_family = "wasm")]
fn now() -> Option<std::time::Instant> {
    None
}

fn end_state(bodies: &[BodyState], penetration: Option<Penetration>) -> EndState {
    EndState {
        sleeping: bodies.iter().filter(|body| body.sleeping).count(),
        max_speed_mps: bodies.iter().map(|body| body.speed_mps).fold(0.0, f64::max),
        penetration,
    }
}

/// Steps the scene of `bodies` boxes for `ticks` ticks, hashing every `every` ticks and at
/// tick 0, and returns the checkpoints, the end state, the step times (natively) and, when
/// `dump`, every body's bits at each checkpoint.
pub fn run(
    bodies: u32,
    origin_m: f64,
    ticks: u64,
    every: u64,
    dump: bool,
) -> Result<Outcome, String> {
    let mut backend = Active::build(&scene::scene(bodies, origin_m))?;
    let mut outcome = Outcome {
        bodies: backend.bodies().len(),
        checkpoints: Vec::new(),
        end: EndState {
            sleeping: 0,
            max_speed_mps: 0.0,
            penetration: None,
        },
        timing: None,
        dump: Vec::new(),
    };
    let (mut steps, mut total, mut slowest) = (0u64, 0.0f64, 0.0f64);
    for tick in 0..=ticks {
        if every > 0 && tick % every == 0 {
            let bodies = backend.bodies();
            outcome.checkpoints.push(Checkpoint {
                tick,
                pose: hash_bodies(&bodies, false),
                full: hash_bodies(&bodies, true),
            });
            if dump {
                outcome.dump.push(dump_line(&bodies, tick));
            }
        }
        if tick < ticks {
            let started = now();
            backend.step();
            if let Some(started) = started {
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                steps += 1;
                total += ms;
                slowest = slowest.max(ms);
            }
        }
    }
    if steps > 0 {
        outcome.timing = Some(Timing {
            steps,
            total_ms: total,
            mean_ms: total / steps as f64,
            max_ms: slowest,
        });
    }
    outcome.end = end_state(&backend.bodies(), backend.penetration());
    Ok(outcome)
}

/// A JSON string with only the characters JSON escapes.
fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The report of an outcome as JSON: what ran, the checkpoints, the end state, the times.
pub fn report_json(outcome: &Outcome, origin_m: f64) -> String {
    let mut out = String::new();
    out.push_str("{\"library\":");
    json_string(
        &mut out,
        &format!("{} {}", Active::LIBRARY, Active::version()),
    );
    out.push_str(",\"scalar\":");
    json_string(&mut out, Active::SCALAR);
    out.push_str(",\"determinism\":");
    json_string(&mut out, Active::DETERMINISM);
    out.push_str(&format!(",\"substeps\":{}", Active::SUBSTEPS));
    out.push_str(&format!(",\"dt_hz\":{TICK_HZ}"));
    out.push_str(&format!(",\"bodies\":{}", outcome.bodies));
    out.push_str(&format!(",\"origin_m\":{origin_m}"));
    out.push_str(",\"checkpoints\":[");
    for (n, checkpoint) in outcome.checkpoints.iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "[{},\"{:016x}\",\"{:016x}\"]",
            checkpoint.tick, checkpoint.pose, checkpoint.full
        ));
    }
    let end = outcome.end;
    out.push_str(&format!(
        "],\"end\":{{\"sleeping\":{},\"max_speed_mps\":{}",
        end.sleeping, end.max_speed_mps
    ));
    match end.penetration {
        None => out.push_str(",\"penetration\":null"),
        Some(p) => out.push_str(&format!(
            ",\"penetration\":{{\"pairs\":{},\"contacts\":{},\"max_m\":{},\"mean_m\":{}}}",
            p.pairs, p.contacts, p.max_m, p.mean_m
        )),
    }
    out.push('}');
    out.push_str(",\"timing\":");
    match outcome.timing {
        None => out.push_str("null"),
        Some(timing) => out.push_str(&format!(
            "{{\"steps\":{},\"total_ms\":{},\"mean_ms\":{},\"max_ms\":{}}}",
            timing.steps, timing.total_ms, timing.mean_ms, timing.max_ms
        )),
    }
    out.push('}');
    out
}
