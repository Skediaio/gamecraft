//! What the servers run on: a [`Host`] is an engine [`Session`] plus what the session does not
//! hold: the open file, the folders automation may touch and, when the program has a GPU,
//! pictures.
//!
//! Ported from VisionCraft's `crates/visioncraft-automation/src/host.rs` (MIT) and adapted:
//! GameCraft's host is one struct, not a trait over a window; there are no models, images or
//! catalogue; a renderer is handed the world, its height field and the view revision.

use crate::fields::Fields;
use gamecraft_engine::{PrefabShot, Session};
use gamecraft_project::streaming::{StreamCost, StreamingReport, StreamingSettings};
use gamecraft_project::{MapNotes, MapSheet, Project};
use gamecraft_world::{CameraMode, EntityId, FireMode, HeightField, World, WorldCamera};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The default of [`Access::max_world_bytes`]: the largest world file `file.open` reads (and
/// file of a project's pack), bytes. A safety net against a file that would exhaust memory,
/// not a limit of the design: a host raises it (`gamecraft-cli --max-world-mb`).
pub const DEFAULT_MAX_WORLD_BYTES: u64 = 512 * 1024 * 1024;

/// The folders automation may read from and write to. A relative path is inside the root; an
/// absolute one must lie inside it. `None` refuses that kind of file access, with a sentence
/// that names the command-line flag that sets it (`--automation-read-root`,
/// `--automation-write-root`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// Where `file.open` and `project.open` read.
    pub read_root: Option<PathBuf>,
    /// Where `file.save`, the `project.*` commands that write and `view.render` with a
    /// `path` write.
    pub write_root: Option<PathBuf>,
    /// The largest world file `file.open` reads, and the largest file of a project's pack,
    /// bytes; `None` is [`DEFAULT_MAX_WORLD_BYTES`] (512 MiB). A safety net, not a
    /// limit of the design (entity counts are bounded by the world itself). Models and
    /// textures keep their own cap of 64 MiB.
    pub max_world_bytes: Option<u64>,
    /// Write the cooked cache of a world file (`.gamecraft-cache/` beside it, derived data)
    /// even where the write root does not reach: a host that owns its files (the command
    /// line) sets it. Inside the write root the cache is written anyway.
    pub cache_beside_files: bool,
}

impl Access {
    /// The cap on world files and pack files in effect, bytes.
    pub fn max_world_bytes(&self) -> u64 {
        self.max_world_bytes.unwrap_or(DEFAULT_MAX_WORLD_BYTES)
    }
}

/// Where a picture is taken from.
#[derive(Clone, Debug, PartialEq)]
pub enum CameraRequest {
    /// The whole world framed, from a default angle chosen by the renderer.
    Framing,
    /// The world's camera settings or the picture's override.
    Configured {
        /// Validated camera settings.
        settings: Box<WorldCamera>,
        /// The resolved target, if this view follows one.
        entity: Option<EntityId>,
        /// The live eye pose of a first-person view.
        eye: Option<Eye>,
    },
    /// A camera at `position` looking at `target`, metres, with a vertical field of view.
    LookAt {
        /// Where the camera is, `[x, y, z]`.
        position: [f64; 3],
        /// What it looks at, `[x, y, z]`; never equal to `position`.
        target: [f64; 3],
        /// Vertical field of view, degrees, 1 to 179.
        fov_y_deg: f64,
    },
    /// The camera component of an entity ([`gamecraft_world::Camera`]): a camera that is world
    /// data, at the entity's position, looking where it faces, with its own field of view.
    /// The entity exists and carries the component (checked by the host).
    Stored {
        /// The entity that carries the camera.
        entity: EntityId,
    },
    /// Through the eyes of an entity, looking where it faces: a character's `eye_height_m`
    /// over its position, or (while it plays) its eye and look by its posture: stance, lean
    /// and where its head turns ([`Eye`], which the command fills in from the simulation).
    FirstPerson {
        /// The entity followed.
        entity: EntityId,
        /// Where its eyes are and where it looks, as the running simulation keeps its posture;
        /// `None` for a standing body looking where it faces.
        eye: Option<Eye>,
    },
    /// Behind and above an entity, looking at it in the direction it faces.
    ThirdPerson {
        /// The entity followed.
        entity: EntityId,
        /// Distance from the entity, metres.
        distance_m: f64,
    },
}

/// `view.render`'s `shadow_filter`: how the sun's shadows of one picture are filtered, over
/// the preset's own (the highest quality's 9 taps). The renderer's filters by name
/// (`gamecraft_render::ShadowFilter`): a picture with one of its own is drawn at the highest
/// quality with that filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureShadowFilter {
    /// One comparison tap: the sharpest edge.
    Hard,
    /// A fixed 2x2 grid of comparison taps, a few shadow texels wide.
    Pcf4,
    /// A fixed 3x3 grid of comparison taps, a few shadow texels wide.
    Pcf9,
    /// 16 taps in a disk over a radius in the world ([`RenderRequest::shadow_radius_m`]).
    Pcf16,
    /// Percentage-closer soft shadows: a penumbra that grows with the distance to the
    /// occluder, at most a radius in the world ([`RenderRequest::shadow_radius_m`]).
    Pcss,
}

impl PictureShadowFilter {
    /// Its name, as the command surface takes it.
    pub fn name(self) -> &'static str {
        match self {
            PictureShadowFilter::Hard => "hard",
            PictureShadowFilter::Pcf4 => "pcf4",
            PictureShadowFilter::Pcf9 => "pcf9",
            PictureShadowFilter::Pcf16 => "pcf16",
            PictureShadowFilter::Pcss => "pcss",
        }
    }

    /// The filter of a name; the error names the choices.
    pub fn parse(name: &str) -> Result<Self, String> {
        [
            Self::Hard,
            Self::Pcf4,
            Self::Pcf9,
            Self::Pcf16,
            Self::Pcss,
        ]
        .into_iter()
        .find(|f| f.name() == name)
        .ok_or_else(|| {
            format!(
                "`shadow_filter` `{name}` is not known; use one of hard, pcf4, pcf9, pcf16, pcss"
            )
        })
    }

    /// Whether the filter spreads over a radius (`pcf16`, `pcss`).
    pub fn takes_radius(self) -> bool {
        matches!(self, PictureShadowFilter::Pcf16 | PictureShadowFilter::Pcss)
    }
}

/// The frame a window shows: for `view.screenshot` the window gives its host the picture of
/// its latest frame, drawn as the person at the window sees it, for `graph.state` what that
/// frame played for a character's locomotion, and for `view.stats` what its last frames cost
/// and did. A host without one (the command line, the browser) cannot take one, and says so.
pub trait Frame {
    /// The window's latest frame: the PNG in [`Rendered::png`], and in
    /// [`Rendered::info`] what the window says of it (its `view`, whom it `follows`,
    /// its `time_s`; the width and height come from the PNG). The error says why there is
    /// no frame yet.
    fn frame(&mut self) -> Result<Rendered, String>;

    /// What the window's latest frame played for the locomotion of the character `entity`:
    /// the same JSON [`Pictures::locomotion_state`] answers, for `graph.state`
    /// (`docs/design/state-machines.md`), read from what the window's renderer posed in that
    /// frame, kept with it: a picture and an answer of one control line tell of the same
    /// frame. `None` when the frame did not pose the entity by a locomotion graph (not a
    /// character's model with locomotion clips, or no frame yet). A host in a window asks
    /// its frame and never pictures it may also have: the frame is what the person saw. The
    /// default knows nothing.
    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        let _ = entity;
        None
    }

    /// What the window's last frames cost and did, for `view.stats`: the window's JSON of
    /// them, taken before the command runs; with `reset` true the window forgets its frames
    /// then, so the next `view.stats` tells of the frames since. The error says why there is
    /// nothing to tell (no frame yet). The default is a host that keeps no frames.
    fn stats(&mut self, reset: bool) -> Result<Value, String> {
        let _ = reset;
        Err("this host's window keeps no frame statistics".to_string())
    }

    /// What the window's loading is, for `view.loading` (`docs/design/hud.md`, *Loading
    /// screens*): `{loading, stage, done, total, fraction, elapsed_ms, error, ...}`, taken
    /// before the command runs; with `back` true the window left a failed loading first, as
    /// its Back button does. The default is a host whose window does not load.
    fn loading(&mut self, back: bool) -> Result<Value, String> {
        let _ = back;
        Err("this host's window keeps no loading".to_string())
    }

    /// Streaming cells near the viewer for `view.streaming`, as the window's renderer keeps
    /// them once the command's [`StreamingAsk`] is applied ([`Pictures::set_streaming`]):
    /// `None` when the ask stopped streaming. The control asks the window right before the
    /// line that runs the command, as it does for the frame, and keeps one answer a step:
    /// `ask` is the step's, to answer when the window was asked for it. The default: the
    /// window was not asked (a bug to report).
    fn streaming(&mut self, ask: StreamingAsk) -> Result<Option<StreamingReport>, String> {
        let _ = ask;
        Err(
            "the window was not asked for its streamer before this request (a bug): report \
             it with the line that asked for it"
                .to_string(),
        )
    }
}

/// What `view.streaming` asks (`docs/design/streaming.md`): each field as the command gave
/// it. Plain numbers, as everything a host hands a renderer: nothing of it is in a document
/// or hashed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StreamingAsk {
    /// Whether to stream; left out, a setting given turns it on and nothing given changes
    /// nothing.
    pub on: Option<bool>,
    /// A cell enters within this distance of the view, metres.
    pub radius_m: Option<f64>,
    /// A cell leaves only beyond `radius_m + band_m`, metres.
    pub band_m: Option<f64>,
    /// The most cells a live frame brings in.
    pub cells_per_frame: Option<u32>,
    /// The most bytes a live frame uploads for the cells it brings in: vertex, index and
    /// texture bytes, counted.
    pub budget_bytes: Option<u64>,
    /// A memory budget in bytes, 0 for none: with one, `radius_m` is the cap and the radius in
    /// force is chosen at every view from what the cells are taken to hold.
    pub memory_bytes: Option<u64>,
    /// The side of a cell on the ground, metres (a project's `cell_size_m`).
    pub cell_m: Option<f64>,
    /// How far the cells the camera's frustum meets are wanted, metres, 0 for the round
    /// alone: the cells ahead of the camera come in first, and those beyond the radius up to
    /// this distance after the round.
    pub frustum_far_m: Option<f64>,
    /// Where the view stands from now on, world metres: every cell within the radius of it
    /// is resident from the next picture or frame on.
    pub eye: Option<[f64; 3]>,
}

/// The keys `view.streaming` takes.
const STREAMING_KEYS: [&str; 9] = [
    "on",
    "radius_m",
    "band_m",
    "cells_per_frame",
    "budget_bytes",
    "memory_bytes",
    "cell_m",
    "frustum_far_m",
    "eye",
];

impl StreamingAsk {
    /// The parameters of `view.streaming` as an object (`None`: none were given): an unknown
    /// key, a value of the wrong kind or one that is not a number is an error naming it.
    pub fn read(params: Option<&Value>) -> Result<StreamingAsk, String> {
        Self::read_fields(&Fields::new(
            "view.streaming",
            "parameter",
            params,
            &STREAMING_KEYS,
        )?)
    }

