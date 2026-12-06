//! The particles of the effects (`docs/design/effects.md`): the host's side of them.
//!
//! The engine keeps *runs* (an emitter, where it stood at every tick it moved, when it started
//! and stopped: [`EffectRun`]) and never a particle. This stepper hands the runs to
//! VisionCraft's particles ([`visioncraft_core::particles`]), which step them on the
//! simulation's clock, and turns what they hold into what the renderer draws
//! ([`visioncraft_render::Renderer::set_particles`]).
//!
//! The same runs at the same clock give the same particles, in a window that steps along and
//! in an offscreen picture that starts cold: the stepper replays the origins the engine kept,
//! each at its own time, so the smoke of a camp fire on a cart hangs over the road the cart
//! travelled, and a picture of an earlier tick shows it where it was then. A host that skips
//! frames gets the particles of the last `lifetime + 2` seconds exact and the origin of a
//! moving emitter only from the frame it is seen again.

use gamecraft_engine::effects::{EffectOrigin, EffectRun, ORIGINS_KEEP_S};
use gamecraft_math::{DMat4, DQuat, DVec3, deg_to_rad};
use gamecraft_world::{Blend, Emission, Emitter, EmitterShape, ParticleSprite as EffectSprite};
use visioncraft_core::keyframes::Matrix;
use visioncraft_render::{Particle, ParticleBlend, ParticleSprite};

/// A run as VisionCraft has it: our id, its id, and how far along the engine's origins it is.
#[derive(Clone, Debug, PartialEq)]
struct Known {
    id: u64,
    emitter: Emitter,
    start_s: f64,
    /// VisionCraft's id of the run.
    vc: u64,
    /// When the last origin given to VisionCraft stood there: the engine forgets its oldest
    /// origins, so the ones after that time are the ones not given yet.
    last_origin_s: Option<f64>,
    /// Whether its stop was given.
    stopped: bool,
}

impl Known {
    /// Whether `run` is this run: the same id, emitter and start (an id the engine used again
    /// for another run is another run).
    fn is(&self, run: &EffectRun) -> bool {
        self.id == run.id
            && self.emitter == run.emitter
            && (self.start_s - run.start_s).abs() <= 1e-9
    }
}

/// Something to give VisionCraft at a time during the catch-up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Origin(Matrix),
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Event {
    at_s: f64,
    vc: u64,
    what: What,
}

/// Steps the runs of the engine's effects and holds what is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Stepper {
    particles: visioncraft_core::Particles,
    known: Vec<Known>,
    /// The clock the particles are at (`NEG_INFINITY` before the first runs).
    at_s: f64,
    /// Why VisionCraft changed an emitter, since the last [`Stepper::take_notes`].
    notes: Vec<String>,
}

impl Default for Stepper {
    fn default() -> Self {
        Self::new()
    }
}

/// The emitter as VisionCraft takes it: the same numbers, its types.
pub fn vc_emitter(e: &Emitter) -> visioncraft_core::Emitter {
    visioncraft_core::Emitter {
        shape: match e.shape {
            EmitterShape::Point => visioncraft_core::EmitterShape::Point,
            EmitterShape::Sphere => visioncraft_core::EmitterShape::Sphere,
            EmitterShape::Cone => visioncraft_core::EmitterShape::Cone,
            EmitterShape::Box => visioncraft_core::EmitterShape::Box,
        },
        radius_m: e.radius_m as f32,
        box_m: e.box_m.map(|v| v as f32),
        angle_deg: e.angle_deg as f32,
        direction: e.direction.map(|v| v as f32),
        emission: match e.emission {
            Emission::Burst { count } => visioncraft_core::Emission::Burst { count },
            Emission::Rate { per_s } => visioncraft_core::Emission::Rate {
                per_s: per_s as f32,
            },
        },
        duration_s: e.duration_s.map(|v| v as f32),
        lifetime_s: e.lifetime_s.map(|v| v as f32),
        speed_mps: e.speed_mps.map(|v| v as f32),
        spread_deg: e.spread_deg as f32,
        gravity: e.gravity as f32,
        drag: e.drag as f32,
        wind: e.wind as f32,
        size_m: e.size_m.map(|v| v as f32),
        color: e.color.clone(),
        spin_radps: deg_to_rad(e.spin_degps) as f32,
        blend: match e.blend {
            Blend::Alpha => visioncraft_core::Blend::Alpha,
            Blend::Additive => visioncraft_core::Blend::Additive,
        },
        sprite: match e.sprite {
            EffectSprite::Puff => visioncraft_core::Sprite::Puff,
            EffectSprite::Dot => visioncraft_core::Sprite::Dot,
        },
        lit: e.lit,
        seed: u32::try_from(e.seed).unwrap_or(u32::MAX),
    }
}

