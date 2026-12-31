//! The GameCraft engine (layer L3): the [`Session`] and its command registry.
//!
//! Every action in GameCraft is a command: an id (`entity.add`) with JSON parameters, described
//! by a [`CommandSpec`] (parameters with types, units, defaults and allowed values, a result, a
//! runnable example and a [`Scope`]). The CLI, the JSON-lines server and the MCP server only
//! dispatch commands by id through [`Session::run`] and print the specs of
//! [`Session::specs`].
//!
//! # The session's two states
//!
//! - **Editing.** [`Session::document`] is the world being edited. A World command runs on a
//!   copy of it; when it succeeds the copy is validated and becomes the document, and the
//!   previous document is one undo step ([`Session::undo`], [`Session::redo`], at most
//!   [`UNDO_LIMIT`] steps), and `edit.undo` and `edit.redo` are the commands of it.
//!   [`Session::transaction`] makes several commands one step, or none.
//! - **Playing.** `sim.start` runs a [`gamecraft_sim::Sim`] on a copy of the document
//!   ([`Session::live`]). World commands then act on the running world, with the same checks,
//!   and leave the document untouched (AGENTS.md rule 6: the game master's hand); there is no
//!   undo meanwhile. `sim.stop` throws the running world away, or with `keep` makes it the
//!   document as one undo step.
//!
//! [`Session::current_world`] is whichever of the two is shown, [`Session::view_revision`]
//! changes whenever it does, and [`Session::current_heights`] is its derived height field.
//!
//! Parameters are checked against the spec before a handler runs; every error is a
//! [`CommandError`] whose sentence starts with the command id. No input makes a command panic
//! (`tests/panic_hunt.rs` runs every command of the registry with hostile parameters).
//!
//! # Where a new command goes
//!
//! Commands live in one module per area, each with its own `SPECS` list of
//! `Registration { spec, handler }`: `world_cmds.rs`, `entity_cmds.rs`, `play_cmds.rs`, `plan_cmds.rs`,
//! `placement_cmds.rs`,
//! `inspect_cmds.rs`, `scenario_cmds.rs`, `timer_cmds.rs`, `aim_cmds.rs`, `gm_cmds.rs`, `side_cmds.rs`,
//! `terrain_cmds.rs`, `soil_cmds.rs`, `view_cmds.rs`, `road_cmds.rs`, `marking_cmds.rs`, `water_cmds.rs`,
//! `attachment_cmds.rs`, `nav_cmds.rs`, `body_cmds.rs`, `expr_cmds.rs`, `edit_cmds.rs`, ....
//! A handler is a `fn` of its scope: a World handler
//! edits a copy of the world (`fn(&mut Edit, Params)`), a Query handler reads the session
//! (`fn(&Session, Params)`),
//! a Play handler works on the play state (`fn(&mut Session, Params)`). Add the command to its
//! module's `SPECS`; a new module is one more line in `MODULES` in `session.rs`. Its spec's
//! `example` must run on [`example_world`] (`tests/examples.rs` checks every one), and the
//! panic hunt picks the new command up by itself.