    /// [`StreamingAsk::read`] of parameters whose keys were checked against a host's spec
    /// already.
    pub(crate) fn read_fields(p: &Fields) -> Result<StreamingAsk, String> {
        let whole = |key: &str,
                     what: &str,
                     try_into: fn(u64) -> Option<u32>|
         -> Result<Option<u32>, String> {
            match p.get(key) {
                None => Ok(None),
                Some(Value::Number(n)) => match n.as_u64().and_then(try_into) {
                    Some(v) => Ok(Some(v)),
                    None => Err(format!(
                        "view.streaming: `{key}` must be a whole number of {what}, got {}",
                        crate::fields::shorten(&n.to_string())
                    )),
                },
                Some(other) => Err(format!(
                    "view.streaming: `{key}` must be a whole number of {what}, got {}",
                    crate::fields::describe(other)
                )),
            }
        };
        let bytes = |key: &str| -> Result<Option<u64>, String> {
            match p.get(key) {
                None => Ok(None),
                Some(Value::Number(n)) => match n.as_u64() {
                    Some(v) => Ok(Some(v)),
                    None => Err(format!(
                        "view.streaming: `{key}` must be a whole number of bytes, got {}",
                        crate::fields::shorten(&n.to_string())
                    )),
                },
                Some(other) => Err(format!(
                    "view.streaming: `{key}` must be a whole number of bytes, got {}",
                    crate::fields::describe(other)
                )),
            }
        };
        Ok(StreamingAsk {
            on: p.bool("on")?,
            radius_m: p.number("radius_m")?,
            band_m: p.number("band_m")?,
            cells_per_frame: whole("cells_per_frame", "cells", |v| u32::try_from(v).ok())?,
            budget_bytes: bytes("budget_bytes")?,
            memory_bytes: bytes("memory_bytes")?,
            cell_m: p.number("cell_m")?,
            frustum_far_m: p.number("frustum_far_m")?,
            eye: p.point3("eye")?,
        })
    }

    /// The settings in force from now on, given those in force until now (`current`;
    /// `None`: streaming was off): every setting not given stays as it was, or is the
    /// default when streaming was off; `on: false` makes the whole world resident again
    /// (`None`) and goes with no setting; nothing asked changes nothing. An invalid
    /// combination is an error naming the parameter.
    pub fn resolve(
        &self,
        current: Option<StreamingSettings>,
    ) -> Result<Option<StreamingSettings>, String> {
        let given = self.radius_m.is_some()
            || self.band_m.is_some()
            || self.cells_per_frame.is_some()
            || self.budget_bytes.is_some()
            || self.memory_bytes.is_some()
            || self.cell_m.is_some()
            || self.frustum_far_m.is_some();
        if self.on == Some(false) {
            if given {
                return Err(
                    "`on` false goes with no setting: it makes the whole world resident again; \
                     leave the others out"
                        .into(),
                );
            }
            return Ok(None);
        }
        if self.on.is_none() && !given {
            return Ok(current);
        }
        let mut settings = current.unwrap_or_default();
        if let Some(v) = self.radius_m {
            settings.radius_m = v;
        }
        if let Some(v) = self.band_m {
            settings.band_m = v;
        }
        if let Some(v) = self.cells_per_frame {
            settings.cells_per_frame = v;
        }
        if let Some(v) = self.budget_bytes {
            settings.budget_bytes = v;
        }
        // Zero bytes is no budget: one of zero could hold nothing.
        if let Some(v) = self.memory_bytes {
            settings.memory_bytes = (v > 0).then_some(v);
        }
        if let Some(v) = self.cell_m {
            settings.cell_m = v;
        }
        // Zero metres is no frustum: the round alone.
        if let Some(v) = self.frustum_far_m {
            settings.frustum_far_m = (v != 0.0).then_some(v);
        }
        settings.check().map_err(|e| e.to_string())?;
        Ok(Some(settings))
    }
}

/// What `view.streaming` answers of a renderer's streamer
/// ([`StreamingReport`]): its settings, the radius in force and the memory budget's choice
/// ([`memory_json`]) when there is one, where the view stands, the cells that are resident
/// and those that wait, what they hold on the host, what the last build kept of the world and
/// left out, and what the last change of the resident cells cost ([`cost_json`]).
pub fn streaming_json(report: &StreamingReport) -> Value {
    let cells = |cells: &[gamecraft_project::Cell]| -> Value {
        Value::Array(
            cells
                .iter()
                .map(|c| serde_json::json!([c.x, c.z]))
                .collect(),
        )
    };
    serde_json::json!({
        "on": true,
        "radius_m": report.settings.radius_m,
        "band_m": report.settings.band_m,
        "cells_per_frame": report.settings.cells_per_frame,
        "budget_bytes": report.settings.budget_bytes,
        "memory_bytes": report.settings.memory_bytes,
        "cell_m": report.settings.cell_m,
        "frustum_far_m": report.settings.frustum_far_m,
        "frustum": report.frustum.as_ref().map(frustum_json),
        "radius_in_force_m": report.radius_m,
        "memory": report.memory.map(|memory| memory_json(&memory)),
        "eye": report.point.map(|e| serde_json::json!(e)),
        "resident": cells(&report.resident),
        "pending": cells(&report.pending),
        "resident_bytes": report.resident_bytes,
        "entities": {"kept": report.entities, "left_out": report.entities_left_out},
        "terrain_chunks": {"kept": report.chunks, "left_out": report.chunks_left_out},
        "last_change": report.last_change.map(|cost| cost_json(&cost)),
    })
}

/// What `view.streaming` answers of the camera's frustum
/// ([`gamecraft_project::streaming::FrustumReport`]): how far its cells are wanted, which
/// form it takes on the ground (`form`: a wedge or a footprint, `null` while none is taken),
/// where the camera looks on the ground (`null` while the host said no look, or one straight
/// down or up), the footprint's corners (`footprint`, `[x, z]` in metres; `null` for a wedge),
/// how many resident cells it meets, and how many of those beyond the round.
pub fn frustum_json(frustum: &gamecraft_project::streaming::FrustumReport) -> Value {
    serde_json::json!({
        "far_m": frustum.far_m,
        "form": frustum.form,
        "heading": frustum.heading,
        "half_deg": frustum.half_deg,
        "footprint": frustum.footprint,
        "resident_met": frustum.resident_met,
        "resident_beyond": frustum.resident_beyond,
    })
}

/// What `view.streaming` answers of a memory budget's choice
/// ([`gamecraft_project::streaming::MemoryReport`]): the budget, the radius in force and
/// its round as the budget takes the cells to hold, all counted.
pub fn memory_json(memory: &gamecraft_project::streaming::MemoryReport) -> Value {
    serde_json::json!({
        "bytes": memory.bytes,
        "radius_m": memory.radius_m,
        "round_cells": memory.round_cells,
        "round_bytes": memory.round_bytes,
        "fits": memory.fits,
        "largest_cell_bytes": memory.largest_cell_bytes,
        "known_cells": memory.known_cells,
    })
}

/// What `view.streaming` answers of the last change of the resident cells
/// ([`StreamCost`]): the cells that came in and went, and the bytes it uploaded.
pub fn cost_json(cost: &StreamCost) -> Value {
    serde_json::json!({
        "cells_added": cost.cells_added,
        "cells_dropped": cost.cells_dropped,
        "cells_bytes": cost.cells_bytes,
        "scene_bytes": cost.scene_bytes,
        "bytes_uploaded": cost.bytes_uploaded(),
        "budgeted": cost.budgeted,
    })
}

/// What `view.streaming` answers while nothing is streamed: the whole world is resident.
pub fn streaming_off_json() -> Value {
    serde_json::json!({
        "on": false,
        "eye": null,
        "frustum": null,
        "radius_in_force_m": null,
        "memory": null,
        "resident_bytes": null,
        "resident": [],
        "pending": [],
        "entities": {"kept": null, "left_out": 0},
        "last_change": Value::Null,
        "terrain_chunks": {"kept": null, "left_out": 0},
    })
}

/// The character whose body a picture leaves out: the one the camera is in the eyes of, since
/// its own body would fill the view from inside; none from behind a character, or from anywhere
/// else. One rule for every picture ([`CameraRequest::hidden_character`], which the host puts
/// in [`RenderRequest::hidden`]) and for the window, so they cannot drift apart. What the
/// character holds stays drawn, as the renderer decides.
pub fn hidden_body(followed: Option<EntityId>, first_person: bool) -> Option<EntityId> {
    followed.filter(|_| first_person)
}

/// A projectile's streak in a picture ([`RenderRequest::tracers`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreakState {
    pub streak: gamecraft_sim::Streak,
    /// The character whose own weapon fired it, so that the streak can leave that weapon as it
    /// is drawn; `None` for the round of a mount.
    pub held_by: Option<EntityId>,
    /// Where the simulation launched it, world metres.
    pub launch: [f64; 3],
}

/// What `view.render` asks a renderer for.
/// Where the eyes of a followed character are, and where it looks: by its posture (stance, lean,
/// free look) as the simulation keeps it when the picture is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// The eye, world metres.
    pub position: [f64; 3],
    /// Where it looks, degrees counter-clockwise from north: the facing turned by the head.
    pub looking_deg: f64,
    /// How far up from level it looks, degrees.
    pub pitch_deg: f64,
    /// How far its view rolls with the body it lies in, degrees
    /// ([`gamecraft_sim::stance::Laid::eye_roll_deg`]): positive is the body's right ear going
    /// down; held to thirty while the body moves, level at rest. 0 for a body that is up.
    pub roll_deg: f64,
}

impl Eye {
    /// Where the character `id` looks from and along, as its player does in the window: from
    /// its eye along its look, the aim's tilt with the head's, or along the bore of the mount
    /// it serves. The kick of its shots and the sway of its sight line are left out: a picture
    /// of a look is the same at every tick. `None` when it is not a character.
    pub fn of(sim: &gamecraft_sim::Sim, id: EntityId) -> Option<Eye> {
        let position = sim.eye(id)?;
        let facing = sim.world().entity(id)?.rotation_y_deg;
        let looking = sim.looking_deg(id)?;
        let [yaw, tilt] = sim.mount_aim_of(id).map_or_else(
            || [looking, sim.input(id).map_or(0.0, |i| i.pitch_deg)],
            |bore| [bore.yaw_deg + looking - facing, bore.pitch_deg],
        );
        let head = sim.posture(id).map_or(0.0, |p| p.head_pitch_deg);
        let limit = gamecraft_sim::MAX_PITCH_DEG;
        let or_level = |deg: f64| if deg.is_finite() { deg } else { 0.0 };
        let laid = sim.posture(id).and_then(|p| p.laid);
        let roll_deg = laid.map_or(0.0, |laid| {
            let resting = sim
                .fallen(id)
                .is_some_and(|f| f.stage == gamecraft_sim::collapse::FallStage::Resting);
            laid.eye_roll_deg(resting)
        });
        Some(Eye {
            position,
            looking_deg: or_level(yaw),
            pitch_deg: or_level(tilt + head).clamp(-limit, limit),
            roll_deg: if roll_deg.is_finite() { roll_deg } else { 0.0 },
        })
    }
}