/// The frame of an origin: VisionCraft's column-major matrix of the rotation `[x, y, z, w]`
/// and the position. Anything that is not finite or a rotation is the identity at the origin
/// (VisionCraft refuses nothing here, so this does).
pub fn origin_matrix(o: &EffectOrigin) -> Matrix {
    let q = DQuat::from_array(o.rotation);
    let length = q.length();
    let finite =
        o.position.iter().all(|c| c.is_finite()) && o.rotation.iter().all(|c| c.is_finite());
    let m = if finite && length > 1e-9 {
        DMat4::from_rotation_translation(q / length, DVec3::from_array(o.position))
    } else {
        DMat4::IDENTITY
    };
    let mut out = [0.0f32; 16];
    for (to, from) in out.iter_mut().zip(m.to_cols_array()) {
        *to = from as f32;
    }
    out
}

/// The wind the particles follow, as VisionCraft takes it: the air's velocity, from the
/// environment's direction (it comes from there) at its speed. `None` without an environment
/// or with numbers that are not finite: still air.
pub fn wind_vector(environment: Option<&gamecraft_world::Environment>) -> [f32; 3] {
    let Some(env) = environment else {
        return [0.0; 3];
    };
    env.wind_vector().map(|c| c as f32)
}

impl Stepper {
    pub fn new() -> Self {
        Self {
            particles: visioncraft_core::Particles::default(),
            known: Vec::new(),
            at_s: f64::NEG_INFINITY,
            notes: Vec::new(),
        }
    }