mod actuator_cmds;
mod ai_cmds;
mod aim_cmds;
mod ambience_cmds;
mod anim_cmds;
mod arrivals;
mod attachment_cmds;
mod audio_cmds;
mod body_cmds;
mod burst_cmds;
mod camera_cmds;
mod catalog_cmds;
mod clock_cmds;
mod collapse_cmds;
mod combat_cmds;
pub mod controls;
mod debug_cmds;
mod door_cmds;
mod drag_cmds;
mod drivetrain_params;
mod edit_cmds;
mod effect_cmds;
pub mod effects;
mod engine_sound;
mod engine_sound_cmds;
mod entity_cmds;
mod error;
mod example;
mod expr;
mod expr_cmds;
mod felling_cmds;
mod find_cmds;
mod gait;
mod geometry_cmds;
mod gm_characters_cmds;
mod gm_cmds;
mod gm_group_cmds;
pub mod graph_cmds;
mod held;
pub mod hud_cmds;
mod inspect_cmds;
mod inventory_cmds;
mod joint_cmds;
pub mod journal;
mod journal_cmds;
pub mod loading;
mod locale_cmds;
pub mod marking_cmds;
mod marks;
pub mod material_cmds;
pub mod menu;
pub mod menu_cmds;
pub mod mixer;
mod mount_cmds;
mod music_cmds;
mod nav_cmds;
mod network_cmds;
mod order_queue;
mod params;
mod park_cmds;
mod parts_cmds;
mod physics_cmds;
mod placement_cmds;
mod plan_cmds;
pub mod plants;
mod plate_cmds;
mod play_cmds;
mod prefab_cmds;
mod prefab_picture_cmds;
mod projectile_cmds;
mod record_cmds;
mod report_cmds;
mod right_cmds;
pub mod rights;
mod road_cmds;
mod road_junction_cmds;
pub mod rollback;
mod runoff_cmds;
pub mod save;
mod save_cmds;
mod scatter_cmds;
mod scenario_cmds;
mod script_cmds;
mod seat_cmds;
mod session;
mod side_cmds;
mod soil_cmds;
pub mod soil_falls;
mod sound_cmds;
mod sound_ways;
mod span;
pub mod spec;
mod sprites_cmds;
mod starting;
mod steer;
mod task_cmds;
mod team_cmds;
mod terrain_bake_cmds;
mod terrain_cmds;
mod throw_cmds;
mod timer_cmds;
mod tool_cmds;
mod tool_sound;
mod tool_sound_cmds;
mod treat_cmds;
mod triggers;
pub mod ui_cmds;
mod vehicle_cmds;
mod view_cmds;
mod walk;
mod water_cmds;
mod world_cmds;

pub use edit_cmds::MAX_EDIT_STEPS;
pub use effects::{
    EFFECT_DEFAULT_BURST, IMPACT_DUST_COUNT, IMPACT_SPARKS_COUNT, IMPACT_SPLASH_COUNT,
    LANDING_SPLASH_COUNT, ORIGINS_KEEP_S, PARTICLES_PER_RUN, PARTICLES_TOTAL, RICOCHET_COUNT_MIN,
    RICOCHET_LIFETIME_SHARE, RICOCHET_SHARE, RUNS_MAX, WHEEL_DUST_PER_S, WHEEL_DUST_START_MPS,
};
pub use engine_sound::VehicleListener;
pub use error::CommandError;
pub use example::{EXAMPLE_SPECIES, example_world};
pub use gait::{GAIT_RELOADS_MAX, GAIT_RUNS_MAX, GaitReload, GaitRun, GaitTick, GaitTrack};
/// Whether a prefab may stand at a place, and why not ([`Session::placement`]).
pub use gamecraft_sim::placement::{Placement, Refusal};
/// How often a host asked the simulation whether one character sees another, for a test
/// that counts what an answer cost ([`gamecraft_sim::sees_asked`]).
pub use gamecraft_sim::sees_asked;
pub use inspect_cmds::MAX_INSPECT_LIMIT;
pub use locale_cmds::Texts;
pub use marks::{
    Anchor, CALIBRE_RANGE_MM, DEFAULT_CALIBRE_MM, FRAME_TOLERANCE_M, ImpactMark, MARKS_MAX,
    MAX_AHEAD_M, MarkRing, Placed, PlacedMark, Shown, anchored,
};
pub use parts_cmds::{LooseState, PartState, PartsState, parts_state};
pub use prefab_picture_cmds::{
    PrefabShot, SIZE_DEFAULT_PX as PREFAB_PICTURE_PX, ShotCamera, prefab_content,
};
pub use rights::{Acts, Right, own_param, own_target, right_of};
pub use session::{Session, TURN_HISTORY_LIMIT, UNDO_LIMIT};
pub use spec::{CommandSpec, ParamSpec, ParamType, Scope, param, spec};
pub use triggers::{Keyed, Recipient, ShownMessage};