/// What the running simulation has of a character's body when a picture is taken, for a
/// renderer that poses the character's model (`docs/design/characters.md`): the posture, the
/// velocity, whether the body is on the ground and whether its input asks to run, how far
/// the simulation puts a lying body's head end ahead of its feet, whether it is in deep
/// water, afloat or under (`docs/design/water.md`, *The pose in the water*), and whether it is
/// down and alive or lately up again from it. A renderer makes it a
/// `gamecraft_render` motion with the character's measures and facing from the world. Plain
/// numbers: nothing of it is kept in a document or hashed.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyState {
    /// How upright the body is: a share of the standing height, 0.1 to 1.
    pub upright: f64,
    /// -1 (leaning left) to 1 (leaning right).
    pub lean: f64,
    /// Where the head looks apart from the facing, degrees counter-clockwise.
    pub head_yaw_deg: f64,
    /// Where the head looks, degrees up from level.
    pub head_pitch_deg: f64,
    /// How far the simulation puts a lying body's head end ahead of its feet, metres.
    pub reach_m: f64,
    /// Metres per second, world axes.
    pub velocity_mps: [f64; 3],
    /// On the ground or on a solid.
    pub grounded: bool,
    /// The input asks to run.
    pub run: bool,
    /// The input holds `aiming`: a weapon in the character's hands is at its shoulder.
    pub aiming: bool,
    /// Where the character sits: in no seat, in a seat that is not a driver's, or in the
    /// driver's ([`SeatState`]).
    pub seat: SeatState,
    /// The character floats in deep water, as the simulation says of it
    /// ([`gamecraft_sim::Sim::swimming`]).
    pub swimming: bool,
    /// Its eye is under the surface of the water: a diver below the level it floats at.
    pub under_water: bool,
    /// The character is down and alive on its clock (`docs/design/ballistics.md`, *Down,
    /// revive and die*): a picture shows it breathing where it lies. False for one that is up
    /// and for one that is down and dead.
    pub down_alive: bool,
    /// The tick the character came back up in after lying down and alive, while it is up
    /// again and for half a minute after (`gamecraft_sim::Sim::up_since_tick`): a picture
    /// blends its getting up from it (`docs/design/animation.md`, *Down and alive, and getting
    /// up*).
    pub up_since_tick: Option<u64>,
    /// A body in its hands, as the simulation holds it ([`gamecraft_sim::Sim::carry`]): a
    /// picture puts the hands on it (`docs/design/characters.md`, *Carrying a body*). `None`
    /// with empty hands.
    pub carry: Option<gamecraft_sim::Carry>,
    /// A body that is down in its hold by the shoulders, as the simulation keeps it
    /// ([`gamecraft_sim::Sim::drag`]): a picture puts the hands on them and bends the holder
    /// over backwards (`docs/design/characters.md`, *Dragging a body*). `None` while it drags
    /// nothing.
    pub drag: Option<gamecraft_sim::Dragging>,
    /// This body is dragged by a holder ([`gamecraft_sim::Sim::dragging_of`]): the picture
    /// lays it on the ground under the holder's hands.
    pub dragged: bool,
    /// The upward normal of the ground a dragged body is on
    /// ([`gamecraft_sim::Sim::lying_normal`]): the picture turns it onto that plane, so it
    /// lies on a slope. `None` and it lies level.
    pub dragged_normal: Option<[f64; 3]>,
    /// The seat it is in and where its hands go there, as the simulation has them
    /// ([`gamecraft_sim::Sim::seat_place`]): a picture puts the hands there and poses the body
    /// by the seat's `clip` (`docs/design/animation.md`, *Hands on the vehicle*). `None` on
    /// foot.
    pub place: Option<gamecraft_sim::SeatPlace>,
    /// It has fallen (`docs/design/death.md`, *The picture*): the simulation's record of the
    /// fall ([`gamecraft_sim::Sim::fallen`]), which a picture takes as it finds it
    /// (`gamecraft_render::collapse_pose::Fall::of`). `None` for a character that is up, and
    /// for one whose `character` has no `collapse`.
    pub fall: Option<gamecraft_sim::collapse::Fallen>,
}

/// Where a character sits, as the simulation has it for a picture
/// (`docs/design/animation.md`, *Sitting*).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SeatState {
    /// On foot, lying, standing or walking.
    #[default]
    None,
    /// In a seat that is not the driver's: a passenger's, a gunner's.
    Lap,
    /// In the driver's seat.
    Wheel,
    /// Standing in a seat whose `posture` is `stand` (since 2026-12-09).
    Stand,
    /// In a seat with a `cushion` (since 2026-12-09): the pose is solved from it, in the
    /// occupant's own frame ([`gamecraft_world::SeatFit`]); `driver` for a driver's seat.
    Fitted {
        /// A driver's seat: the hands go to the wheel.
        driver: bool,
        /// The cushion and the feet in the occupant's own frame.
        fit: gamecraft_world::SeatFit,
        /// Which way the one in it tips when it goes down there (+1 its right, -1 its left, 0:
        /// forward; [`gamecraft_sim::SeatPose::lean`]).
        lean: f32,
    },
}

impl SeatState {
    /// From what the simulation says of a character ([`gamecraft_sim::Sim::seated_as_driver`]).
    pub fn of(seated_as_driver: Option<bool>) -> SeatState {
        match seated_as_driver {
            None => SeatState::None,
            Some(false) => SeatState::Lap,
            Some(true) => SeatState::Wheel,
        }
    }

    /// From how the simulation has a character posed in its seat
    /// ([`gamecraft_sim::Sim::seat_pose`]): standing, fitted, or as [`SeatState::of`].
    pub fn of_pose(pose: Option<gamecraft_sim::SeatPose>) -> SeatState {
        match pose {
            None => SeatState::None,
            Some(pose) if pose.stands => SeatState::Stand,
            Some(gamecraft_sim::SeatPose {
                driver,
                fit: Some(fit),
                lean,
                ..
            }) => SeatState::Fitted {
                driver,
                fit,
                lean: lean as f32,
            },
            Some(pose) => SeatState::of(Some(pose.driver)),
        }
    }

    /// What a renderer is handed for it: whether the seat is a driver's, whether its
    /// occupant stands, the fit, and which way the one in it tips when it goes down there
    /// ([`SeatState::Fitted::lean`]); `None` on foot.
    pub fn parts(self) -> Option<(bool, bool, Option<gamecraft_world::SeatFit>, f32)> {
        match self {
            SeatState::None => None,
            SeatState::Lap => Some((false, false, None, 0.0)),
            SeatState::Wheel => Some((true, false, None, 0.0)),
            SeatState::Stand => Some((false, true, None, 0.0)),
            SeatState::Fitted { driver, fit, lean } => Some((driver, false, Some(fit), lean)),
        }
    }
}

/// A clip a character plays by name (`anim.play`), as the picture draws it
/// (`docs/design/animation.md`, *Playing a clip by name*): plain numbers from what the
/// simulation says ([`PlayState::of`]), for a host's renderer.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayState {
    /// The clip, by the name it was played by.
    pub clip: String,
    /// Where it is, seconds: the simulation's clock.
    pub time_s: f64,
    /// Its share of the picture, 0 to 1.
    pub weight: f32,
    /// Whether it starts over at its end.
    pub looped: bool,
    /// The joints it is a layer over: `body`, `upper_body`, `arms` or `channels`.
    pub layer: String,
}

impl PlayState {
    /// What the simulation says of a play (`gamecraft_sim::Sim::clips_playing`).
    pub fn of(run: gamecraft_sim::ClipPlaying) -> PlayState {
        PlayState {
            clip: run.clip,
            time_s: run.time_s,
            weight: run.weight,
            looped: run.looping,
            layer: run.layer.name().to_string(),
        }
    }
}

/// What a launcher did in a step, as the picture plays it
/// (`docs/design/animation.md`, *The shot*): plain numbers from what the simulation reports
/// (`gamecraft_sim::Shots`), for a host's renderer.
#[derive(Clone, Debug, PartialEq)]
pub struct ShotState {
    /// The entity with the launcher.
    pub entity: EntityId,
    /// What it did.
    pub shot: ShotKind,
    /// Seconds on the simulation's clock when it happened: the tick times the step.
    pub at_s: f64,
    /// Where its muzzle was, world metres: where a flash shows.
    pub point: [f64; 3],
    /// The launcher's numbers at the time, to fit the clip to ([`ShotKind::Fire`]); `None`
    /// when the world no longer has a launcher for the entity, and the clip plays as
    /// authored.
    pub cycle: Option<CycleState>,
    /// The launcher was the mount of the seat `entity` sits on ([`gamecraft_sim::Shots::mount`]):
    /// `point` is the mount's muzzle, where its flash shows in every view.
    pub mount: bool,
}

/// What a launcher did, of what a picture plays (`docs/design/animation.md`, *The shot*): a
/// shot, a pull on an empty magazine, or the selector lever moving to a fire mode. A reload is
/// not one: the picture draws it from the simulation's state of it
/// ([`RenderRequest::reloads`]), never from the shot that began it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    /// A projectile left the muzzle: the clip `fire`, a kick and a muzzle flash.
    Fire,
    /// The trigger was pulled on an empty magazine: the clip `dry`.
    Dry,
    /// The selector lever moved to a fire mode: the clip `selector_<mode>`.
    Selector(FireMode),
}

/// A launcher's numbers as the picture takes them (`gamecraft_world::Launcher`): what a shot's
/// clip and a reload's are fitted to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CycleState {
    /// Seconds between two shots while firing is held (`rate_s`).
    pub rate_s: f64,
    /// Seconds a reload takes (`reload_s`).
    pub reload_s: f64,
}

impl ShotState {
    /// What a picture plays of what the simulation reported of a launcher in `shot`
    /// (`gamecraft_sim::Sim::take_fired`), `launcher` giving the launcher that acts for the
    /// entity as the simulation keeps it: one for each thing it did that a picture plays, in
    /// the order of [`gamecraft_sim::Fired`]; nothing for a report that says no such thing
    /// (a reload alone).
    pub fn of<'a>(
        shot: &gamecraft_sim::Shots,
        launcher: impl FnOnce(EntityId) -> Option<&'a gamecraft_world::Launcher>,
    ) -> Vec<ShotState> {
        let cycle = launcher(shot.entity).map(|l| CycleState {
            rate_s: l.rate_s,
            reload_s: l.reload_s,
        });
        let mut out = Vec::new();
        let mut push = |kind: ShotKind| {
            out.push(ShotState {
                entity: shot.entity,
                shot: kind,
                at_s: shot.tick as f64 * gamecraft_sim::DT,
                point: shot.point,
                cycle,
                mount: shot.mount,
            });
        };
        if shot.fired.fires() {
            push(ShotKind::Fire);
        }
        if shot.fired.is_dry() {
            push(ShotKind::Dry);
        }
        if shot.fired.selects()
            && let Some(mode) = shot.selector
        {
            push(ShotKind::Selector(mode));
        }
        out
    }
}

/// How far a weapon is down, as the picture draws it (`docs/design/held-weapon.md`, *Lowered
/// on a toggle* and *The run pose*; a seat's refusal draws as the toggle's, since 2026-12-09):
/// 0 (up) to 1, from what the simulation says ([`DownState::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DownState {
    /// Lowered on a toggle: low against the chest, the muzzle down.
    pub lowered: f64,
    /// Down because the character runs: low and across the chest.
    pub run: f64,
}

impl DownState {
    /// Up.
    pub const UP: DownState = DownState {
        lowered: 0.0,
        run: 0.0,
    };