    /// Brings the particles to `time_s` on the simulation's clock with the runs the engine
    /// lists now ([`gamecraft_engine::Session::effect_runs`], or
    /// [`gamecraft_engine::effects::document_effects`] for a world that is not played): runs
    /// not listed any more are forgotten at once (over, cleared, or the simulation stopped);
    /// a run listed as stopped lets nothing more out from its `stop_s`; the origins since
    /// the last call are replayed each at its own time. Calling it again with an earlier
    /// clock starts over.
    pub fn set(&mut self, runs: &[EffectRun], time_s: f64, wind: [f32; 3]) {
        if !time_s.is_finite() {
            return;
        }
        if time_s < self.at_s || self.cannot_replay(runs, time_s) {
            // The clock went back, or something lies behind the clock that was never stepped:
            // a stop not given, or a trail of a run first listed now (the window skipped the
            // frames in between). Nothing can be replayed behind the clock, so every run
            // starts over from what the engine kept of it, which is what a cold picture does.
            *self = Self::new();
        }
        let mut events = Vec::new();
        let Self {
            particles,
            known,
            notes,
            at_s,
        } = self;
        // Runs gone from the list.
        known.retain(|k| {
            let kept = runs.iter().any(|r| k.is(r));
            if !kept {
                particles.remove(k.vc);
            }
            kept
        });
        for run in runs {
            let mut found = known.iter_mut().find(|k| k.is(run));
            if found.is_none() {
                // New to this stepper: it starts where it stood `lifetime + keep` seconds ago
                // at the earliest (nothing older lives), and what came after is replayed.
                let life = run.emitter.lifetime_max();
                let t_from = run.start_s.max(time_s - life - ORIGINS_KEEP_S);
                let first = run.origins.iter().rposition(|o| o.at_s <= t_from).or(
                    if run.origins.is_empty() {
                        None
                    } else {
                        Some(0)
                    },
                );
                let Some(first) = first else {
                    // Nowhere to stand (a host's list without an origin): nothing to draw.
                    continue;
                };
                let origin = run
                    .origins
                    .get(first)
                    .map(origin_matrix)
                    .unwrap_or(identity());
                let (vc, why) =
                    particles.start(&vc_emitter(&run.emitter), origin, None, run.start_s, false);
                notes.extend(why);
                let k = Known {
                    id: run.id,
                    emitter: run.emitter.clone(),
                    start_s: run.start_s,
                    vc,
                    last_origin_s: run.origins.get(first).map(|o| o.at_s),
                    stopped: false,
                };
                known.push(k);
                found = known.last_mut();
            }
            let Some(k) = found else {
                continue;
            };
            for o in &run.origins {
                if o.at_s > time_s {
                    break;
                }
                if k.last_origin_s.is_some_and(|t| o.at_s <= t) {
                    continue;
                }
                events.push(Event {
                    at_s: o.at_s,
                    vc: k.vc,
                    what: What::Origin(origin_matrix(o)),
                });
                k.last_origin_s = Some(o.at_s);
            }
            // A burst ends by itself (VisionCraft lets its count out in its first step and no
            // more); a rate is stopped at its `stop_s`, when the clock comes there.
            if matches!(run.emitter.emission, Emission::Rate { .. })
                && let Some(stop) = run.stop_s
                && !k.stopped
                && stop <= time_s
            {
                if stop > run.start_s {
                    events.push(Event {
                        at_s: stop,
                        vc: k.vc,
                        what: What::Stop,
                    });
                } else {
                    // Stopped as it started: it never let anything out.
                    particles.stop(k.vc, stop);
                }
                k.stopped = true;
            }
        }
        events.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
        let mut t = *at_s;
        for event in events {
            if event.at_s > t {
                particles.advance(event.at_s, wind);
                t = event.at_s;
            }
            match event.what {
                What::Origin(m) => {
                    particles.set_origin(event.vc, m);
                }
                What::Stop => {
                    particles.stop(event.vc, event.at_s);
                }
            }
        }
        particles.advance(time_s, wind);
        self.at_s = time_s;
    }

    /// Whether something the clock has passed was never stepped, so no order of calls can
    /// replay it: a rate run's stop lies behind the clock without having been given, or a run
    /// first listed now moved before the clock (two origins or more stand behind it: its
    /// trail would all come out where it stands).
    fn cannot_replay(&self, runs: &[EffectRun], time_s: f64) -> bool {
        for run in runs {
            let known = self.known.iter().find(|k| k.is(run));
            if matches!(run.emitter.emission, Emission::Rate { .. })
                && let Some(stop) = run.stop_s
                && stop > run.start_s
                && stop < self.at_s
                && stop <= time_s
                && !known.is_some_and(|k| k.stopped)
            {
                return true;
            }
            if known.is_none() {
                let behind = run
                    .origins
                    .iter()
                    .take_while(|o| o.at_s <= time_s)
                    .filter(|o| o.at_s < self.at_s)
                    .count();
                if behind > 1 {
                    return true;
                }
            }
        }
        false
    }

    /// Why VisionCraft changed an emitter since the last call (a burst over its cap, a field
    /// out of range), for the picture's problems.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// The particles alive.
    pub fn count(&self) -> usize {
        self.particles.count()
    }