    /// The amounts for a weapon the simulation says is down or coming up
    /// (`gamecraft_sim::Sim::weapon_down`): down by what put it down, and that much of the
    /// way up while it comes up (`raising_s` of the whole `raise_s`).
    pub fn of(down: gamecraft_sim::WeaponDown) -> DownState {
        let part = if down.raise_s > 0.0 {
            (down.raising_s / down.raise_s).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let amount = if down.raising_s > 0.0 { part } else { 1.0 };
        match down.by {
            gamecraft_sim::DownBy::Lowered => DownState {
                lowered: amount,
                run: 0.0,
            },
            gamecraft_sim::DownBy::Run => DownState {
                lowered: 0.0,
                run: amount,
            },
            // A seat that refuses the character its own weapon (since 2026-12-09;
            // `design/physics.md`, *Seats*): low against the chest, as the toggle puts it,
            // and staying down while it sits there.
            gamecraft_sim::DownBy::Seat => DownState {
                lowered: amount,
                run: 0.0,
            },
        }
    }
}

/// A reload under way, as the picture plays it (`docs/design/held-weapon.md`, *A visible
/// reload*): what the simulation says of it (`gamecraft_sim::Sim::reload_of`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReloadState {
    /// How far the reload is: 0 as it starts, 1 as it ends.
    pub done: f64,
    /// The weapon was empty when the reload began: the charging handle is pulled at the end.
    pub empty: bool,
    /// The reload's whole time, seconds: what a clip of the weapon's file is fitted to.
    pub total_s: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    /// Picture width, pixels, 16 to 4096.
    pub width: u32,
    /// Picture height, pixels, 16 to 4096.
    pub height: u32,
    /// Where the picture is taken from.
    pub camera: CameraRequest,
    /// The animation clock, seconds: wind and water move with it. The simulation's time while
    /// playing unless the request gives one, else 0.
    pub time_s: f64,
    /// The terrain's own height field under the levelled ground of `heights`
    /// ([`gamecraft_world::Ground::natural`]), `None` when no road flattens the ground. A
    /// renderer applies it as `gamecraft_render::WorldRenderer::set_natural_heights` before it
    /// syncs its scene: the retaining walls of roads stand between the two fields.
    pub natural: Option<std::sync::Arc<HeightField>>,
    /// The character whose body the picture leaves out: the one the camera follows in first
    /// person ([`hidden_body`]), `None` otherwise. A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_hidden_character` before it syncs its scene.
    pub hidden: Option<EntityId>,
    /// Whether the character the camera follows in the first person holds `aiming` in its
    /// stored input: what it carries is then drawn aimed, its sight on the eye's line, and
    /// the view narrowed ([`gamecraft_render::held`]). A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_held` with a settled pose.
    pub aiming: bool,
    /// Whether the world drawn is a running simulation's. In the first person a renderer then
    /// keeps what the character carries out of the solids in front of its eye and off the
    /// ground, as the window does and by the same rule
    /// (`gamecraft_render::obstruct::settled`), and says in its answer what that did (`held`:
    /// `obstructed_m`, `drawn_back_m`, `raised_deg`, and `lifted_m` where the ground lifted
    /// it). False draws it as it is held.
    pub playing: bool,
    /// The magnification the mounts of the weapon of the character the camera follows in the
    /// first person give its aim, while the world plays: the `aim_zoom` of every mount of the
    /// weapon's tree combined (`gamecraft_sim::Sim::aim_zoom`), 1 without such a mount and
    /// while nothing plays. A renderer narrows the aimed field of view through the tangent by
    /// it, met along the aim's way (`gamecraft_render::held::fov_zoomed_deg`).
    pub aim_zoom: f64,
    /// The reload under way for the character the camera follows in the first person, as the
    /// simulation says ([`ReloadState`]): what it carries tilts by it. A renderer applies it
    /// to `gamecraft_render::WorldRenderer::set_held`'s pose. `None` otherwise.
    pub reload: Option<ReloadState>,
    /// How far what the followed character holds is down, in the first person, as the
    /// simulation says ([`DownState`]): what it carries is drawn low and across, off the
    /// sights. A renderer applies it to `gamecraft_render::WorldRenderer::set_held`'s pose
    /// (`gamecraft_render::held::Held::lowered`/`running`). `None` when it is up.
    pub down: Option<DownState>,
    /// How far the character the camera follows in the first person lies, 0 (standing or
    /// crouched) to 1 (prone), as the simulation says of its posture
    /// ([`gamecraft_sim::Posture::lying`]): what it carries then rests at the height of its
    /// sight, where a standing body carries it 20 cm under the eye and the lower part of a
    /// rifle would be under the ground (`docs/design/held-weapon.md`, *Lying*). The window
    /// works its own frame's share out by the same function, so a picture and the window
    /// cannot drift apart. A renderer applies it to
    /// `gamecraft_render::WorldRenderer::set_held`'s pose (`gamecraft_render::held::Held::lying`).
    /// 0 in the third person, while nothing plays, and for a body that does not lie.
    pub lying: f64,
    /// Settled or partial visual focus requested for a first-person picture, 0 to 1.
    /// Focus is window-local, not simulation input.
    pub focus: f64,
    /// Whether the picture looks through the followed character's held view, raised
    /// (`view.render`'s `follow.held_view: "raised"`): what it carries narrows the field of
    /// view, and its overlay and compass face are drawn over the picture
    /// (`gamecraft_render::held_view`). A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_held_view` with a settled frame.
    pub held_view: bool,
    /// `view.render`'s `follow.map`: the map screen drawn over the picture instead of the
    /// world's view (`docs/design/map.md`); `None` for a picture of the world. A renderer
    /// applies it as `gamecraft_render::WorldRenderer::set_map`.
    pub map: Option<MapRequest>,
    /// `view.render`'s `shadow_filter`: the sun's shadow filter of this picture, over the
    /// preset's own; `None` as the preset does.
    pub shadow_filter: Option<PictureShadowFilter>,
    /// `view.render`'s `shadow_radius_m`: the penumbra's radius in the world, metres, 0 to 1;
    /// given only with a filter that spreads over one.
    pub shadow_radius_m: Option<f64>,
    /// `view.render`'s `exposure`: this picture's exposure compensation in stops on top of the
    /// automatic exposure (+1 one stop brighter), -8 to 8, in place of the world's
    /// (`environment.set`); `None`, the world's, as the window shows it. A renderer applies it
    /// as `gamecraft_render::PictureRequest::exposure`.
    pub exposure: Option<f64>,
    /// The reloads under way, by entity ([`ReloadState`]), as the window hands them to
    /// `gamecraft_render::WorldRenderer::set_reloads`: each character's weapon is tilted and
    /// its support hand plays the reload. Empty when nothing plays.
    pub reloads: Vec<(EntityId, ReloadState)>,
    /// How far each character's weapon is down, by entity ([`DownState`]), as the window
    /// hands it to `gamecraft_render::WorldRenderer::set_down`: low against the chest, or low
    /// and across while it runs. Empty when every weapon is up.
    pub downs: Vec<(EntityId, DownState)>,
    /// The clips characters play by name ([`PlayState`]), as the window hands them to
    /// `gamecraft_render::WorldRenderer::set_plays`: each over the locomotion's pose on the
    /// joints of its layer, by its weight. Empty when nobody plays.
    pub plays: Vec<(EntityId, PlayState)>,
    /// What the simulation has of each character's body ([`BodyState`]), by entity; empty
    /// when nothing plays. A renderer poses a model skinned on the canonical skeleton with it,
    /// as the window does (`gamecraft_render::WorldRenderer::set_bodies`); a character left
    /// out stands tall and still.
    pub bodies: Vec<(EntityId, BodyState)>,
    /// How each character moved, tick by tick, up to `tick`
    /// ([`gamecraft_engine::Session::gaits`]); empty when nothing plays. A renderer applies it
    /// as `gamecraft_render::WorldRenderer::set_gaits`, so that where a walking body is in its
    /// stride follows from the tick and not from the pictures taken before. A window's frames
    /// do that for it.
    pub gaits: std::collections::BTreeMap<EntityId, gamecraft_engine::GaitTrack>,
    /// The ruts the wheels of the run left in soft ground ([`gamecraft_sim::Sim::ruts`]), as
    /// the layer stands at `tick`; `None` when nothing plays or no wheel sank. A renderer
    /// applies them as `gamecraft_render::WorldRenderer::set_ruts`.
    pub ruts: Option<gamecraft_sim::Ruts>,
    /// The water on the ground and where it is soaked ([`gamecraft_sim::Sim::runoff_view`]),
    /// as the layer stood at the picture's tick; `None` when nothing plays or nothing stands.
    /// A renderer applies it as `gamecraft_render::WorldRenderer::set_runoff`.
    pub runoff: Option<std::sync::Arc<gamecraft_sim::RunoffView>>,
    /// What the simulation has of each vehicle's wheels ([`gamecraft_sim::WheelState`]), in
    /// the order of its `vehicle` component; empty when nothing plays. A renderer applies
    /// them as `gamecraft_render::WorldRenderer::set_wheels`; a vehicle left out shows its
    /// wheels as the document has them, at rest.
    pub wheels: Vec<(EntityId, Vec<gamecraft_sim::WheelState>)>,
    /// What the simulation has of each vehicle's ring mounts ([`gamecraft_sim::MountState`]),
    /// one per seat of its `vehicle` component that has a `mount`, in the seats' order; empty
    /// when nothing plays. A renderer applies them as
    /// `gamecraft_render::WorldRenderer::set_mounts`; a vehicle left out shows its mounts as
    /// the document has them, at rest.
    pub mounts: Vec<(EntityId, Vec<gamecraft_sim::MountState>)>,
    /// Each character's selected weapon and its current switch, if any.
    pub hands: BTreeMap<EntityId, HandsState>,
    /// The lamps the running simulation switched on or off against the document's word, by
    /// entity (`gamecraft_sim::Sim::lamps_switched`), and where the character the camera
    /// follows in first person looks (`gamecraft_sim::Sim::look`), while the world plays; empty
    /// and `None` when nothing plays. A renderer applies them as
    /// `gamecraft_render::WorldRenderer::set_lamps` and `set_lamp_look`.
    pub lamps: BTreeMap<EntityId, bool>,
    pub lamp_look: Option<(EntityId, [f64; 3])>,
    /// The surfaces the echoes of commanded sounds showed, still shown at `tick`
    /// (`gamecraft_sim::Sim::reveals`), while the world plays; empty when nothing plays or
    /// nothing was echoed. A renderer applies them as
    /// `gamecraft_render::WorldRenderer::set_reveals`.
    pub reveals: Vec<gamecraft_sim::sound::Reveal>,
    /// What the simulation has of the launchers' separable parts
    /// (`gamecraft_engine::PartsState`): held by state, loose in the world, and the nodes of
    /// a weapon's model that are out. A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_held_parts`, `set_loose_parts` and
    /// `set_out_nodes`. Empty when nothing plays.
    pub parts: gamecraft_engine::PartsState,
    /// What the launchers did in the last second of steps ([`ShotState`]), oldest first, as
    /// the window plays each step's `shots`: a weapon's clip plays, what fired is kicked and
    /// a muzzle flash shows. A renderer is handed them with every picture
    /// (`gamecraft_render::WorldRenderer::shot`): the same shot again changes nothing the
    /// second time. With them what the simulation holds that no step reported yet, the shots
    /// `sim.fire` fired in the tick the world stands on. Empty when nothing plays or nothing
    /// was fired.
    pub shots: Vec<ShotState>,
    /// The streaks of the projectiles in flight ([`gamecraft_sim::Projectile::streak`]): a
    /// round's tracer between its ignition and its burnout, the ordinary streak of a shot
    /// that names no round. A renderer applies them as
    /// `gamecraft_render::WorldRenderer::set_effects`. Empty when nothing plays or nothing is
    /// in flight.
    pub tracers: Vec<StreakState>,
    /// The holes and the dust where rounds hit or went through, and the scuffs where they
    /// glanced off, oldest first, placed as the simulation stands at `tick`
    /// (`gamecraft_engine::Session::placed_marks`): each where what it stays on is now, on
    /// the ground, on a body or on an entity that moved. A renderer applies them as
    /// `gamecraft_render::Effects::marks` (`gamecraft_render::marks::Mark::placed`). Empty
    /// when nothing plays or nothing was hit.
    pub marks: Vec<gamecraft_engine::PlacedMark>,
    /// The runs of the effects, for the particles a renderer draws with them
    /// ([`gamecraft_render::WorldRenderer::set_particles`] at `time_s` with `wind`): the
    /// runs the engine lists while the world plays ([`gamecraft_engine::Session::effect_runs`]),
    /// else the standing emitters of the document, warm on `time_s`
    /// ([`gamecraft_engine::effects::document_effects`]), so a picture of a document shows a
    /// steady camp fire. Empty when the world has no effect.
    pub effects: Vec<gamecraft_engine::effects::EffectRun>,
    /// The air's velocity, metres per second ([`gamecraft_world::Environment::wind_vector`]),
    /// for the particles of `effects`.
    pub wind: [f64; 3],
    pub tick: u64,
    /// `view.render`'s `hud`: what the HUD shows over the picture (the profile and what each
    /// widget shows, worked out by the engine, [`gamecraft_engine::Session::hud_shown`]); `None`
    /// for a picture without one. A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_hud`.
    pub hud: Option<HudRequest>,
    /// Session annotations to draw over this picture.
    pub debug_shapes: std::sync::Arc<[gamecraft_world::debug_draw::Shape]>,
    /// `view.render`'s `ui`: the inventory screen over the picture (what it shows, worked out
    /// by the engine, [`gamecraft_engine::Session::ui_view_for`], and the pack's layout);
    /// `None` for a picture without one. A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_inventory`.
    pub ui: Option<UiRequest>,
    /// `view.render`'s `ui: "<menu>"`: a menu over the picture (what it shows with the host's
    /// controls, [`crate::Host::menu_view_of`]); `None` for a picture without one. A renderer
    /// applies it as `gamecraft_render::WorldRenderer::set_menu`.
    pub menu: Option<MenuRequest>,
    /// `view.render`'s `loading`: a loading screen drawn alone in the picture's place, at the
    /// progress the request gives (`docs/design/hud.md`, *Loading screens*); `None` for a
    /// picture of the world. A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_loading` and draws `loading_still`.
    pub loading: Option<LoadingRequest>,
    /// How the interface looks and speaks beyond the packs when a HUD, a screen or the menu
    /// is drawn: the player's settings (the palette, the text size) and the engine's own words
    /// in the language in use (`docs/design/locale.md`); `None` for a picture without
    /// interface. A renderer applies it as `gamecraft_render::WorldRenderer::set_ui`.
    pub look: Option<UiLook>,
}

/// A loading screen in a picture's place ([`RenderRequest::loading`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingRequest {
    /// The screen: the project's of the id asked for, else its default.
    pub screen: std::sync::Arc<gamecraft_project::loading::LoadingScreen>,
    /// Where loading is.
    pub progress: gamecraft_project::loading::Progress,
    /// The title the screen shows.
    pub title: String,
}

/// The interface's look and language for a picture ([`RenderRequest::look`]).
#[derive(Clone, Debug, PartialEq)]
pub struct UiLook {
    /// The player's settings.
    pub settings: gamecraft_project::Settings,
    /// The engine's strings under the packs', and the language in use.
    pub texts: std::sync::Arc<gamecraft_project::locale::CatalogTexts>,
}

/// A menu over a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuRequest {
    /// What the menu shows.
    pub view: gamecraft_project::menu::MenuView,
    /// The row drawn held down (`menu_state`'s `pressed`; a preview's).
    pub pressed: Option<gamecraft_project::menu::Target>,
    /// Whether the view's notice is drawn (`menu_state` names one).
    pub notice: bool,
}

/// The inventory screen over a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct UiRequest {
    /// What the screen shows.
    pub view: gamecraft_project::inventory_ui::ScreenView,
    /// The pack's layout; `None` for plain lists.
    pub layout: Option<std::sync::Arc<gamecraft_project::inventory_ui::Layout>>,
}

/// What the HUD shows over a picture.
#[derive(Clone, Debug)]
pub struct HudRequest {
    /// The profile and what each of its widgets shows.
    pub shown: gamecraft_engine::hud_cmds::HudShown,
}

impl PartialEq for HudRequest {
    fn eq(&self, other: &HudRequest) -> bool {
        self.shown.profile == other.shown.profile && self.shown.shown == other.shown.shown
    }
}

/// The picture's slot selection and switch progress for a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandsState {
    /// Slot in the simulation's hands.
    pub active: usize,
    /// Slot put away, slot drawn, and progress from zero to one.
    pub switching: Option<(usize, usize, f64)>,
}

impl HandsState {
    /// No slot in the hands: every weapon is where it is stowed.
    pub const EMPTY: HandsState = HandsState {
        active: usize::MAX,
        switching: None,
    };

    /// What the characters of the running world have in their hands, for a picture and for the
    /// window alike: the slot of everyone who carries `weapons`, and [`Self::EMPTY`] for
    /// everyone whose seat keeps the hands empty ([`empty_handed`]), however it carries its
    /// weapon.
    pub fn all(sim: &gamecraft_sim::Sim) -> std::collections::BTreeMap<EntityId, HandsState> {
        let carried = sim.carried_weapons().map(|(id, carried)| {
            let switching = carried.switching.map(|s| (s.from, s.to, s.progress()));
            let active = carried.active;
            (id, HandsState { active, switching })
        });
        let empty = sim
            .bodies()
            .map(|(id, _)| id)
            .filter(|&id| empty_handed(sim, id))
            .map(|id| (id, HandsState::EMPTY));
        carried.chain(empty).collect()
    }
}

/// Whether the character `id` sits with no weapon in its hands: a hand of it is on the vehicle
/// (the seat's `hands`), or the seat keeps the weapon it carries of its own quiet (`weapons:
/// false`). The weapon is where it is stowed, or not drawn where it has no such place; the
/// simulation keeps it as it was.
pub fn empty_handed(sim: &gamecraft_sim::Sim, id: EntityId) -> bool {
    sim.seat_place(id).is_some_and(|place| place.holds())
        || (!sim.may_use_own_weapon(id) && sim.weapon_down(id).is_some())
}

/// `view.render`'s `follow.map` (`docs/design/map.md`): a picture of the map screen over a
/// sheet of the project's packs, with what the request draws on it. The camera is nothing
/// here: the sheet and the table under it fill the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct MapRequest {
    /// The sheet, as a pack declares it.
    pub sheet: MapSheet,
    /// How much of it the picture shows: the world point under the picture's middle,
    /// `[x, z]` metres, and the zoom (a multiplier of the sheet's own scale); `None` either:
    /// the whole sheet ([`gamecraft_render::MapView::WHOLE`]).
    pub centre_m: Option<[f64; 2]>,
    pub zoom: Option<f64>,
    /// Where the cursor is, pixels from the picture's top left; `None`: no cursor, and no
    /// grid reference under it.
    pub cursor_px: Option<[f64; 2]>,
    /// The lines and markers drawn on the sheet: the notes file's shape
    /// (`gamecraft_project::MapNotes`), empty when the request gives none.
    pub notes: MapNotes,
    /// The ruler, from and to in world metres.
    pub ruler_m: Option<[[f64; 2]; 2]>,
    /// The protractor: its centre and where its arm points, world metres.
    pub protractor_m: Option<[[f64; 2]; 2]>,
    /// The character whose compass and font the picture takes from what it carries (the item in
    /// its hands, its `item.held_view`, else the first model mounted on its own model:
    /// `gamecraft_render::held_item::view_of`): the readouts are written in its font, and its
    /// compass card lies at `compass_at_m`, turned to the character's heading.
    pub entity: Option<EntityId>,
    /// Where the compass lies on the sheet, `[x, z]` metres; `None`: no compass.
    pub compass_at_m: Option<[f64; 2]>,
}

/// A picture: PNG bytes and what the renderer says about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    /// The encoded PNG.
    pub png: Vec<u8>,
    /// What the renderer says about the picture (the camera it used, counts of what it drew,
    /// problems), merged into the answer of `view.render`. Best an object.
    pub info: Value,
}

/// A frame in the world: where its origin is, world metres, and its turn as a unit quaternion
/// `[x, y, z, w]`, as the documents write a rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SocketFrame {
    pub position: [f64; 3],
    pub rotation: [f64; 4],
}

/// What `attachment.posed` asks a renderer: for each character, the sockets of its own model
/// it wants the frames of (`None` for all of them), and the frame of the weapon it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct PoseRequest<'a> {
    /// The character, and the sockets of its model asked for by name; `None`: every socket
    /// its model has.
    pub entity: EntityId,
    pub sockets: Option<&'a [String]>,
}

/// What a renderer answers [`Pictures::pose`]: per character, each socket asked for with its
/// frame as the last picture would have posed the body (missing when the model has no such
/// socket or the body was not posed), and the frame of the weapon in its hands.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PoseAnswer {
    /// The posed frame of each socket, by name, in world axes.
    pub sockets: BTreeMap<String, Option<SocketFrame>>,
    /// The frame the weapon in the character's hands is drawn at; `None` when it holds none.
    pub weapon: Option<SocketFrame>,
    /// Whether the body was posed by a rig (a model skinned on the canonical skeleton); a
    /// rigid model's sockets have their rest frames.
    pub posed: bool,
}

/// Draws pictures for a [`Host`] (the CLI's is `gamecraft-render` on a headless GPU device).
pub trait Pictures {
    /// Draws `world` with its height field (`None` without terrain). `world` is the world a
    /// picture shows: a host hands [`gamecraft_engine::Session::picture_world`], the running
    /// world while one plays and else the document with every door that stands open where its
    /// panel stands, so what a picture draws is what the queries meet and what a running world
    /// will show (since 2026-12-22; before, the document as it is written, which poses a door's
    /// panel at its closed pose always). `view_revision` changes whenever the world shown
    /// changes: a cache key.
    fn render(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
    ) -> Result<Rendered, String>;

    /// Whether these pictures draw a world from a request ([`Pictures::render`]): the command
    /// line's do. A window's draw the frames of its own window and a prefab alone for its
    /// catalog ([`Pictures::prefab`]), not a world on request, and say so here: `view.render`,
    /// `attachment.posed` and `view.streaming` are then refused for that host as for one
    /// without pictures. The default says yes.
    fn draws_worlds(&self) -> bool {
        true
    }

    /// Draws the prefab alone that `prefab.picture` describes ([`PrefabShot`], made by
    /// `gamecraft_engine::Session::prefab_shot`): `size_px` pixels square, the world of the
    /// shot from its camera, at the clock 0, as a picture of a world is drawn
    /// ([`Pictures::render`] with nothing of a running simulation in the request). The default
    /// is exactly that, so pictures that draw worlds on request need nothing more; a window's
    /// pictures draw it their own way, with a renderer of their own.
    fn prefab(&mut self, shot: &PrefabShot) -> Result<Rendered, String> {
        self.render(&shot.world, None, shot.revision(), &prefab_request(shot))
    }

    /// Poses `world` as a picture drawn with `request` now would (the same bodies, hands and
    /// clock; nothing is kept as a picture) and gives the frames [`PoseRequest`] asks for:
    /// a socket's as the animation and the weapon pose put it, beside which the host gives the
    /// document's rest frame. The default refuses: a renderer that does not pose bodies
    /// cannot say.
    fn pose(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
        ask: &PoseRequest<'_>,
    ) -> Result<PoseAnswer, String> {
        let _ = (world, heights, view_revision, request, ask);
        Err(
            "this host's renderer does not pose sockets; run gamecraft-cli on a machine with a \
             GPU adapter, which sets one up"
                .into(),
        )
    }

    /// What does not fit on a picture of the menus in `views` at the text size `ui_scale`, as
    /// sentences (a title that is cut, a value wider than its column), measured without
    /// drawing: what `menu.check` adds. `fonts` are the bytes of the pack's fonts, the body's
    /// and the titles'. A renderer answers with `gamecraft_render::menu::fit_problems`. The
    /// default measures nothing.
    fn menu_problems(
        &mut self,
        views: &[gamecraft_project::menu::MenuView],
        ui_scale: f64,
        fonts: [Option<&[u8]>; 2],
    ) -> Vec<String> {
        let _ = (views, ui_scale, fonts);
        Vec::new()
    }