    /// Whether no run is kept (nothing to draw, and nothing to step).
    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// The particles as the renderer draws them, in `out` (cleared first): what
    /// [`visioncraft_render::Renderer::set_particles`] takes.
    pub fn particles(&self, out: &mut Vec<Particle>) {
        out.clear();
        out.extend(self.particles.sprites().map(|s| Particle {
            position: s.position,
            size_m: s.size_m,
            color: s.color,
            rotation_rad: s.rotation,
            sprite: match s.sprite {
                visioncraft_core::Sprite::Puff => ParticleSprite::Puff,
                visioncraft_core::Sprite::Dot => ParticleSprite::Dot,
            },
            blend: match s.blend {
                visioncraft_core::Blend::Alpha => ParticleBlend::Alpha,
                visioncraft_core::Blend::Additive => ParticleBlend::Additive,
            },
            lit: s.lit,
        }));
    }
}

fn identity() -> Matrix {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(at_s: f64, x: f64) -> EffectOrigin {
        EffectOrigin {
            at_s,
            position: [x, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        }
    }

    fn run(id: u64, emitter: &Emitter, start_s: f64, origins: &[EffectOrigin]) -> EffectRun {
        EffectRun {
            id,
            emitter: emitter.clone(),
            start_s,
            stop_s: None,
            origins: origins.to_vec(),
            capped: None,
        }
    }

    fn sprites(s: &Stepper) -> Vec<([f32; 3], [f32; 4])> {
        s.particles
            .sprites()
            .map(|p| (p.position, p.color))
            .collect()
    }

    #[test]
    fn the_presets_are_visioncraft_s() {
        for name in gamecraft_world::preset_names() {
            let ours = vc_emitter(&gamecraft_world::preset(name).unwrap());
            let theirs = visioncraft_core::preset(name).unwrap();
            assert_eq!(ours, theirs, "{name}: the two repositories' presets differ");
        }
        assert_eq!(
            vc_emitter(&gamecraft_world::preset("smoke").unwrap()).spin_radps,
            visioncraft_core::preset("smoke").unwrap().spin_radps
        );
    }

    #[test]
    fn the_same_runs_at_the_same_time_give_the_same_particles() {
        let smoke = gamecraft_world::preset("smoke").unwrap();
        let dust = gamecraft_world::Effect::new("dust")
            .with(&gamecraft_world::Effect {
                count: Some(40),
                ..gamecraft_world::Effect::default()
            })
            .resolve()
            .ok()
            .flatten()
            .unwrap();
        let runs = vec![
            run(1, &smoke, 0.0, &[origin(0.0, 0.0)]),
            run(2, &dust, 1.0, &[origin(1.0, 3.0)]),
        ];
        let a = Stepper::set_returning(&runs, 3.0);
        let b = Stepper::set_returning(&runs, 3.0);
        assert_eq!(sprites(&a), sprites(&b));
        assert!(a.count() > 20, "{} particles", a.count());
        assert!(!a.is_empty());
    }

    #[test]
    fn a_moving_emitter_leaves_its_particles_where_it_was() {
        let smoke = gamecraft_world::preset("smoke").unwrap();
        // A cart that went from x = 0 to x = 60 over two seconds, its fire smoking.
        let origins: Vec<EffectOrigin> = (0..=120)
            .map(|tick| origin(tick as f64 / 60.0, tick as f64 / 2.0))
            .collect();
        let runs = vec![run(1, &smoke, 0.0, &origins)];
        let s = Stepper::set_returning(&runs, 2.0);
        let xs: Vec<f32> = sprites(&s).iter().map(|(p, _)| p[0]).collect();
        assert!(xs.len() > 20, "{} particles", xs.len());
        assert!(
            xs.iter().any(|x| *x < 20.0) && xs.iter().any(|x| *x > 40.0),
            "the smoke hangs over the road: {xs:?}"
        );
        // The window's way, frame by frame, is the cold picture.
        let mut warm = Stepper::new();
        for tick in 0..=120u32 {
            let t = tick as f64 / 60.0;
            let up_to: Vec<EffectOrigin> =
                origins.iter().take(tick as usize + 1).cloned().collect();
            warm.set(&[run(1, &smoke, 0.0, &up_to)], t, [0.0; 3]);
        }
        assert_eq!(sprites(&warm), sprites(&s), "warm is cold");
    }

    fn burst(id: u64, emitter: &Emitter, start_s: f64) -> EffectRun {
        EffectRun {
            id,
            emitter: emitter.clone(),
            start_s,
            stop_s: Some(start_s),
            origins: vec![origin(start_s, 0.0)],
            capped: None,
        }
    }

    #[test]
    fn a_burst_is_drawn_cold_and_warm() {
        // The engine lists a burst with its start for its stop (it lets nothing more out).
        let sparks = gamecraft_world::preset("sparks").unwrap();
        let run = burst(1, &sparks, 1.0);
        let cold = Stepper::set_returning(std::slice::from_ref(&run), 1.25);
        let want = gamecraft_world::Emission::count(sparks.emission) as usize;
        assert_eq!(
            cold.count(),
            want,
            "a cold picture a quarter of a second later"
        );
        // The window's way: the frame the burst starts, then the next.
        let mut warm = Stepper::new();
        warm.set(std::slice::from_ref(&run), 1.0 - 1.0 / 144.0, [0.0; 3]);
        // VisionCraft steps whole steps of 1/60 s from a run's start: the burst comes out in
        // the first, so a frame less than that after the start has nothing yet.
        warm.set(std::slice::from_ref(&run), 1.0 + 1.0 / 144.0, [0.0; 3]);
        assert_eq!(warm.count(), 0, "under its first step");
        warm.set(std::slice::from_ref(&run), 1.0 + 0.02, [0.0; 3]);
        assert_eq!(warm.count(), want, "the frame after its first step");
        warm.set(&[run], 1.25, [0.0; 3]);
        assert_eq!(sprites(&warm), sprites(&cold), "warm is cold");
        // And when it is over nothing is left.
        let late = Stepper::set_returning(&[burst(1, &sparks, 1.0)], 1.0 + 60.0);
        assert_eq!(late.count(), 0);
    }

    #[test]
    fn a_trail_first_listed_behind_the_clock_is_a_cold_picture() {
        let smoke = gamecraft_world::preset("smoke").unwrap();
        // The window drew at 1 s with nothing; its next frame is 3 s and lists a cart's fire
        // that started at 0 and has moved since: its first steps lie behind the clock.
        let origins: Vec<EffectOrigin> = (0..=180)
            .map(|tick| origin(tick as f64 / 60.0, tick as f64 / 30.0))
            .collect();
        let cart = run(1, &smoke, 0.0, &origins);
        let mut warm = Stepper::new();
        warm.set(&[], 1.0, [0.0; 3]);
        warm.set(std::slice::from_ref(&cart), 3.0, [0.0; 3]);
        let cold = Stepper::set_returning(&[cart], 3.0);
        assert_eq!(sprites(&warm), sprites(&cold), "warm is cold");
        // Without the start-over every particle would come out where the cart stands (x = 6).
        let xs: Vec<f32> = sprites(&cold).iter().map(|(p, _)| p[0]).collect();
        assert!(
            xs.iter().any(|x| *x < 1.0) && xs.iter().any(|x| *x > 4.0),
            "over the road: {xs:?}"
        );
    }

    #[test]
    fn a_rate_stopped_behind_the_clock_is_a_cold_picture() {
        let smoke = gamecraft_world::preset("smoke").unwrap();
        let dust = gamecraft_world::Effect::new("dust")
            .with(&gamecraft_world::Effect {
                per_s: Some(30.0),
                ..gamecraft_world::Effect::default()
            })
            .resolve()
            .ok()
            .flatten()
            .unwrap();
        let fire = run(1, &smoke, 0.0, &[origin(0.0, 0.0)]);
        // The window drew at 2 s with the fire alone; its next frame is 4 s and lists a dust
        // emitter that started at 0.5 s and was stopped at 1.5 s (a host that showed the
        // document's emitters, now the simulation's): its stop lies behind the clock.
        let mut warm = Stepper::new();
        warm.set(std::slice::from_ref(&fire), 2.0, [0.0; 3]);
        let mut stopped = run(2, &dust, 0.5, &[origin(0.5, 3.0)]);
        stopped.stop_s = Some(1.5);
        warm.set(&[fire.clone(), stopped.clone()], 4.0, [0.0; 3]);
        let mut cold = Stepper::new();
        cold.set(&[fire, stopped], 4.0, [0.0; 3]);
        assert_eq!(sprites(&warm), sprites(&cold), "warm is cold");
        assert!(cold.count() > 20);
    }

    #[test]
    fn a_cart_that_stopped_leaves_its_smoke_behind_it() {
        let smoke = gamecraft_world::preset("smoke").unwrap();
        // The picture test's cart: from x = -6 to 0 between -4 s and 0, then still; drawn at 4 s.
        let origins: Vec<EffectOrigin> = (0..=16)
            .map(|k| {
                let t = -4.0 + 0.25 * f64::from(k);
                origin(t, -6.0 + 1.5 * (t + 4.0))
            })
            .collect();
        let cart = run(3, &smoke, -4.0, &origins);
        let xs = |s: &Stepper| -> (f32, f32) {
            let xs: Vec<f32> = sprites(s).iter().map(|(p, _)| p[0]).collect();
            xs.iter()
                .copied()
                .fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
        };
        let cold = Stepper::set_returning(std::slice::from_ref(&cart), 4.0);
        println!("cold: {} particles, x {:?}", cold.count(), xs(&cold));
        // After a picture of a still fire at the same clock.
        let mut warm = Stepper::new();
        warm.set(&[run(1, &smoke, -4.0, &[origin(-4.0, 0.0)])], 4.0, [0.0; 3]);
        warm.set(std::slice::from_ref(&cart), 4.0, [0.0; 3]);
        println!("warm: {} particles, x {:?}", warm.count(), xs(&warm));
        assert_eq!(sprites(&warm), sprites(&cold), "warm is cold");
    }

    #[test]
    fn a_stop_ends_it_and_a_run_gone_is_forgotten_and_the_clock_back_starts_over() {
        let smoke = gamecraft_world::preset("smoke").unwrap();
        let mut s = Stepper::new();
        s.set(&[run(1, &smoke, 0.0, &[origin(0.0, 0.0)])], 2.0, [0.0; 3]);
        let alive = s.count();
        assert!(alive > 10);
        let mut stopped = run(1, &smoke, 0.0, &[origin(0.0, 0.0)]);
        stopped.stop_s = Some(2.0);
        for t in [2.5, 3.0, 3.5] {
            s.set(&[stopped.clone()], t, [0.0; 3]);
        }
        // Nothing new came out after 2 s: what is alive is the same smoke, growing older.
        assert!(s.count() <= alive, "{} vs {alive}", s.count());
        // Gone from the list: gone at once.
        s.set(&[], 4.0, [0.0; 3]);
        assert!(s.is_empty());
        assert_eq!(s.count(), 0);
        // The clock back: over, then the same again.
        s.set(&[run(1, &smoke, 0.0, &[origin(0.0, 0.0)])], 1.0, [0.0; 3]);
        let again = Stepper::set_returning(&[run(1, &smoke, 0.0, &[origin(0.0, 0.0)])], 1.0);
        assert_eq!(sprites(&s), sprites(&again));
        assert!(s.take_notes().is_empty(), "a preset needs no change");
    }

    impl Stepper {
        fn set_returning(runs: &[EffectRun], time_s: f64) -> Stepper {
            let mut s = Stepper::new();
            s.set(runs, time_s, [0.0; 3]);
            s
        }
    }
}