    /// Hands over the bytes of an asset file the world's models need, by its path inside a
    /// pack's `assets/` folder (`models/crate.glb`; a `.gltf`'s buffers and images under their
    /// own paths), and of a state machine graph the project has, by its path in a pack
    /// (`graphs/<id>.json`; `docs/design/state-machines.md`). The host calls it before
    /// [`Pictures::render`] for every model asset the world shows that it has not handed over
    /// yet, and again for a model whose files changed
    /// on disk since (`asset.reimport` rewrites a pack's models in place): a picture after
    /// that shows the model as its new bytes read, which a reimport makes the same picture.
    /// The default keeps nothing.
    fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        let _ = (path, bytes);
    }

    /// What the pictures played for the locomotion of the character `entity` at their last
    /// picture or frame ([`Pictures::render`]): the graph, the states still playing with
    /// their shares and clocks, and the parameters it was fed, as JSON for `graph.state`
    /// (`docs/design/state-machines.md`). `None` when the pictures do not pose the entity by
    /// a locomotion graph (not a character's model with locomotion clips, or nothing drawn
    /// yet). The default knows nothing.
    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        let _ = entity;
        None
    }

    /// The fonts of the open project's interface, by their paths inside a pack's `assets/`
    /// folder (`fonts/round.ttf`; `docs/design/ui.md`, *Fonts*): the body's and the titles',
    /// `None` each when no pack names them and the engine's fonts are used. The host calls it
    /// before every [`Pictures::render`] of a project, after the assets are handed over, and
    /// again when the bytes of a font arrived. A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_fonts`. The default draws with its own fonts.
    fn set_fonts(&mut self, body: Option<&str>, title: Option<&str>) {
        let _ = (body, title);
    }

    /// Streams cells near the viewer (`docs/design/streaming.md`): from its next picture on
    /// the renderer keeps the entities, plants and terrain chunks of the cells within the
    /// settings' radius of the view uploaded, and nothing of the cells beyond the band
    /// (`Some`), or the whole world resident again (`None`). A renderer applies it as
    /// `gamecraft_render::WorldRenderer::set_streaming` and `stop_streaming`. The default
    /// keeps the whole world and says it cannot stream.
    fn set_streaming(&mut self, settings: Option<StreamingSettings>) -> Result<(), String> {
        let _ = settings;
        Err(
            "this host's renderer does not stream cells; it needs the command line's pictures \
             or a window"
                .to_string(),
        )
    }

    /// What the pictures this host drew cost and did, for `view.stats` of a host without a
    /// window: each picture of a world ([`Self::render`]) is a frame, and the answer is the
    /// window's ([`Frame::stats`]) under the same names with the same meaning, without what
    /// a picture does not have, which `left_out` names (left out, never 0), over the last
    /// pictures kept; with `reset` true they are forgotten after answering. A renderer
    /// answers it from `gamecraft_render::frame_profile::FrameProfile::picture_summary`. The
    /// error says why there is nothing to tell (no picture drawn yet). The default is
    /// pictures that keep no statistics.
    fn stats(&mut self, reset: bool) -> Result<Value, String> {
        let _ = reset;
        Err("this host's pictures keep no statistics".to_string())
    }

    /// Where the next picture is looked from, world metres: with cells streamed, every cell
    /// within the radius of it is resident from the next picture on. A renderer applies it
    /// as `gamecraft_render::WorldRenderer::set_view_point` before it syncs. The default
    /// keeps nothing.
    fn set_view_point(&mut self, eye: [f64; 3]) {
        let _ = eye;
    }

    /// What the renderer's streamer keeps and waits for, and what its last build kept of the
    /// world and left out (`gamecraft_render::WorldRenderer::streaming`); `None` while
    /// nothing is streamed. The default knows nothing.
    fn streaming(&mut self) -> Option<StreamingReport> {
        None
    }

    /// Names where the cooked far levels of the open project are kept: the folder
    /// (`gamecraft_automation::far_cache::cache_dir` of the root pack and the world) and whether the
    /// host may keep files in it; `None` for a world that is no project. Called before every
    /// [`Pictures::render`] of a project, as the assets are handed over. A renderer applies
    /// it as `gamecraft_render::WorldRenderer::set_far_level_cache`. The default keeps nothing.
    fn set_far_level_cache(&mut self, cache: Option<&Path>, writable: bool) {
        let _ = (cache, writable);
    }
}

/// The request a picture of a prefab alone is drawn with ([`Pictures::prefab`]): the shot's
/// size and camera, the clock at 0, and nothing of a running world (no bodies, no effects, no
/// interface).
fn prefab_request(shot: &PrefabShot) -> RenderRequest {
    RenderRequest {
        width: shot.size_px,
        height: shot.size_px,
        camera: CameraRequest::LookAt {
            position: shot.camera.position,
            target: shot.camera.target,
            fov_y_deg: shot.camera.fov_y_deg,
        },
        time_s: 0.0,
        natural: None,
        hidden: None,
        aiming: false,
        playing: false,
        aim_zoom: 1.0,
        reload: None,
        down: None,
        lying: 0.0,
        focus: 0.0,
        held_view: false,
        map: None,
        shadow_filter: None,
        shadow_radius_m: None,
        exposure: None,
        reloads: Vec::new(),
        downs: Vec::new(),
        plays: Vec::new(),
        bodies: Vec::new(),
        gaits: Default::default(),
        wheels: Vec::new(),
        mounts: Vec::new(),
        ruts: None,
        runoff: None,
        hands: Default::default(),
        lamps: Default::default(),
        lamp_look: None,
        reveals: Vec::new(),
        parts: Default::default(),
        tracers: Vec::new(),
        marks: Vec::new(),
        shots: Vec::new(),
        effects: Vec::new(),
        wind: [0.0; 3],
        tick: 0,
        hud: None,
        debug_shapes: Default::default(),
        ui: None,
        menu: None,
        loading: None,
        look: None,
    }
}

impl CameraRequest {
    /// The character the camera follows, and whether it is in that character's eyes;
    /// `None` for a camera that follows nobody.
    pub fn followed(&self) -> Option<(EntityId, bool)> {
        match self {
            CameraRequest::FirstPerson { entity, .. } => Some((*entity, true)),
            CameraRequest::ThirdPerson { entity, .. } => Some((*entity, false)),
            CameraRequest::Configured {
                settings, entity, ..
            } => entity.map(|id| (id, settings.mode == CameraMode::FirstPerson)),
            CameraRequest::Framing
            | CameraRequest::LookAt { .. }
            | CameraRequest::Stored { .. } => None,
        }
    }

    /// The character whose body a picture from here leaves out ([`hidden_body`]).
    pub fn hidden_character(&self) -> Option<EntityId> {
        self.followed()
            .and_then(|(entity, first_person)| hidden_body(Some(entity), first_person))
    }
}

impl Host {
    /// The sentences for models and decal images no pack provides ([`crate::assets`]): none
    /// in the browser, where the assets of a world are fetched with it and the renderer says
    /// which were not.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn missing_pack_lines(&self) -> Vec<String> {
        Vec::new()
    }
}

/// A network session a host takes part in (`docs/design/networking.md`): a server it runs for
/// clients, a server it joined, or a session of peers met at a relay
/// (`docs/design/rollback.md`). The engine has no socket; the host that owns one hands it
/// over as this, and the `net.*` commands ask it what it knows (AGENTS.md rule 4). A host
/// without one lists them disabled, with the reason.
pub trait NetBackend {
    /// Everything the session knows, as JSON (`net.state`): on a server, per seat its role,
    /// state, entities, inputs (taken, applied, missing), reliable channel, document edits
    /// and the replication's packets, bytes, relevant entities and what the budget deferred;
    /// on a client, its seat, the server's clock, its inputs and what it holds.
    fn state(&mut self) -> Result<Value, String>;

    /// The seat the host held last at a relay, with the relay's address and the token of the
    /// seat's welcome: what `net.join` with no `url` and no `seat` comes back on (the window
    /// keeps it; a host that keeps nothing says `None`, and the command names both
    /// parameters).
    fn seat_held(&mut self) -> Option<(String, u32, u64)> {
        None
    }

    /// Gives a seat of the server a role (`net.role`): `player`, `spectator` or
    /// `game_master`. A client's session, and a host that serves none, refuses it.
    fn set_role(&mut self, seat: u32, role: &str) -> Result<Value, String> {
        let _ = (seat, role);
        Err(
            "net.role: this host does not serve the session; the host that serves it gives \
             roles"
                .to_string(),
        )
    }

    /// Sends a seat of the server away (`net.kick`), telling its client `reason`. A client's
    /// session, and a host that serves none, refuses it.
    fn kick(&mut self, seat: u32, reason: &str) -> Result<Value, String> {
        let _ = (seat, reason);
        Err(
            "net.kick: this host does not serve the session; the host that serves it sends \
             seats away"
                .to_string(),
        )
    }

    /// Whether the network command `id` can run on this host now: `net.host`, `net.join`,
    /// `net.leave` or `net.profile`, with a sentence saying why not when it cannot. What a
    /// host has no socket for it refuses; a backend that can says so itself.
    fn can(&self, id: &str) -> Result<(), String> {
        let _ = id;
        Err(
            "this host has no socket: it can neither serve a world nor join a server; its \
             network session is what another host made"
                .to_string(),
        )
    }

    /// Serves the world `document`, the one this host's session opened, on `port` (0: any free
    /// port; the answer names it) to clients that join it ([`NetBackend::join`])
    /// (`net.host`). `play` says whether the host plays a character of its own meanwhile, as a
    /// window plays its player (kept from the seats); a host that watches plays none, and
    /// every character is the seats'. A host without a player, as the command line's server,
    /// makes nothing of it. The answer says where and that: `{url, port, play}`.
    fn host(&mut self, port: u16, play: bool, document: &World) -> Result<Value, String> {
        let _ = (port, play, document);
        Err("this host cannot serve a world: it has no listening socket".to_string())
    }

    /// Joins, as a client, the server at `url` (`ws://HOST:PORT/`) that serves the world
    /// `document`, this host's (`net.join`). `seat` is the seat to return to when this client
    /// held it before, else a new seat. The answer is the client's first `net.state`.
    fn join(&mut self, url: &str, seat: Option<u32>, document: &World) -> Result<Value, String> {
        let _ = (url, seat, document);
        Err("this host cannot join a server: it has no socket".to_string())
    }

    /// Meets a session of peers at the relay `url` over this host's socket (`net.open
    /// {relay}`, `net.join {url, seat, peers}`; `docs/design/rollback.md`, *The relay*): the
    /// engine's session is opened already, as seat `seat` (0 of a session that opens, 1 or
    /// more of one that is joined) of `settings`, playing `own`; this is the transport from
    /// now on, and the hello goes from the host's first frame. `document` is the world the
    /// host plays, whose fingerprint and engine build the hello states. `token` is the one
    /// the relay gave the seat's holder in its welcome, when this peer comes back on the seat
    /// it left; 0 for a peer that holds none. The answer is the connection's first state:
    /// `{role: "peer", mode: "relay", phase, url, seat}`. A host without a socket refuses it:
    /// it carries the packets itself (net.send, net.receive).
    #[allow(clippy::too_many_arguments)]
    fn peers(
        &mut self,
        url: &str,
        settings: &gamecraft_engine::rollback::RollbackSettings,
        seat: u8,
        own: Option<Vec<EntityId>>,
        name: &str,
        document: &World,
        token: u64,
    ) -> Result<Value, String> {
        let _ = (url, settings, seat, own, name, document, token);
        Err(
            "this host has no socket: a session of peers is met at a relay through one \
             (gamecraft-cli serve --relay); without one the host carries the packets itself \
             (net.send and net.receive), which `relay` left out"
                .to_string(),
        )
    }

    /// Whether this host is a peer over its socket ([`NetBackend::peers`]): then `net.state`,
    /// `net.profile` and `net.leave` are the backend's, over what the engine's session
    /// knows, and net.send and net.receive are refused (the relay carries the packets).
    fn linked(&self) -> bool {
        false
    }

    /// Leaves the session: a server stops serving and lets its seats go, a client closes its
    /// connection, a peer at a relay closes its connection to it (`net.leave`). The answer
    /// says which it was: `{left: "server" | "client" | "peers"}`.
    fn leave(&mut self) -> Result<Value, String> {
        Err("this host is in no network session to leave".to_string())
    }

    /// What the link and the prediction counted (`net.profile`): on a client the packets and
    /// bytes both ways, the round trip, and the prediction's corrections; on a server the
    /// same per seat; on a peer at a relay its phase and what its link counted.
    fn profile(&mut self) -> Result<Value, String> {
        Err("this host is no client of a network session, and serves none".to_string())
    }
}

/// The server a client's host only asks (`docs/design/networking.md`, step 5): the host that
/// joined sends the world's commands to the server as requests over the reliable channel and
/// runs none of them itself, for the world is the server's (AGENTS.md rule 6: one authority).
/// What is the player's own (the HUD, the menus) and every command of the host's own still
/// runs here. The trait is what a window and an MCP server share; the transport behind it is
/// the host's.
pub trait Remote {
    /// Whether `command`, an engine command, goes to the server instead of running here.
    fn forwards(&self, command: &str) -> bool;

    /// Sends `command` with `params` to the server as a request. The answer at once says it
    /// was sent (`{sent: true, request: N}`); the server's own answer comes back later
    /// through the host's channel as a line that names `N`, for whoever asked to read. A host
    /// that has no channel of its own, and can wait, answers with the server's own reply
    /// instead (`gamecraft-cli mcp --net`): an `Err` is then the server's refusal. Every
    /// error names the command, as the host adds nothing to it.
    fn request(&mut self, command: &str, params: &Value) -> Result<Value, String>;
}

/// Whether `command` steps through the history of the document: the engine's `edit.undo` and
/// `edit.redo`, which no host sends to a server ([`Host::forwards`]).
fn is_history(command: &str) -> bool {
    matches!(command, "edit.undo" | "edit.redo")
}

/// The SQL index of an open project (the CLI's is `gamecraft-index`, on Turso): rebuilt from
/// the world, queried with one read-only `SELECT`. Its rows are kept from one open of a
/// project to the next while they are what the project's files load as.
pub trait ProjectIndex: Send {
    /// Brings the rows up to date with the entities and prefabs of `world`, with their string
    /// ids, layers and packs from `project`, and answers what it wrote, as JSON. `content` is
    /// what the project's files load as (the host's number for them): the rows are then made
    /// for those files, and [`ProjectIndex::is_current`] answers `true` for them until the
    /// files change. `None` when the world is not what the files load as (a session that
    /// changed it, or is playing): the rows are for no files then.
    fn rebuild(
        &mut self,
        world: &World,
        project: &Project,
        content: Option<u64>,
    ) -> Result<Value, String>;
    /// Runs one read-only `SELECT` and answers `{columns, rows, truncated}` with at most
    /// `max_rows` rows.
    fn query(&mut self, sql: &str, max_rows: usize) -> Result<Value, String>;
    /// Where the index is stored (a file path), or `None` in memory.
    fn location(&self) -> Option<String>;
    /// Whether the rows are the ones an earlier [`ProjectIndex::rebuild`] made for the files
    /// that load as `content`: `false` in memory and for other files.
    fn is_current(&mut self, content: u64) -> Result<bool, String>;
    /// What was wrong with the index and repaired (a file that could not be read and was made
    /// anew, rows that could not be brought up to date): `None` when all went well; answered
    /// once.
    fn take_warning(&mut self) -> Option<String>;
}

/// Opens project indexes for a [`Host`].
pub trait Indexer {
    /// Opens the index of the project in `project_dir` (stored beside it, in
    /// `.gamecraft-index/`), or in memory when `project_dir` is `None` (the project's folder
    /// is not writable).
    fn open(&mut self, project_dir: Option<&Path>) -> Result<Box<dyn ProjectIndex>, String>;
}

/// The session the servers drive, the open file, the folders they may touch and the pictures.
pub struct Host {
    pub(crate) session: Session,
    /// The `.gamecraft` file the document was opened from or last saved to.
    pub(crate) path: Option<PathBuf>,
    /// The session's revision when the document was last opened, saved or started anew.
    pub(crate) saved_revision: u64,
    pub(crate) access: Access,
    pub(crate) pictures: Option<Box<dyn Pictures>>,
    /// The frame of the window this host is in, for `view.screenshot`, `graph.state` and
    /// `view.stats`; `None` without a window (`view.stats` then tells of the pictures).
    pub(crate) frame: Option<Box<dyn Frame>>,
    /// The network session this host takes part in; without one the `net.*` commands say
    /// that none runs.
    pub(crate) net: Option<Box<dyn NetBackend>>,
    /// The server this host only asks: a client's host sends it the world's commands as
    /// requests and runs none of them itself ([`Remote`]). `None`: every command runs here.
    pub(crate) remote: Option<Box<dyn Remote>>,
    /// The open project, if the document came from one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) project: Option<crate::projects::OpenProject>,
    /// A project opened with the cells round a view read first (`project.open` with `near`)
    /// while the rest of its cells is not read yet: they are read, and the project opened
    /// whole, before any command but a picture ([`crate::projects::Opening`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) opening: Option<crate::projects::Opening>,
    /// Opens the index of a project; without one, `project.query` says an index is needed.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) indexer: Option<Box<dyn Indexer>>,
    /// The assets of the open project, or of the pack the open world file found
    /// (`file.open`): the models measured. Empty without either.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) assets: crate::assets::Catalog,
    /// The sounds of the open project's packs, or of the pack the open world file found,
    /// layered ([`crate::assets::SoundFiles`]): the ambience is handed to the session as it
    /// opens, and a window makes its bank of the whole ([`Host::sound_files`]). `None` without
    /// either.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) sounds: Option<gamecraft_project::SoundCatalog>,
    /// The catalogs of the packs that are open, layered ([`Host::set_catalogs`]).
    pub(crate) catalogs: gamecraft_project::PackCatalogs,
    /// The model assets whose files the renderer was given since the assets were set.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) provided: std::collections::BTreeSet<String>,
    /// What the hand-overs looked at for the files entities name: the next one looks only at
    /// the entities that changed since. Forgotten wherever `provided` is, since a changed
    /// catalog of assets may now provide what was missing.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) looks: gamecraft_world::named::Looks,
    /// The folder of the pack whose assets are open: the open project's root pack, or the
    /// pack of the open world file.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) pack: Option<PathBuf>,
    /// The menu files of the packs that are open, read again when they change
    /// ([`Host::poll_menu_files`]); `None` without a pack.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) menu_files: Option<crate::menu_files::MenuFiles>,
    /// The pack a world file takes its assets from when `file.open` names none (the host's
    /// `--pack DIR`); it overrides the pack above the file too.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) default_pack: Option<PathBuf>,
    /// The folder a relative `path` of a save lies in, as the host named it
    /// ([`Host::set_save_root`]); `None`: by what is open ([`Host::save_root`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) save_root: Option<PathBuf>,
    /// The user's data folder as the host named it ([`Host::set_data_dir`]); `None`: the
    /// platform's own ([`crate::saves::data_dir`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) data_dir: Option<PathBuf>,
    /// The controls: every action with its bindings, layered (`crate::controls`). The host's,
    /// not the document's: never hashed and never in a journal.
    pub(crate) controls: gamecraft_engine::controls::ActionMap,
    /// Where the host keeps a game's saves by slot (`crate::saves`); `None`: a native host
    /// keeps them in its save root (`Host::save_root`), a page keeps none.
    pub(crate) saves: Option<Box<dyn crate::saves::SaveSlots>>,
    /// The saved games of the slots as last listed for the menus; `None` when they are to be
    /// listed again (after a save or a load).
    pub(crate) saves_listed: Option<Vec<gamecraft_project::menu::SaveRow>>,
}

/// Milliseconds since the process started: the clock the session times what it derives with.
#[cfg(not(target_arch = "wasm32"))]
fn clock_ms() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1000.0
}

/// The session's clock (`Session::set_clock`): the machine's on a native host, none in the
/// page, where a command's `ms` (how long `nav.build` took, ...) are null.
#[cfg(not(target_arch = "wasm32"))]
fn session_clock() -> Option<fn() -> f64> {
    Some(clock_ms)
}

/// The session's clock in the page: none.
#[cfg(target_arch = "wasm32")]
fn session_clock() -> Option<fn() -> f64> {
    None
}

impl Host {
    /// A host editing `world`, with no open file and no renderer: `view.render` answers with an
    /// error that says a renderer is needed.
    pub fn new(world: World, access: Access) -> Host {
        let mut session = Session::new(world);
        session.set_clock(session_clock());
        Host {
            saved_revision: session.revision(),
            session,
            path: None,
            access,
            pictures: None,
            frame: None,
            net: None,
            remote: None,
            #[cfg(not(target_arch = "wasm32"))]
            project: None,
            #[cfg(not(target_arch = "wasm32"))]
            opening: None,
            #[cfg(not(target_arch = "wasm32"))]
            indexer: None,
            #[cfg(not(target_arch = "wasm32"))]
            assets: std::collections::BTreeMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            sounds: None,
            catalogs: gamecraft_project::PackCatalogs::default(),
            #[cfg(not(target_arch = "wasm32"))]
            provided: std::collections::BTreeSet::new(),
            #[cfg(not(target_arch = "wasm32"))]
            looks: gamecraft_world::named::Looks::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pack: None,
            #[cfg(not(target_arch = "wasm32"))]
            menu_files: None,
            #[cfg(not(target_arch = "wasm32"))]
            default_pack: None,
            #[cfg(not(target_arch = "wasm32"))]
            save_root: None,
            #[cfg(not(target_arch = "wasm32"))]
            data_dir: None,
            controls: gamecraft_engine::controls::ActionMap::defaults(),
            saves: None,
            saves_listed: None,
        }
    }

    /// The same host, keeping a game's saves by slot where `slots` keeps them
    /// (`crate::saves`): `sim.save` with a `slot` writes there, `sim.load` with one reads
    /// there, and the `saves` items of its menus list them. A page hands over its local
    /// storage, an embedder where it keeps them; a native host with no store keeps them in
    /// its save root (`Host::save_root`), which a window uses as it is.
    pub fn with_saves(mut self, slots: Box<dyn crate::saves::SaveSlots>) -> Host {
        self.saves = Some(slots);
        self
    }

    /// [`Host::with_saves`] as a change: from now on the saves are kept there.
    pub fn set_saves(&mut self, slots: Box<dyn crate::saves::SaveSlots>) {
        self.saves = Some(slots);
        self.saves_listed = None;
    }

    /// Where this host keeps a game's saves by slot: the store it was given, else (a native
    /// host) its save root (`crate::saves::Host::save_root`: the open project's
    /// `saves/<world>/`, else a folder of the user's data for the open world). The error says
    /// there is none and what to give.
    pub(crate) fn slots(&self) -> Result<Box<dyn crate::saves::SaveSlots + '_>, String> {
        if let Some(slots) = self.saves.as_deref() {
            return Ok(Box::new(slots));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(root) = self.save_root() {
            return Ok(Box::new(crate::saves::FolderSlots::new(root)));
        }
        Err(
            "this host keeps no saves by slot (no user data folder is known and no project is \
             open); give an absolute `path` (a .json file inside the write root), or run a host \
             that keeps a game's saves (a window, or one that knows the user's data folder)"
                .to_string(),
        )
    }

    /// Whether anything keeps a game's saves by slot here: a store the host was given, else
    /// (a native host) its save root.
    pub fn keeps_saves(&self) -> bool {
        if self.saves.is_some() {
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.save_root().is_some() {
            return true;
        }
        false
    }

    /// The saved games of the host's slots, newest first, as `sim.saves` answers them and
    /// the menus' `saves` items show them. A host that keeps none (no store, no save root)
    /// has none to show: an empty list, so that a menu opened there draws its "no saves"
    /// words and the command's example runs anywhere. [`Host::saves`] keeps the error that
    /// says what to give.
    pub fn listed(&self) -> Result<Vec<gamecraft_project::menu::SaveRow>, String> {
        if !self.keeps_saves() {
            return Ok(Vec::new());
        }
        self.saves()
    }

    /// The saved games of the host's slots, newest first: the error says when the host keeps
    /// none.
    pub fn saves(&self) -> Result<Vec<gamecraft_project::menu::SaveRow>, String> {
        self.slots()?.list()
    }

    /// The saved games of the host's slots for the `saves` items of its menus: listed again
    /// when a save or a load may have changed them since the last time
    /// ([`crate::saves`]); handed over to the session, which works the menus' views out. A
    /// host that keeps none shows none; a store that cannot be listed now shows none too,
    /// and is asked again next time.
    pub(crate) fn sync_menu_saves(&mut self) {
        if let Some(listed) = &self.saves_listed {
            self.session.set_menu_saves(listed.clone());
            return;
        }
        match self.listed() {
            Ok(listed) => {
                self.session.set_menu_saves(listed.clone());
                self.saves_listed = Some(listed);
            }
            Err(_) => self.session.set_menu_saves(Vec::new()),
        }
    }

    /// The same host, taking the assets of a world file from the pack in `dir` when
    /// `file.open` names no `pack`: where a command line's `--pack DIR` lands. The folder
    /// must lie inside the read root when a world file is opened.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_pack(mut self, dir: PathBuf) -> Host {
        self.default_pack = Some(dir);
        self
    }

    /// The folders automation may touch from now on (a host that opened a world file with a
    /// wider reach, to hand its pack over, narrows itself to what a server was started with).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_access(&mut self, access: Access) {
        self.access = access;
    }

    /// The same host, indexing projects with `indexer` (`project.query`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_indexer(mut self, indexer: Box<dyn Indexer>) -> Host {
        self.indexer = Some(indexer);
        self
    }

    /// The same host; in the browser there is no index, and the indexer is not kept.
    #[cfg(target_arch = "wasm32")]
    pub fn with_indexer(self, indexer: Box<dyn Indexer>) -> Host {
        drop(indexer);
        self
    }

    /// Where the cooked far levels of the open project are kept ([`crate::far_cache`]): the
    /// cache folder in the root pack's folder, and whether this host may keep files in it
    /// (the folder is inside the write root, or the host owns its files). `None` without an
    /// open project. For a window that draws for itself, as [`Host::hand_over_assets`] is.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn far_level_cache(&self) -> Option<(PathBuf, bool)> {
        let open = self.project.as_ref()?;
        Some((
            crate::far_cache::cache_dir(&open.dir, open.project.world()),
            crate::far_cache::may_write(&self.access, &open.dir),
        ))
    }

    /// The sounds of the open project's packs, or of the pack the open world file found
    /// ([`crate::assets::SoundFiles`]): the `sounds` of every pack layered by id and a reader
    /// of their files from the pack that has each. What a window makes its bank of and reads
    /// its music through. `None` without a project or a world file's pack, and in the browser
    /// (the page fetches its sounds itself).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sound_files(&self) -> Option<crate::assets::SoundFiles> {
        self.sounds.clone().map(|catalog| {
            crate::assets::SoundFiles::new(catalog).with_assets(
                self.assets
                    .iter()
                    .map(|(path, asset)| (path.clone(), asset.dir.clone())),
            )
        })
    }

    /// Reads the rest of the cells of a project opened round a view (`project.open` with
    /// `near` or `at_start`) and makes the document whole, as the next command that is not a
    /// picture would: for a host that reads the document itself before it runs one (a window
    /// starting its game). Nothing to do, and no error, when nothing waits.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_the_rest(&mut self) -> Result<(), String> {
        self.finish_open()
    }

    /// The open project and its folder, if the document came from one on a native host.
    pub fn project(&self) -> Option<(&Project, &Path)> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.project.as_ref().map(|p| (&p.project, p.dir.as_path()))
        }
        #[cfg(target_arch = "wasm32")]
        None
    }

    /// Keeps the catalogs of the packs that are open and hands the session those that are its
    /// own, with their effect presets: the same for a project, a world file's pack and a
    /// bundled game's page. The document is handed its part before it is the session's
    /// ([`gamecraft_project::PackCatalogs::give`]).
    pub fn set_catalogs(
        &mut self,
        catalogs: gamecraft_project::PackCatalogs,
        presets: Vec<gamecraft_world::EffectPreset>,
    ) {
        self.session.set_graphs(catalogs.graphs.clone());
        self.session.set_marking_catalog(catalogs.markings.clone());
        self.session.set_effect_presets(presets);
        self.session
            .set_material_catalog(catalogs.materials.clone());
        self.session
            .set_inventory_layout(catalogs.inventory.clone());
        self.session.set_setting_defaults(catalogs.settings.clone());
        self.catalogs = catalogs;
    }

    /// The map sheets the open packs declare, by name (`docs/design/map.md`): those of the
    /// open project, or of the pack the open world file found.
    pub fn maps(&self) -> &std::collections::BTreeMap<String, gamecraft_project::MapSheet> {
        &self.catalogs.maps
    }

    /// The same host, drawing pictures with `pictures`.
    pub fn with_pictures(mut self, pictures: Box<dyn Pictures>) -> Host {
        self.set_pictures(pictures);
        self
    }

    /// The same host, drawing pictures with `pictures` from now on ([`Host::with_pictures`]
    /// as a change: a host made without a renderer that gets one). Pictures that draw a world
    /// on request ([`Pictures::draws_worlds`]) have the session note how its bodies move, tick
    /// by tick ([`Session::keep_gaits`]); a window's do not, and pay nothing for it.
    pub fn set_pictures(&mut self, pictures: Box<dyn Pictures>) {
        self.session.keep_gaits(pictures.draws_worlds());
        self.pictures = Some(pictures);
    }

    /// The same host, taking part in the network session `net` (`net.state` asks it).
    pub fn with_net(mut self, net: Box<dyn NetBackend>) -> Host {
        self.net = Some(net);
        self
    }

    /// The network session this host takes part in from now on ([`Host::with_net`]), or none.
    pub fn set_net(&mut self, net: Option<Box<dyn NetBackend>>) {
        self.net = net;
    }

    /// The server this host only asks from now on, or none: then every command runs here
    /// again ([`Remote`]).
    pub fn set_remote(&mut self, remote: Option<Box<dyn Remote>>) {
        self.remote = remote;
    }

    /// Whether `command` is sent to the server this host asks ([`Remote::forwards`]) instead
    /// of run here: never a command of the host's own, never the history of the document
    /// (`edit.undo`, `edit.redo`: the server does not hold this session's history, and while a
    /// world plays the commands are refused here as there), nor one whose right is `local`
    /// (the HUD, the menus, the music: the player's own, which stays on the client whatever
    /// the remote says).
    pub fn forwards(&self, command: &str) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|remote| remote.forwards(command))
            && crate::commands::find_host_spec(command).is_none()
            && !is_history(command)
            && self.session.spec(command).is_none_or(|spec| {
                gamecraft_engine::right_of(command, spec.scope) != gamecraft_engine::Right::Local
            })
    }

    /// The same host, in a window whose latest frame `frame` gives for `view.screenshot`.
    pub fn with_frame(mut self, frame: Box<dyn Frame>) -> Host {
        self.frame = Some(frame);
        self
    }

    /// The window this host is in from now on, whose latest frame `frame` gives for
    /// `view.screenshot` ([`Host::with_frame`]).
    pub fn set_frame(&mut self, frame: Box<dyn Frame>) {
        self.frame = Some(frame);
    }

    /// The session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The session, to change.
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// Takes the configured session out of the host, retaining its world and runtime assets.
    pub fn into_session(self) -> Session {
        self.session
    }

    /// The `.gamecraft` file the document was opened from or last saved to.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Whether the document changed since it was opened, saved or started anew. Undoing back
    /// to the saved state still counts as a change.
    pub fn is_dirty(&self) -> bool {
        self.session.revision() != self.saved_revision
    }
}

#[cfg(test)]
mod eye_tests {
    use super::Eye;
    use gamecraft_sim::{DT, Sim};
    use gamecraft_world::{Character, Component, EntityDraft, Health, Launcher, Terrain, World};

    fn health(current: f64) -> Component {
        Component::Health(Health {
            max: 100.0,
            current,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        })
    }

    /// A flat world with a character that falls at the origin, and a gun at its side.
    fn downed_from_side() -> Sim {
        let mut world = World::new("eye", 1);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        world.environment.wind_speed_mps = 0.0;
        let who = world
            .add_entity(EntityDraft {
                name: "man".into(),
                position: [0.0; 3],
                components: vec![Component::Character(Character::falling()), health(100.0)],
                ..EntityDraft::default()
            })
            .unwrap();
        let f = gamecraft_math::yaw_forward(90.0);
        let gun = world
            .add_entity(EntityDraft {
                name: "gun".into(),
                position: [0.36 * f.x, 0.0, 0.36 * f.z],
                components: vec![Component::Launcher(Launcher {
                    muzzle_velocity_mps: 922.0,
                    mass_kg: 0.00402,
                    dispersion_mrad: 0.0,
                    damage_per_joule: 1.0,
                    muzzle_height_m: 1.1,
                    sound_range_m: 0.0,
                    ..Launcher::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        sim.fire(gun, Some(270.0), Some(0.0)).unwrap();
        sim.step(1);
        assert!(sim.world().entity(who).is_some_and(|e| e.is_down()));
        sim
    }

    /// The eye of a body that lies rolls with it (`docs/design/death.md`, *The picture*): held
    /// to thirty while the body moves, and level once it rests; the eye itself is where the
    /// simulation has it, on the box at its head end.
    #[test]
    fn the_eye_of_a_body_that_lies_rolls_with_it_and_is_level_at_rest() {
        let mut sim = downed_from_side();
        let who = sim.world().entities().find(|e| e.is_down()).expect("it").id;
        let mut most = 0.0f64;
        let mut rested = false;
        for _ in 0..900 {
            let eye = Eye::of(&sim, who).expect("an eye");
            assert!(eye.roll_deg.is_finite() && eye.roll_deg.abs() <= 30.0 + 1e-9);
            most = most.max(eye.roll_deg.abs());
            if sim
                .fallen(who)
                .is_some_and(|f| f.stage == gamecraft_sim::collapse::FallStage::Resting)
            {
                rested = true;
                break;
            }
            sim.step(1);
        }
        assert!(
            rested,
            "it came to rest; the most it rolled while it moved: {most}"
        );
        let stage = sim.fallen(who).map(|f| f.stage);
        let eye = Eye::of(&sim, who).expect("an eye");
        assert_eq!(
            eye.roll_deg, 0.0,
            "at rest the view is level and free (stage {stage:?}, roll {})",
            eye.roll_deg
        );
        let _ = DT;
        if sim
            .fallen(who)
            .is_some_and(|f| f.lies == gamecraft_world::LiesOn::Side)
        {
            assert!(
                (most - 30.0).abs() < 1e-6,
                "on a side while it moved: {most}"
            );
        }
    }
}
