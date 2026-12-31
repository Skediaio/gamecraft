//! The game without a window: the session, the fixed step, the player's controls, the
//! interpolated poses, the cameras and what the scenario tells. The window feeds it keys,
//! mouse movements, control lines and frame times, and draws what it shows.
//!
//! How the world is seen is the world's rule ([`gamecraft_world::View`]: the view a window
//! starts in, whether the third person may be chosen, the crosshair), which the game honours
//! and a [`Start`] can tighten: `--view` names the starting view and `--follow` the character
//! the camera follows. The rule's `game_master` turns an extension on: the game master's mode
//! of the window (`gamecraft-gm`), hooked in here as thinly as it goes (`game::gm`).
//!
//! The session is the source of truth (AGENTS.md rule 1): the game starts the simulation with
//! `sim.start`, stores the player's input with `sim.input` whenever it changes and advances it
//! with `sim.step`, one tick per call so the picture can be interpolated between the last two.
//! What the listener hears (`heard` events of the followed character, or of the host's ear
//! where the camera is while nobody is followed: `sim.listen`) is played by [`audio::Audio`]
//! as the picture shows it arriving; none of it reaches the simulation.

use crate::audio::{Audio, Bank, Hearing, Listener, OwnShot, Shooter, Zones};
use crate::clock::FixedStep;
use crate::input::{Action, Controls, InputRecord, Key};
use crate::notices::Notices;
use crate::pad::{PadConfig, PadMapper, PadState, PadStep};
use crate::pose::{Pose, Poses};
use crate::rig::{self, ViewMode};
use gamecraft_automation::{Access, Host, ShotKind, ShotState, rpc};
use gamecraft_engine::Session;
use gamecraft_engine::controls::{Input, Layer, Seen, install_driving};
use gamecraft_math::{DVec3, yaw_of};
use gamecraft_project::menu::MenuCommand;
use gamecraft_project::{PlayerSetting, PlayerValue, Settings};
use gamecraft_render::WorldRenderer;
use gamecraft_render::foot_ik::{ElbowGround, FootGround, under_elbow, under_feet};
use gamecraft_render::held::{
    AIM_EYE_FOLLOW, Aim, Carried, Focusing, Held, Sway, eye_follow, fov_deg, fov_lens_deg,
    fov_zoomed_deg, lens_magnifies, steadied, turn_share,
};
use gamecraft_render::menu::EguiMeasure;
use gamecraft_render::obstruct::{self, Ahead, Obstruction};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{
    Camera, CameraView, Cycle, Effects, Launch, OwnTracer, Quality, Shot, Tracer, TracerLook,
};
use gamecraft_sim::SpatialIndex;
use gamecraft_sim::ray;
use gamecraft_sim::{DT, Posture, Sim, collisions_pass_over};
use gamecraft_world::Focus;
use gamecraft_world::layers::LayerTable;
use gamecraft_world::{
    CameraLook, CameraMode, CameraTarget, Character, Entity, EntityId, HeightField, World,
    WorldCamera,
};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use web_time::Instant;

// The game master's mode: the hook when the window has the extension, nothing when it is
// built without it (`--no-default-features`).
#[cfg(feature = "game-master")]
mod gm;
#[cfg(not(feature = "game-master"))]
#[path = "game/no_gm.rs"]
mod gm;
// A held item's view of its own (binoculars, a compass): the window's state and hooks.
mod held_view;
mod inventory;
// The map screen (the pack's paper map): the window's state and hooks.
mod map;
// A menu over the window (Escape opens the pause menu): the window's state and hooks.
mod menu;
// The window in a network session: `net.host`, `net.join`, and what a joined window shows.
mod net;
// The window's saves by slot: the quick save (F5, F9) and a menu's.
mod quick_save;
#[cfg(not(target_arch = "wasm32"))]
mod reading;
mod starting;
#[cfg(not(target_arch = "wasm32"))]
pub use reading::ReadGame;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use reading::{project_access, world_file_access};
// The pictures of the game master's catalog: asked for by the game, drawn by the view (a
// native window's: a page draws no still).
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(not(feature = "game-master"), allow(dead_code))] // no catalog, no pictures of it
mod tiles;

/// The button actions whose press the simulation spends on its tick and clears from the
/// record it keeps (`vault`, `fire_mode`, `flashlight`): the window sends such a press again
/// when the button is pressed again ([`Game::send_input`]).
const SPENT_PRESSES: [&str; 3] = ["vault", "fire_mode", "flashlight"];

/// What the renderer is handed about lamps before each sync ([`Game::lamps`],
/// [`gamecraft_render::WorldRenderer::set_lamps`] and [`gamecraft_render::WorldRenderer::set_lamp_look`]):
/// the lamps the running simulation switched against the document's word, by entity, and where
/// the player's character looks (its spot points that way).
pub type Lamps = (BTreeMap<EntityId, bool>, Option<(EntityId, [f64; 3])>);

/// How long the start of a game took, in milliseconds ([`Game::start_timings`],
/// [`Game::open_line`]): what `project.open` reports of its own phases, the whole open, and the
/// start of the simulation (the document validated, hashed once, its solids and the spatial
/// index built, a body per character).
#[derive(Clone, Debug, PartialEq)]
pub struct StartTimings {
    /// `project.open`'s (or `project.new`'s) `timings_ms`: `{packs, cells, assets, heightmap,
    /// terrain, document, index, total}`, a phase the project does not have being null;
    /// `None` for a world that was not opened from a project.
    pub project: Option<Value>,
    /// `project.open`'s `near` when the project was opened from the cells round its world's
    /// start view (`at_start`): `{at, from, radius_m, read_first: [[cx, cz]], unread}`, the
    /// cell files read first and how many were read after them. `None` for a world that is
    /// not saved in cells or records no start, and for anything but a project.
    pub near: Option<Value>,
    /// The whole of `project.open` or `file.open`: 0 for a world given as it is.
    pub open_ms: f64,
    /// `sim.start` at the game's start (0 until it ran).
    pub sim_start_ms: f64,
}

impl StartTimings {
    /// One line: the world, its entities, the phases of the open and the start of the
    /// simulation. A clock runs only here, in the window (never in the simulation).
    pub fn line(&self, world_name: &str, entities: usize, index_members: usize) -> String {
        let mut line = format!("GameCraft opened the world `{world_name}` ({entities} entities)");
        match &self.project {
            Some(Value::Object(timings)) => {
                let phase = |name: &str| {
                    timings
                        .get(name)
                        .and_then(Value::as_f64)
                        .map_or_else(|| "none".to_string(), |ms| format!("{ms:.0}"))
                };
                line.push_str(&format!(
                    " in {:.0} ms (the files read {}, the cells resolved into a world {}, the \
                     models measured {}, the heightmap {}, the terrain cache {}, the document \
                     {}, the index {})",
                    self.open_ms,
                    phase("packs"),
                    phase("cells"),
                    phase("assets"),
                    phase("heightmap"),
                    phase("terrain"),
                    phase("document"),
                    phase("index"),
                ));
            }
            _ => line.push_str(&format!(" in {:.0} ms", self.open_ms)),
        }
        if let Some(near) = &self.near {
            let count = |key: &str| {
                near.get(key).map_or(0, |v| {
                    v.as_array()
                        .map_or_else(|| v.as_u64().unwrap_or(0), |list| list.len() as u64)
                })
            };
            line.push_str(&format!(
                ", the {} cell files round its start {} read first and {} after them",
                count("read_first"),
                near.get("at").unwrap_or(&Value::Null),
                count("unread"),
            ));
        }
        line.push_str(&format!(
            " and started its simulation in {:.0} ms (the document validated and hashed, the \
             solids and the spatial index of {index_members} members built)",
            self.sim_start_ms
        ));
        line
    }
}

/// Whom the window's camera follows, or why it shows the whole world from above
/// ([`Game::follows`]). Printed as one line when the window starts and whenever it changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Follows {
    /// The character `id`, named `name`: from its eyes or from behind it (`view`).
    Character {
        /// The character followed.
        id: EntityId,
        /// Its name.
        name: String,
        /// From its eyes, or from behind it.
        view: ViewMode,
    },
    /// The world named `world` has no character to follow.
    NoCharacter {
        /// The world's name.
        world: String,
    },
    /// The world camera, with its current target when it has one.
    Configured {
        /// Mode of the world camera.
        mode: CameraMode,
        /// Entity followed by the world camera.
        target: Option<EntityId>,
    },
    /// The world camera could not resolve its pose.
    InvalidWorldCamera(String),
    /// The game master's free camera is up ([`crate::game::gm`]): the window follows nobody
    /// until the mode is left.
    GameMaster,
    /// The character `name` that was named (`--follow`) is not in the world `world`: it was
    /// removed, or is a character no longer.
    Gone {
        /// The world's name.
        world: String,
        /// The name that was given.
        name: String,
    },
    /// The camera of the character `id`, named `name`, is not valid: `why`.
    InvalidCamera {
        /// The character that was to be followed.
        id: EntityId,
        /// Its name.
        name: String,
        /// What is wrong with its camera.
        why: String,
    },
}

/// What the camera does this frame: follows the player from `camera`, or frames the whole
/// world, for a reason.
enum Sight {
    /// The player's camera.
    Follow {
        /// The character followed.
        id: EntityId,
        /// Its camera.
        camera: CameraView,
    },
    /// A fixed or target-relative world camera.
    Configured {
        camera: CameraView,
        mode: CameraMode,
        target: Option<EntityId>,
    },
    /// The game master's free camera.
    Free(Camera),
    /// The whole world framed, because `why`.
    Frame(Follows),
}

impl fmt::Display for Follows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Follows::Character { id, name, view } => {
                write!(f, "The window follows `{name}` (entity {}), {view}.", id.0)
            }
            Follows::NoCharacter { world } => write!(
                f,
                "The window shows the whole world from above: the world `{world}` has no \
                 character to follow. Add one (entity.add with a `character` component) and \
                 the window follows it."
            ),
            Follows::Configured { mode, target } => {
                write!(f, "The window uses the world's {mode:?} camera")?;
                if let Some(id) = target {
                    write!(f, " on entity {}", id.0)?;
                }
                write!(f, ".")
            }
            Follows::InvalidWorldCamera(why) => {
                write!(f, "The window frames the world: {why}")
            }
            Follows::GameMaster => write!(
                f,
                "The window shows the game master's free camera (F10 returns to your character)."
            ),
            Follows::Gone { world, name } => write!(
                f,
                "The window shows the whole world from above: the character `{name}` to follow \
                 (--follow) is gone from the world `{world}`. Add a character named `{name}` \
                 (entity.add with a `character` component) and the window follows it."
            ),
            Follows::InvalidCamera { id, name, why } => write!(
                f,
                "The window shows the whole world from above: the camera of `{name}` (entity \
                 {}) is not valid: {why}",
                id.0
            ),
        }
    }
}

/// How a window asks a game to start: the view to open in, the character to follow and how
/// wide the player's camera sees, as `gamecraft --view first|third --follow NAME --fov DEG`
/// gives them, and the sound. What is left out is the world's own: its starting view
/// ([`gamecraft_world::View`]), its first character in id order and its field of view
/// (`view.fov_y_deg`); the sound at full volume.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    /// The view to start in, whatever view the world says it starts in.
    pub view: Option<ViewMode>,
    /// The name of the character the camera follows, matched as the engine matches names
    /// (without regard to case and spaces around); of several, the first by id.
    pub follow: Option<String>,
    /// The player's own vertical field of view, degrees (`--fov`, `?fov=`), over the world's
    /// `view.fov_y_deg`; `None` is the world's.
    pub fov: Option<f64>,
    /// The master volume of the sound, 0 to 1 (`--volume`), over the player's own saved one
    /// (the pause menu's Master slider); `None` is the saved one, else 1.
    pub volume: Option<f32>,
    /// Whether nothing sounds. Default false.
    pub muted: bool,
    /// Whether the window opens on the start menu, the simulation waiting for Play
    /// (`game/menu.rs`). Default true; `--play` and [`Game::new`] start at once.
    pub menu: bool,
    /// Whether the simulation starts in slices, a few milliseconds of it at each frame, while
    /// a loading screen shows (`game/starting.rs`): what a window asks. Default false: it has
    /// started when Play, a restart or the constructor returns.
    pub slices: bool,
}

impl Default for Start {
    /// The world's own view and character, sound at full volume, the start menu first.
    fn default() -> Start {
        Start {
            view: None,
            follow: None,
            fov: None,
            volume: None,
            muted: false,
            menu: true,
            slices: false,
        }
    }
}

/// Most characters a refused `--follow` names.
const MAX_LISTED_CHARACTERS: usize = 10;

/// How long the window keeps what a hit struck, seconds: the sound of an impact reaches the ear
/// up to this much later than the hit.
const HIT_KEPT_S: f64 = 1.0;
/// The player's own volumes of the mixer, in the config folder's `gamecraft` folder
/// (beside `controls.json`).
#[cfg(not(target_arch = "wasm32"))]
const MIXER_FILE: &str = "mixer.json";
/// Where the page's local storage keeps the player's own volumes of the mixer.
#[cfg(target_arch = "wasm32")]
const MIXER_KEY: &str = "gamecraft.mixer";

/// Whom the camera follows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Follow {
    /// The first character in id order of the world shown.
    First,
    /// The first character in id order whose name is `name` (`--follow`).
    Named(String),
}

/// Whether `name` is the name asked for: as the engine matches names everywhere, without
/// regard to case and to spaces around.
fn same_name(name: &str, wanted: &str) -> bool {
    name.trim().to_lowercase() == wanted.trim().to_lowercase()
}

/// The character the camera follows in `world` by `follow`: the first character in id order,
/// or the first one of that name. One walk; `None` when there is none.
/// Milliseconds of a frame's `frame_s` seconds (not a number or negative is nothing).
fn frame_s_to_ms(frame_s: f64) -> f64 {
    if frame_s.is_finite() && frame_s > 0.0 {
        frame_s * 1000.0
    } else {
        0.0
    }
}

fn first_character(world: &World, follow: &Follow) -> Option<EntityId> {
    world
        .entities()
        .filter(|e| e.character().is_some())
        .find(|e| match follow {
            Follow::First => true,
            Follow::Named(name) => same_name(&e.name, name),
        })
        .map(|e| e.id)
}

/// `A`, `B` and `C`: a list of names, the last after `and`, or the count of those not listed.
fn join_names(items: &[String], unlisted: Option<&str>) -> String {
    let mut head: Vec<String> = items.to_vec();
    let last = unlisted.map(String::from).or_else(|| head.pop());
    match (head.is_empty(), last) {
        (true, None) => String::new(),
        (true, Some(one)) => one,
        (false, Some(last)) => format!("{} and {last}", head.join(", ")),
        (false, None) => head.join(", "),
    }
}

/// Why `world` has no character named `name`: the end of the sentence that refuses
/// `--follow name`, listing the characters there are (at most [`MAX_LISTED_CHARACTERS`], then
/// how many more).
fn no_character_named(world: &World, name: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    let mut total = 0usize;
    for entity in world.entities().filter(|e| e.character().is_some()) {
        total = total.saturating_add(1);
        if names.len() < MAX_LISTED_CHARACTERS {
            names.push(format!("`{}`", entity.name));
        }
    }
    if names.is_empty() {
        return format!(
            "the world `{}` has no character to follow; add one (entity.add with a `character` \
             component)",
            world.name
        );
    }
    let more = total.saturating_sub(names.len());
    let unlisted = (more > 0).then(|| format!("and {more} more"));
    format!(
        "the world `{}` has no character named `{name}`; its characters are {}",
        world.name,
        join_names(&names, unlisted.as_deref())
    )
}

/// What `start` asks of `world`: whom the camera follows and the view it starts in. A name no
/// character has, or a view the world forbids, is an error naming the flag and the way out.
fn resolve(start: &Start, world: &World) -> Result<(Follow, Option<ViewMode>), String> {
    let follow = match &start.follow {
        None => Follow::First,
        Some(name) => {
            if first_character(world, &Follow::Named(name.clone())).is_none() {
                return Err(format!(
                    "`--follow {name}`: {}",
                    no_character_named(world, name)
                ));
            }
            Follow::Named(name.clone())
        }
    };
    if let Some(view) = start.view
        && !world.view.allows(view)
    {
        return Err(format!(
            "`--view {}`: the world `{}` does not allow the third person (`view.third_person` is \
             false); open it without `--view`, or with `--view first`",
            view.short_name(),
            world.name
        ));
    }
    Ok((follow, start.view))
}

/// The ground under a character's feet from where its ankles stood
/// ([`gamecraft_render::foot_ik::under_feet`], for [`Game::feet_ground`]): a ray down from
/// [`STEP_HEIGHT_M`] over each ankle, as `query.raycast` casts one ([`ray::cast_in`]) through
/// the terrain, a road's surface, a solid's shape and a solid model's collider boxes, what the
/// character's collisions pass over passed over
/// ([`gamecraft_sim::collisions_pass_over`], by the collision layers `layers`).
pub(crate) fn ground_under(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    layers: &LayerTable,
    e: &Entity,
    ankles: &[[f32; 3]],
) -> FootGround {
    under_feet(
        ankles,
        gamecraft_sim::STEP_HEIGHT_M,
        e.position[1],
        |origin, max_m| {
            let (found, looked_at) = ray::cast_counted(
                world,
                heights,
                index,
                origin,
                [0.0, -1.0, 0.0],
                max_m,
                |id| collisions_pass_over(world, layers, e.id, id),
            );
            FOOT_RAYS.with(|rays| {
                let (cast, entities) = rays.get();
                rays.set((
                    cast.saturating_add(1),
                    entities.saturating_add(looked_at as u64),
                ));
            });
            let found = found?;
            Some((found.hit.distance_m, found.hit.normal))
        },
    )
}

thread_local! {
    /// The rays cast for the ground under feet on this thread, and the entities they looked
    /// at ([`foot_rays`]).
    static FOOT_RAYS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// The rays this thread cast for the ground under characters' feet ([`Game::feet_ground`])
/// and the entities those rays looked at, since the thread began: the work, counted
/// (AGENTS.md rule 18). A ray through the index looks at the entities near the foot; one
/// without it looks at every entity of the world.
pub fn foot_rays() -> (u64, u64) {
    FOOT_RAYS.with(Cell::get)
}

/// What a launcher did in a tick of the window's steps, for the renderer
/// ([`gamecraft_render::WorldRenderer::shot`]) and the sound: the engine's note of the step
/// ([`gamecraft_engine::Session::take_shots`]), the same a host without a window takes a
/// picture with ([`gamecraft_engine::Session::shots`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WeaponShot {
    pub entity: EntityId,
    pub kind: Shot,
    /// Seconds on the simulation's clock when it happened.
    pub at_s: f64,
    /// The muzzle, world metres.
    pub point: [f64; 3],
    /// The launcher's numbers at the time, to fit the clip to (`rate_s`, `reload_s`); `None`
    /// when the world no longer has a launcher on the entity, and the clip plays as authored.
    pub cycle: Option<Cycle>,
    /// The ammunition the launcher named for the shot, while it names any: what its sound
    /// and its tracer are taken from.
    pub round: Option<String>,
    /// The mount of the seat `entity` sits on fired, not a weapon of its own
    /// ([`gamecraft_render::WorldRenderer::mount_shot`]).
    pub mount: bool,
}

/// A point of a `sim.step` answer's event, `[x, y, z]`.
fn vec3_of(v: Option<&Value>) -> Option<[f64; 3]> {
    let list = v?.as_array()?;
    let mut it = list.iter().map(Value::as_f64);
    let out = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(out)
}

/// How many jobs that had no room before are asked again at a frame
/// ([`Game::ask_deferred`]): enough that the threads stay busy as the loading uploads, few
/// enough that a frame's ask is small.
#[cfg(not(target_arch = "wasm32"))]
const DEFERRED_BATCH: usize = 4;

/// A world being played in a window.
pub struct Game {
    host: Host,
    controls: Controls,
    pad: PadMapper,
    /// Whether the pad's Back button was pressed behind a screen, not yet read
    /// ([`Game::pad_back`]).
    pad_back_pressed: bool,
    /// Whether the platform dated an event of a pad since the game began: one is in use
    /// ([`Game::pad_in_use`]).
    pad_seen: bool,
    step: FixedStep,
    poses: Poses,
    view: ViewMode,
    camera_mode: Option<CameraMode>,
    /// How far the player's weapon has moved to the sights, the lag of its look behind the
    /// view's, and what the aim button asked at the frame before ([`Game::held`]).
    aim: Aim,
    sway: Sway,
    lag_deg: [f64; 2],
    aiming_asked: Option<bool>,
    /// How far the view has focused while the aim button is held past a click, and what asked
    /// at the frame before ([`Game::held_motion`]).
    focus: Focusing,
    focusing_asked: Option<bool>,
    /// How the view focuses with what the player carries, at the hip and on its sight
    /// (`focus_zoom`, `focus_steady` of the weapon's hold and of the optic's reticle; the
    /// defaults with nothing carried): read once a frame, for the camera ([`Game::sight_kicked`]).
    view_focus: (Focus, Focus),
    /// Where the held weapon is kept out of the solids in front of the eye, on its way to
    /// where they make it go ([`Game::held_from`]).
    obstruction: Obstruction,
    /// Whether a solid was in front of the eye at the last frame drawn: the aim is let go
    /// while so ([`Game::obstructed`]).
    obstructed: bool,
    /// How far the player's weapon is lowered out of the view (the player is on a vault),
    /// and what asked at the frame before.
    lower: Aim,
    lowering_asked: Option<bool>,
    /// A press of `raise_held` that waits for the player's next record: the weapon in its
    /// hands is lowered on a toggle (`sim.input`'s `raise_held`), the simulation's own.
    raise_asked: Option<EntityId>,
    /// A declared action a menu button pressed for the player, waiting for its next record
    /// (`game/menu.rs`, a `press`): in that record as a tap of the action's key is.
    press_asked: Option<(EntityId, String)>,
    /// The held view: how far what the player carries is raised, and its compass card
    /// (`game/held_view.rs`).
    raised: held_view::Raised,
    /// The map screen: the sheet shown, its view, the tools and the notes (`game/map.rs`).
    map: map::MapScreen,
    /// The pointer on the inventory screen (`game/inventory.rs`); whether it is open is the
    /// session's.
    inventory: inventory::InventoryScreen,
    /// The pointer on the open menu (`game/menu.rs`); whether one is open is the session's.
    menu: menu::Menu,
    /// Where the map's notes are kept instead of the config folder (a test, a tool); `None`:
    /// the config folder, natively.
    map_notes_dir: Option<std::path::PathBuf>,
    /// The map screen closed after taking the pointer at its opening: the window is to
    /// capture the pointer again ([`Game::take_pointer_back`]).
    map_pointer_back: bool,
    /// Seconds of frames so far: the clock of the held weapon's motions (the simulation's
    /// stops when it is paused; this one goes on, so nothing jumps when it resumes).
    clock_s: f64,
    quick_save: quick_save::QuickSave,
    /// The person asked for at the last frame ([`Game::asked_view`]): a change of it is
    /// followed at once.
    followed_view: Option<ViewMode>,
    /// Whom the camera follows: the first character, or the one `--follow` named.
    follow: Follow,
    paused: bool,
    /// The input record last stored for the player: a record is sent only when it changes.
    sent: Option<(EntityId, InputRecord)>,
    /// The player sat in a driver's seat at the last look ([`Game::driving_sync`]).
    driving: bool,
    /// The player sat in a seat, a driver's or not, at the last look ([`Game::driving_sync`]).
    seated: bool,
    /// The ring mount the player serves, if any: its vehicle and seat
    /// (`docs/design/physics.md`, *A ring mount*), to bring the controls in step when it
    /// starts to.
    mounted: Option<(EntityId, usize)>,
    notices: Notices,
    /// Whether the notices were read at least once since the start.
    noticed: bool,
    /// Lines for the console, taken by [`Game::take_notices`].
    told: Vec<String>,
    /// What the session of peers said since the last call, a line each, for the page
    /// (`take_peer_lines`): the same lines as `told`.
    peer_lines: Vec<String>,
    /// The script a peer of a session at a relay follows (`Game::follow_script`): the input
    /// records of its character, by tick.
    script: Option<Value>,
    /// The tick a peer's session holds at (`Game::hold_at`): `None` at no tick.
    hold: Option<u64>,
    /// The ticks of time under one that the frames of a session of peers took so far and the
    /// clock did not count yet (`sim.step {frame_ticks}`): a frame of a 144 Hz display takes
    /// less than a tick, and the fraction is kept for the next.
    clock_owed: f64,
    /// The name of the bundled game the window is titled with ([`Game::titled`]); `None`
    /// titles it GameCraft.
    title: Option<String>,
    /// The last error told, so a failing command each frame is told once.
    last_error: Option<String>,
    /// What the hits struck, for the sound of an impact (`impact.<material>`): (point, the
    /// material, the time of the hit).
    hit_materials: Vec<([f64; 3], Option<String>, f64)>,
    /// The shots of the player's own launchers in the last steps, for the sound: the
    /// simulation gives a shooter no `heard` event of its own shot.
    own_shots: Vec<WeaponShot>,
    /// The shots of the last steps, for the renderer: which entity's launcher did what, when
    /// and from which muzzle.
    shots: Vec<WeaponShot>,
    /// Asset files waiting for the view ([`Game::take_assets`]): what the browser fetched.
    assets: Vec<(String, Vec<u8>)>,
    /// What the page fetches while it runs, and what came of it; `None` for a page that has no
    /// assets to fetch.
    #[cfg(target_arch = "wasm32")]
    late: Option<crate::late::LateFiles>,
    #[cfg(target_arch = "wasm32")]
    arrived: crate::web::Arrived,
    /// How many frames read a file of the project themselves ([`Game::poll_assets`]): a count
    /// of work, zero while the reader's threads do the reading.
    frames_reading: u64,
    /// Whether the simulation starts in slices ([`Start::slices`]), the start under way, and
    /// whether the ticks wait for the scene ([`Game::hold_ticks`]), and whether the view's
    /// loading screen is over a world the player has not seen yet ([`Game::hold_input`]).
    slices: bool,
    beginning: Option<starting::Beginning>,
    slice_ms: f64,
    held: bool,
    input_held: bool,
    /// The threads that read the project's files for the view, joined when the game ends.
    #[cfg(not(target_arch = "wasm32"))]
    reader: crate::asset_reader::AssetReader<
        crate::asset_reader::AssetJob,
        crate::asset_reader::ReadAsset,
    >,
    /// The state machine graphs the host handed over so far, for the models the reader reads.
    #[cfg(not(target_arch = "wasm32"))]
    graphs: std::sync::Arc<BTreeMap<String, Vec<u8>>>,
    /// The models the reader read ahead, waiting for the view ([`Game::take_models_ahead`]).
    models_ahead: Vec<gamecraft_render::ModelAhead>,
    /// The variants of the dressed characters' models the reader read ahead, waiting for the
    /// view ([`Game::take_variants_ahead`]).
    variants_ahead: Vec<gamecraft_render::VariantAhead>,
    /// What the reader's threads decoded and baked ahead, waiting for the view
    /// ([`Game::take_decoded_ahead`]): images, road surfaces, terrain layers' images.
    decoded_ahead: gamecraft_render::DecodedAhead,
    /// The budget of all that waits decoded, shared with the view's renderer
    /// ([`Game::decode_budget`]).
    #[cfg(not(target_arch = "wasm32"))]
    decode_budget: gamecraft_render::SharedBudget,
    /// What the reader's threads could not make ahead for lack of room in the budget
    /// ([`crate::asset_reader::Deferred`]), asked again as the frames take results and room
    /// comes free ([`Game::ask_deferred`]).
    #[cfg(not(target_arch = "wasm32"))]
    deferred: Vec<crate::asset_reader::Deferred>,
    /// The files whose images the view uploaded already ([`Game::note_uploaded`]): a
    /// deferred job for one of them is not asked again, its images were decoded on the spot.
    uploaded: BTreeSet<String>,
    /// The player as the last search found it (`seek_player`): the first character in id order
    /// of the world shown. Kept, so that a frame does not walk every entity of a large world
    /// to find it again; [`Game::player`] only checks that it is still a character.
    player: Option<EntityId>,
    /// The window's network session (`game/net.rs`): none, a server it hosts, or a server it
    /// joined.
    net: net::Net,
    /// The character the seat plays once the window joined a server: the window's player
    /// meanwhile ([`Game::player`]), shown as the server's.
    own: Option<EntityId>,
    /// The window's own tick while it is joined: one a step, from where it joined.
    joined_at: u64,
    /// Whether the world waited, nothing playing, when the window joined its session by a
    /// command ([`Game::net_command_ran`]): then leaving it brings the window back there, the
    /// world waiting again under its start menu, as a join the server refused does; else the
    /// world plays here again as after any `net.leave`.
    joined_from_the_start_menu: bool,
    /// The server's answers to the requests the window sent, for the control channel
    /// ([`Game::take_net_lines`]).
    net_lines: Vec<String>,
    /// Whether a command ran since the last search that may have made another entity the
    /// player (a component set on an entity of a lower id, a prefab changed).
    player_stale: bool,
    /// The audio zones of the world shown: the revision of the view they were built at, how
    /// many frames ago, the entity count then, and the zones.
    zones: (Option<u64>, u32, usize, Zones),
    /// The world the zones were built from, or were found to stand for since
    /// ([`Zones::stand`]): what the next look compares the world shown with.
    zones_of: Option<World>,
    /// The world's id counter and entity count at the last search: either moving means an
    /// entity was added or removed, whatever ran the command (a key, a control line, a
    /// trigger between two ticks, the session's own user).
    player_stamp: (EntityId, usize),
    /// How many times the world was searched for its first character (`seek_player`).
    searches: u64,
    /// How long the start took, for [`Game::open_line`].
    start: StartTimings,
    /// The revision of the host's controls when the user's overrides were last kept
    /// ([`Game::keep_controls`]).
    controls_saved: u64,
    /// Whether the window keeps the user's own settings when they change
    /// ([`Game::persist_controls`]): the controls' overrides and the mixer's volumes.
    keeps_controls: bool,
    /// The player's settings when they were last kept ([`Game::keep_settings`]).
    settings_saved: Settings,
    /// Whether the window keeps the settings when they change ([`Game::persist_settings`]).
    keeps_settings: bool,
    /// The world whose records the session holds ([`Game::keep_records`]): what identifies
    /// the open world, `None` until the first look.
    records_of: Option<String>,
    /// How many times a record had changed when the records were last kept
    /// ([`Game::keep_records`]).
    records_saved: u64,
    /// Whether it was told that the records of this world cannot be kept (once).
    records_told: bool,
    /// The settings and the language the renderer was last given ([`Game::apply_ui`]), with
    /// the translator that goes with them.
    /// The fonts of a bundle, as its marker names them ([`Game::set_bundle_fonts`]).
    bundle_fonts: Option<(String, Option<String>)>,
    /// The fonts the renderer was last given ([`Game::apply_fonts`]).
    fonts_given: Option<(String, Option<String>)>,
    ui_given: Option<(
        Settings,
        String,
        Arc<gamecraft_project::locale::CatalogTexts>,
    )>,
    /// How many times a player's volume was set when the mixer's settings were last kept
    /// ([`Game::keep_player_mix`]).
    mix_saved: u64,
    /// The characters of the world shown while nothing plays, and the view revision they were
    /// listed at: while playing they are the simulation's bodies and nothing is cached.
    stopped_characters: (Option<u64>, Vec<EntityId>),
    /// Whether the window opened the project folder itself ([`Game::from_project`]): then the
    /// cooked far levels of the project are kept in it ([`Game::far_level_cache`]), while the
    /// window's automation writes nothing else there. Only where [`Game::far_level_cache`]
    /// exists: natively.
    #[cfg(not(target_arch = "wasm32"))]
    owns_project: bool,
    /// The game master's mode and the character it plays (`game::gm`): nothing without the
    /// cargo feature `game-master`, where nothing reads it.
    #[cfg_attr(not(feature = "game-master"), allow(dead_code))]
    gm: gm::Mode,
    /// The width / height of the last picture asked for, for a camera the game needs between
    /// two frames (the free camera starting from the window's view).
    aspect: Cell<f64>,
    /// What the listener hears, played as the picture shows it arriving
    /// ([`audio`]). The window's own ([`Game::set_audio`]): nothing until it is set.
    audio: Audio,
    /// Where the host's ear was put last (`sim.listen`): nothing while a character is
    /// followed, else the camera's position.
    ear: Option<Option<[f64; 3]>>,
    /// The `heard` events of the ticks run this frame, to play once the picture's time is
    /// known.
    heard: Vec<Value>,
}

/// Reads the files of the music tracks through the packs the host opened
/// ([`gamecraft_automation::SoundFiles`]), by their paths under `assets/`; without a pack
/// every file is missing, and that is told once per track.
#[cfg(not(target_arch = "wasm32"))]
fn pack_loader(files: Option<gamecraft_automation::SoundFiles>) -> crate::audio::Loader {
    match files {
        Some(files) if !files.catalog().packs().is_empty() => {
            Box::new(move |path: &str| files.read(path))
        }
        _ => Box::new(|_path: &str| Err("no pack is open".to_owned())),
    }
}

/// The postures of the characters a running simulation keeps, for the poses shown between
/// two ticks (`None` for every character when nothing plays: standing tall then).
fn postures(live: Option<&Sim>) -> impl Fn(EntityId) -> Option<Posture> + '_ {
    move |id| live.and_then(|sim| sim.posture(id)).copied()
}

/// The person as the setting `view` names it.
fn view_value(view: ViewMode) -> PlayerValue {
    PlayerValue::Name(
        match view {
            ViewMode::FirstPerson => "first",
            ViewMode::ThirdPerson => "third",
        }
        .to_string(),
    )
}

impl Game {
    /// A game of `world`, as its document says it is seen: the simulation is started at once
    /// (`sim.start`), the window starts in the world's view and the first character in id order
    /// is the player. Automation may not read or write files (`Access::default()`).
    pub fn new(world: World) -> Game {
        Game::with_host(
            Host::new(world, Access::default()),
            None,
            0.0,
            Follow::First,
            None,
            &Start {
                menu: false,
                ..Start::default()
            },
        )
    }

    /// A game of `world` as a window asks to start it ([`Start`]): `--follow` names the
    /// character the camera follows and `--view` the view to start in, whatever the world
    /// says. A name no character has, or a view the world forbids, is an error naming the flag.
    /// The start menu is shown first unless `Start::menu` is off.
    pub fn open(world: World, start: &Start) -> Result<Game, String> {
        let (follow, asked) = resolve(start, &world)?;
        Ok(Game::with_host(
            Host::new(world, Access::default()),
            None,
            0.0,
            follow,
            asked,
            start,
        ))
    }

    /// A game of the project in the folder `dir` (natively), as a window asks to start it
    /// ([`Start`]): its packs are read with `project.open`, its models' files go to the view
    /// ([`Game::take_assets`]), and the simulation starts. Automation may read the folder that
    /// holds the project (where a dependency beside it lies) and write nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_project(dir: &std::path::Path, start: &Start) -> Result<Game, String> {
        Game::from_project_world(dir, None, start)
    }

    /// [`Game::from_project`] of the world `world` names (`None`: the project's first, as
    /// `project.open` chooses it).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_project_world(
        dir: &std::path::Path,
        world: Option<&str>,
        start: &Start,
    ) -> Result<Game, String> {
        ReadGame::project(dir, world, start).map(|read| read.into_game(start))
    }

    /// The game a bundle names ([`crate::bundled::Game`]), read from the marker at `marker`:
    /// its project opened with the world it names, or its world file opened as `file.open`
    /// does; the window is titled with the game's name, and its saves lie under the user's data
    /// folder, not in the bundle ([`Self::exported_save_root`]). Natively, as an export's
    /// AppImage or zip starts it (`docs/releasing.md`, *Exporting a game*).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_bundle(
        marker: &std::path::Path,
        game: &crate::bundled::Game,
        start: &Start,
    ) -> Result<Game, String> {
        ReadGame::bundle(marker, game, start).map(|read| read.into_game(start))
    }

    /// The save root of an exported game: under the user's data folder, never in its bundle
    /// (an AppImage is mounted read-only, and at another path at every start, so the bundle's
    /// own path is no identity): a project's by its root pack's id and its world, a world
    /// file's by the game's name and the file's. `None` without a known data folder: then the
    /// rule of what is open holds.
    #[cfg(not(target_arch = "wasm32"))]
    fn exported_save_root(
        host: &gamecraft_automation::Host,
        game: &crate::bundled::Game,
    ) -> Option<std::path::PathBuf> {
        use gamecraft_automation::saves::{game_root, key};
        let data = gamecraft_automation::data_dir()?;
        if let Some((project, _)) = host.project() {
            return Some(game_root(&data, project.root(), project.world()));
        }
        let world = game
            .file
            .as_deref()
            .and_then(|file| std::path::Path::new(file).file_stem())
            .map_or_else(
                || "world".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            );
        Some(game_root(&data, &key(&["game", &game.name]), &world))
    }

    /// Gives the game its sound: the samples of the sounds the host found
    /// ([`gamecraft_automation::Host::sound_files`]: the `sounds` of every pack of the
    /// project, or of the chain of the world file's pack, layered by id, each file read from
    /// the pack that has it), or the window's own when no pack names any, through this
    /// build's output; without one, the reason is told and nothing is played. The same packs
    /// read the files of the music tracks.
    #[cfg(not(target_arch = "wasm32"))]
    fn sound_from(&mut self, bank: Bank, files: Option<gamecraft_automation::SoundFiles>) {
        let loader = pack_loader(files);
        // The console says where the sound goes; the notices are the game's.
        let mut audio = match crate::audio::backend::make() {
            Ok(backend) => {
                crate::say!("sound: through {}", backend.name());
                Audio::new(bank, backend)
            }
            Err(why) => {
                crate::say!("sound: {why}");
                Audio::silent(bank)
            }
        };
        audio.set_music_loader(loader);
        self.set_audio(audio);
    }

    /// A game of the world file `path` (natively), opened as `file.open` opens it: its models
    /// come from the pack `pack` names (a folder with a `pack.json`), else from the nearest
    /// `pack.json` above the file; their files go to the view ([`Game::take_assets`]) and
    /// their bounds to the simulation. The ground is the heightmap's tiles beside the file
    /// (`terrain/heightmap/`, where an export with its assets writes them; without them the
    /// world is shown, nothing plays and the console names the missing tile,
    /// [`Game::take_notices`]). Automation may read the folder that holds the file and
    /// the folder that holds the pack (where a dependency beside it lies) and writes nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_world_file(
        path: &std::path::Path,
        pack: Option<&std::path::Path>,
        start: &Start,
    ) -> Result<Game, String> {
        ReadGame::world_file(path, pack, start).map(|read| read.into_game(start))
    }

    /// A game on `host`'s document, the simulation started: the camera follows `follow` and
    /// every start begins in the view `asked` names, else in the document's. `project` is what
    /// the open answered in `timings_ms`, `open_ms` how long the open took.
    #[allow(clippy::too_many_arguments)]
    fn with_host(
        host: Host,
        project: Option<Value>,
        open_ms: f64,
        follow: Follow,
        asked: Option<ViewMode>,
        start: &Start,
    ) -> Game {
        // A game that opened a project (`from_project`) owns its folder.
        #[cfg(not(target_arch = "wasm32"))]
        let owns_project = project.is_some();
        // A menu file of the packs that is broken stops nothing: whoever makes the game reads
        // here what is wrong with it.
        let menus = host.session().menus();
        for problem in menus.problems.iter().chain(&menus.style_problems()) {
            crate::say!("menus: {problem}");
        }
        // The game master's mode as the world's rule leaves it.
        let gm = gm::Mode::new(&host);
        let mut host = host;
        // The window's pictures: a prefab alone for the catalog's tiles, and no world on
        // request (its frames are the window's own).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(pictures) = gm.pictures() {
            host.set_pictures(pictures);
        }
        // The window's network session is the host's: its commands and the server it asks.
        let net = net::Net::new();
        host.set_net(Some(Box::new(net.clone())));
        host.set_remote(Some(Box::new(net.clone())));
        let mut game = Game {
            host,
            controls: Controls::default(),
            pad: PadMapper::default(),
            pad_back_pressed: false,
            pad_seen: false,
            joined_from_the_start_menu: false,
            step: FixedStep::new(DT),
            poses: Poses::default(),
            view: ViewMode::default(),
            camera_mode: None,
            aim: Aim::HIP,
            sway: Sway::STILL,
            lag_deg: [0.0; 2],
            aiming_asked: None,
            focus: Focusing::NONE,
            focusing_asked: None,
            view_focus: (Focus::default(), Focus::default()),
            obstruction: Obstruction::OPEN,
            obstructed: false,
            lower: Aim::HIP,
            lowering_asked: None,
            raise_asked: None,
            press_asked: None,
            raised: held_view::Raised::default(),
            map: map::MapScreen::default(),
            inventory: inventory::InventoryScreen::default(),
            menu: menu::Menu::default(),
            map_notes_dir: None,
            map_pointer_back: false,
            clock_s: 0.0,
            quick_save: quick_save::QuickSave::default(),
            followed_view: asked,
            follow,
            paused: false,
            sent: None,
            driving: false,
            seated: false,
            mounted: None,
            notices: Notices::default(),
            noticed: false,
            told: Vec::new(),
            peer_lines: Vec::new(),
            script: None,
            hold: None,
            clock_owed: 0.0,
            title: None,
            last_error: None,
            hit_materials: Vec::new(),
            shots: Vec::new(),
            own_shots: Vec::new(),
            slices: start.slices,
            beginning: None,
            slice_ms: crate::loading::SLICE_MS,
            held: false,
            input_held: false,
            zones: (
                None,
                0,
                0,
                Zones::none(gamecraft_world::ENVIRONMENT_DEFAULT),
            ),
            zones_of: None,
            assets: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            late: None,
            #[cfg(target_arch = "wasm32")]
            arrived: crate::web::Arrived::default(),
            frames_reading: 0,
            #[cfg(not(target_arch = "wasm32"))]
            reader: crate::asset_reader::AssetReader::new(
                crate::asset_reader::READER_THREADS,
                std::sync::Arc::new(crate::asset_reader::read_asset),
            ),
            #[cfg(not(target_arch = "wasm32"))]
            graphs: std::sync::Arc::new(BTreeMap::new()),
            models_ahead: Vec::new(),
            variants_ahead: Vec::new(),
            decoded_ahead: gamecraft_render::DecodedAhead::default(),
            #[cfg(not(target_arch = "wasm32"))]
            decode_budget: gamecraft_render::DecodeBudget::shared(),
            #[cfg(not(target_arch = "wasm32"))]
            deferred: Vec::new(),
            uploaded: BTreeSet::new(),
            player: None,
            net,
            own: None,
            joined_at: 0,
            net_lines: Vec::new(),
            player_stale: true,
            player_stamp: (EntityId(0), 0),
            searches: 0,
            start: StartTimings {
                project,
                near: None,
                open_ms,
                sim_start_ms: 0.0,
            },
            stopped_characters: (None, Vec::new()),
            #[cfg(not(target_arch = "wasm32"))]
            owns_project,
            controls_saved: 0,
            keeps_controls: false,
            settings_saved: Settings::default(),
            keeps_settings: false,
            records_of: None,
            records_saved: 0,
            records_told: false,
            ui_given: None,
            bundle_fonts: None,
            fonts_given: None,
            mix_saved: 0,
            gm,
            aspect: Cell::new(16.0 / 9.0),
            audio: Audio::silent(Bank::own()),
            ear: None,
            heard: Vec::new(),
        };
        // `--view` and `--fov` lie over the player's own for the run.
        game.session_mut()
            .set_setting_over(PlayerSetting::View, asked.map(view_value));
        game.set_fov(start.fov);
        game.audio.set_volume(start.volume.unwrap_or(1.0));
        game.audio.set_muted(start.muted);
        let _ = game.host.execute(
            "audio.player.set",
            &json!({"bus": "master", "volume": start.volume.unwrap_or(1.0)}),
        );
        // The game master's keys are bound as the world's rule says, before the controls hold
        // the host's map (the defaults and the pack's came with the host; the user's own are
        // loaded by the window, see [`Game::load_user_controls`]).
        game.gm_install();
        game.controls_saved = game.host.controls().revision();
        game.refresh_controls();
        game.sync_saves();
        // The window steps every frame and replays nothing: the journal's hash after each tick
        // would walk every entity of the world, so it records ticks only.
        game.session_mut().set_journal_hashes(false);
        // The start menu first over the starting view, the simulation waiting for Play; a
        // project without that menu (the engine's own is always there) starts at once.
        if start.menu && game.show_start_menu() {
            game.starting_view();
        } else {
            game.begin_start_unseen();
        }
        game
    }

    /// How long the start of this game took.
    pub fn start_timings(&self) -> &StartTimings {
        &self.start
    }

    /// Where the cooked far levels of the open project are kept ([`Host::far_level_cache`]):
    /// the cache folder in the project's root pack, and whether this window may keep files in
    /// it: the host may (the folder is in its write root), or the window opened the folder
    /// itself and owns it. `None` for a world that is no project, and in the browser.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn far_level_cache(&self) -> Option<(std::path::PathBuf, bool)> {
        self.host
            .far_level_cache()
            .map(|(cache, writable)| (cache, writable || self.owns_project))
    }

    /// One stderr line for the window: how long the open and the start of the simulation took,
    /// phase by phase ([`StartTimings::line`]).
    pub fn open_line(&self) -> String {
        let session = self.session();
        self.start.line(
            &session.current_world().name,
            session.current_world().entity_count(),
            session.live().map_or(0, |sim| sim.index().len()),
        )
    }

    /// Hands over asset files for the view (the browser fetched them), by their paths inside
    /// a pack's `assets/` folder.
    pub fn provide_assets(&mut self, files: Vec<(String, Vec<u8>)>) {
        self.assets.extend(files);
    }

    /// The fonts of the interface, by their paths inside a pack's `assets/` folder
    /// (`fonts/round.ttf`; `design/ui.md`, *Fonts*): the body's and the titles'. A bundled
    /// game names them in its marker ([`Game::set_bundle_fonts`]); else they are the open
    /// project's ([`Host::font_paths`]). The view gives them to the renderer
    /// ([`gamecraft_render::WorldRenderer::set_fonts`]) with their files
    /// ([`Game::take_assets`]).
    pub fn font_paths(&self) -> Option<(String, Option<String>)> {
        if let Some(fonts) = &self.bundle_fonts {
            return Some(fonts.clone());
        }
        // A project's fonts are the host's to name; natively only (the browser opens no project).
        #[cfg(not(target_arch = "wasm32"))]
        return self.host.font_paths();
        #[cfg(target_arch = "wasm32")]
        None
    }

    /// The catalogs of a bundled game, read from beside its world file: what the host and the
    /// session have of an open pack. The world was handed its part before it was opened
    /// ([`crate::bundled::Catalogs::give`]); the user's own controls go over these.
    pub fn set_bundle_catalogs(&mut self, given: crate::bundled::Catalogs) {
        let crate::bundled::Catalogs { read, controls } = given;
        for problem in &read.loading.problems {
            crate::say!("{problem}");
        }
        self.host.set_catalogs(read.catalogs, read.presets);
        self.session_mut().set_loading_screens(read.loading);
        self.host.controls_mut().set_pack(controls);
    }

    /// The fonts of a bundled game's interface, as its marker names them: paths beside its
    /// world file (`assets/fonts/<file>`; `crate::bundled`), here without that folder
    /// (`fonts/<file>`, as [`Game::provide_assets`] hands files over).
    pub fn set_bundle_fonts(&mut self, fonts: Option<(String, Option<String>)>) {
        self.bundle_fonts = fonts;
    }

    /// Reads the fonts a bundled world file's marker names beside the file (`assets/`), for
    /// the view; a file that cannot be read is told on the console and left out.
    #[cfg(not(target_arch = "wasm32"))]
    fn bundle_font_files(
        &mut self,
        file: &std::path::Path,
        fonts: Option<(String, Option<String>)>,
    ) {
        let Some(assets) = file.parent().map(|p| p.join("assets")) else {
            return;
        };
        let Some((body, title)) = &fonts else {
            return;
        };
        for path in std::iter::once(body).chain(title.iter()) {
            match std::fs::read(assets.join(path)) {
                Ok(bytes) => self.assets.push((path.clone(), bytes)),
                Err(e) => {
                    crate::say!(
                        "GameCraft: the font {path} of the bundled game cannot be read: {e}"
                    );
                }
            }
        }
        self.bundle_fonts = fonts;
    }

    /// The asset files the view has not been given yet, every one of them: those handed over,
    /// and (natively) the files the world shows from the open project, waited for until the
    /// reader's threads have read them all ([`crate::asset_reader::AssetReader::wait`]). What
    /// a picture on demand calls (`view.screenshot`), so that it never depends on how far the
    /// reading is; a live frame calls [`Game::poll_assets`].
    pub fn take_assets(&mut self) -> Vec<(String, Vec<u8>)> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut files = std::mem::take(&mut self.assets);
            self.ask_reader(&mut files);
            let read = self.reader.wait();
            self.keep_read(read, &mut files);
            // What had no room before the wait is asked now that results were taken; it is
            // not waited for (a picture on demand does not need it).
            self.ask_deferred();
            files
        }
        #[cfg(target_arch = "wasm32")]
        self.fetched_assets()
    }

    /// The asset files that are ready for the view at a live frame: those handed over, and
    /// (natively) what the reader's threads have read of the files the world shows, in the
    /// order a hand-over that reads on the spot gives them
    /// (`docs/design/streaming.md`, *Reading off the frame*). The frame lists what is new,
    /// asks the reader for it, and neither reads nor waits: a model whose file is not in yet
    /// is not drawn yet, and is at a later frame. Call it before every frame.
    pub fn poll_assets(&mut self) -> Vec<(String, Vec<u8>)> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut files = std::mem::take(&mut self.assets);
            let before = self.reader.done_here();
            self.ask_reader(&mut files);
            let read = self.reader.poll();
            self.keep_read(read, &mut files);
            self.ask_deferred();
            if self.reader.done_here() > before {
                self.frames_reading = self.frames_reading.saturating_add(1);
            }
            files
        }
        #[cfg(target_arch = "wasm32")]
        self.fetched_assets()
    }

    /// Has the page fetch what the world comes to name while it runs ([`crate::late`]).
    #[cfg(target_arch = "wasm32")]
    pub fn fetch_late_files(&mut self, late: Option<crate::late::LateFiles>) {
        self.late = late;
    }

    /// The files handed over, and those of the running page that arrived; what the world came
    /// to name since the last frame is asked for. It never waits.
    #[cfg(target_arch = "wasm32")]
    fn fetched_assets(&mut self) -> Vec<(String, Vec<u8>)> {
        let mut files = std::mem::take(&mut self.assets);
        let Some(late) = &mut self.late else {
            return files;
        };
        if let Some((number, wanted)) = late.ask(self.host.session().current_world()) {
            crate::web::fetch_late(number, wanted, late.counter(), self.arrived.clone());
        }
        for (number, fetched) in self.arrived.take() {
            late.arrive(number, fetched);
        }
        let ready = late.ready();
        for (path, why) in ready.failed {
            crate::web::console(&format!("The asset {path} is not loaded: {why}"));
        }
        files.extend(ready.files);
        files
    }

    /// Asks the reader for what the host wants handed over now, one batch of a job per asset.
    ///
    /// The images of the loading screens and the interface's fonts do not wait their turn:
    /// they are read here, into `files`. The loading screen is what is drawn while the
    /// reader is busy, and a batch is given out whole, so behind the world's models they
    /// would come when the screen is over. They are a few files, read once.
    #[cfg(not(target_arch = "wasm32"))]
    fn ask_reader(&mut self, files: &mut Vec<(String, Vec<u8>)>) {
        // What the look was over also says what to make of its files on the threads: the
        // road surfaces its roads show, baked with their wear, and the terrain layers'
        // images, when they may have changed (`gamecraft_render::makes_of`).
        let mut makes = Vec::new();
        let wants = self
            .host
            .wanted_assets_with(&mut |look| makes = gamecraft_render::makes_of(look));
        if wants.is_empty() {
            return;
        }
        let mut first = self.host.session().loading_images();
        if let Some((body, title)) = self.host.font_paths() {
            first.push(body);
            first.extend(title);
        }
        let (now, wants): (Vec<_>, Vec<_>) = wants
            .into_iter()
            .partition(|want| first.contains(&want.asset));
        files.extend(
            now.into_iter()
                .filter_map(gamecraft_automation::AssetWant::read),
        );
        // The graphs come as bytes the host holds: every model read from now on may name one.
        let new: Vec<(String, Vec<u8>)> = wants
            .iter()
            .filter_map(|want| match &want.source {
                gamecraft_automation::AssetSource::Bytes(bytes) => {
                    Some((want.path.clone(), bytes.clone()))
                }
                gamecraft_automation::AssetSource::File { .. } => None,
            })
            .collect();
        if !new.is_empty() {
            let mut graphs = self.graphs.as_ref().clone();
            graphs.extend(new);
            self.graphs = std::sync::Arc::new(graphs);
        }
        let host = &self.host;
        let jobs = crate::asset_reader::jobs_of(
            wants,
            &self.graphs,
            &self.decode_budget(),
            &makes,
            &self.shown_images(),
            &|path: &str| host.asset_wants(path),
        );
        // The surfaces and the layers first (the dearest steps of a loading screen), then the
        // images decals and sheets show, then the models'; the order asked within each.
        self.reader.ask_first(jobs, |job| job.priority());
    }

    /// The budget of all that waits decoded, made when a game opens and given to the view
    /// with the world (`gamecraft_render::WorldRenderer::set_decode_budget`), so the reader's
    /// threads and the renderer share one: what waits, wherever it waits, never passes it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn decode_budget(&self) -> gamecraft_render::SharedBudget {
        std::sync::Arc::clone(&self.decode_budget)
    }

    /// The image files a decal or a sheet shows, of the world shown: their files are decoded
    /// by themselves ahead; the files a road surface or a terrain layer is made of are not,
    /// unless one of these names them too (they are baked or read ahead as a whole, and a
    /// build would not decode them one by one). A road marking names no file (its kind does).
    #[cfg(not(target_arch = "wasm32"))]
    fn shown_images(&self) -> BTreeSet<String> {
        let mut shown = BTreeSet::new();
        let world = self.host.session().current_world();
        for entity in world.entities() {
            for component in &entity.components {
                match component {
                    gamecraft_world::Component::Decal(decal) => {
                        shown.insert(decal.image.clone());
                    }
                    gamecraft_world::Component::Sprite(sprite) => {
                        if let Some(sheet) = world.sheets.get(&sprite.sheet) {
                            shown.insert(sheet.image.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
        shown
    }

    /// Says which files the view uploaded already
    /// ([`gamecraft_render::WorldRenderer::uploaded_images`]): what was to be decoded
    /// ahead for one of them and is still deferred is dropped, since the frame decoded it
    /// on the spot and nothing would take the result.
    pub fn note_uploaded(&mut self, paths: BTreeSet<String>) {
        self.uploaded = paths;
        // Done when every file it needs is done, by its path or by its asset (a model's
        // side files are known to the view by the model's asset).
        #[cfg(not(target_arch = "wasm32"))]
        self.deferred.retain(|deferred| {
            !deferred.job.wants.iter().all(|want| {
                self.uploaded.contains(&want.path) || self.uploaded.contains(&want.asset)
            })
        });
    }

    /// Whether anything the threads could not make ahead for lack of room waits to be
    /// asked again ([`Game::note_uploaded`], [`Game::ask_deferred`]); never in the browser.
    pub fn has_deferred(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return !self.deferred.is_empty();
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// Asks the reader again for what had no room before, now that the frames took results:
    /// at most a batch of [`DEFERRED_BATCH`] a frame, so one frame does not ask for the rest
    /// of a large game at once. A job keeps the wants it already has (they say where its
    /// files lie, side files included; the host is not asked). A cost dearer than the whole
    /// budget is dropped, since it never has room. Whatever else is asked once room comes
    /// and then leaves this list for good: a model no entity shows any more is decoded once
    /// more than needed, and its result is let go of by the build that needed it not
    /// (`WorldRenderer` lets go of what no build took), so nothing stays here for good.
    #[cfg(not(target_arch = "wasm32"))]
    fn ask_deferred(&mut self) {
        let budget = self.decode_budget();
        let mut asked = Vec::new();
        let mut left = Vec::new();
        for deferred in std::mem::take(&mut self.deferred) {
            if deferred.cost > budget.max_bytes() {
                continue;
            }
            if asked.len() < DEFERRED_BATCH && budget.room_for(deferred.cost) {
                asked.push(deferred.job);
            } else {
                left.push(deferred);
            }
        }
        self.deferred = left;
        if asked.is_empty() {
            return;
        }
        self.reader.ask_ahead(asked, |job| job.priority());
    }

    /// Takes what the reader read: the files into `files`, the models read ahead aside for
    /// [`Game::take_models_ahead`].
    #[cfg(not(target_arch = "wasm32"))]
    fn keep_read(
        &mut self,
        read: Vec<crate::asset_reader::ReadAsset>,
        files: &mut Vec<(String, Vec<u8>)>,
    ) {
        for asset in read {
            files.extend(asset.files);
            self.models_ahead.extend(asset.model);
            self.variants_ahead.extend(asset.variants);
            self.decoded_ahead.extend(asset.decoded);
            #[cfg(not(target_arch = "wasm32"))]
            self.deferred.extend(asset.deferred);
        }
    }

    /// What the reader's threads decoded and baked ahead of the frames: images, road
    /// surfaces and terrain layers' images, with the files [`Game::poll_assets`] and
    /// [`Game::take_assets`] gave out so far: for the view, after them
    /// (`gamecraft_render::WorldRenderer::provide_decoded_ahead`). The build takes each by
    /// its content and makes what is not there itself. None in the browser.
    pub fn take_decoded_ahead(&mut self) -> gamecraft_render::DecodedAhead {
        std::mem::take(&mut self.decoded_ahead)
    }

    /// How many jobs asked only for what they decode ahead ([`crate::asset_reader::AssetReader::ask_ahead`])
    /// are still on their way: not counted by [`Game::assets_on_their_way`], since a
    /// loading screen does not wait for them. Never in the browser.
    pub fn ahead_on_their_way(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        return self.reader.ahead_on_their_way();
        #[cfg(target_arch = "wasm32")]
        0
    }

    /// The models the reader's threads read ahead of the frames, with the files that
    /// [`Game::poll_assets`] and [`Game::take_assets`] gave out so far: for the view, after
    /// their files (`gamecraft_render::WorldRenderer::provide_model_ahead`). None in the
    /// browser.
    pub fn take_models_ahead(&mut self) -> Vec<gamecraft_render::ModelAhead> {
        std::mem::take(&mut self.models_ahead)
    }

    /// The variants of the dressed characters' models the reader's threads read ahead of the
    /// frames ([`gamecraft_render::read_dressed_ahead`]), with the files
    /// [`Game::poll_assets`] and [`Game::take_assets`] gave out so far: for the view, after
    /// their files ([`gamecraft_render::WorldRenderer::provide_variants_ahead`]). None in
    /// the browser.
    pub fn take_variants_ahead(&mut self) -> Vec<gamecraft_render::VariantAhead> {
        #[cfg(not(target_arch = "wasm32"))]
        return std::mem::take(&mut self.variants_ahead);
        #[cfg(target_arch = "wasm32")]
        Vec::new()
    }

    /// How many live frames read a file of the project themselves ([`Game::poll_assets`]): a
    /// count of work, zero while the reader's threads do the reading (in the browser the
    /// files are fetched, never read by a frame).
    pub fn frames_that_read_files(&self) -> u64 {
        self.frames_reading
    }

    /// How many files the reader was asked for and the view has not been given yet: the
    /// models still on their way (in the browser: how many asks of a frame are).
    pub fn assets_on_their_way(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        return self.reader.outstanding();
        #[cfg(target_arch = "wasm32")]
        self.late.as_ref().map_or(0, |late| late.on_their_way())
    }

    /// The host the window drives: its session, its controls and its files.
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// The host, to run a command on.
    pub fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }

    /// The session (read only).
    pub fn session(&self) -> &Session {
        self.host.session()
    }

    /// The session, to run commands on.
    pub fn session_mut(&mut self) -> &mut Session {
        self.host.session_mut()
    }

    /// The window this game is shown in, whose latest frame `frame` gives for
    /// `view.screenshot` (`gamecraft_automation::Frame`); without one the command is refused.
    pub fn set_frame(&mut self, frame: Box<dyn gamecraft_automation::Frame>) {
        self.host.set_frame(frame);
    }

    /// The player: the character the camera follows, the first character in id order of the
    /// world shown or the one `--follow` named, as the last search found it
    /// (`refresh_player`); `None` when that entity is gone or is no longer a character, or the
    /// world has none. One lookup: it never walks the world.
    pub fn player(&self) -> Option<EntityId> {
        // A window that joined a server plays the character its seat was given.
        if let Some(own) = self.own {
            return Self::is_character(self.session().current_world(), own).then_some(own);
        }
        // A character the game master took over is driven as the window's own meanwhile.
        let id = self.gm_driven().or(self.player)?;
        Self::is_character(self.session().current_world(), id).then_some(id)
    }

    /// How many times the world shown was walked to find the player since the game started:
    /// at the start, and then only when an entity was added or removed, a command ran or the
    /// player stopped being a character. A frame costs no search.
    pub fn player_searches(&self) -> u64 {
        self.searches
    }

    /// Whether `world`'s entity `id` exists and has a character component.
    fn is_character(world: &World, id: EntityId) -> bool {
        world.entity(id).is_some_and(|e| e.character().is_some())
    }

    /// Searches the world shown for its first character in id order and remembers it, when
    /// something since the last search may have changed who that is: a command ran
    /// ([`Game::control`], a key), an entity was added or removed, or the one remembered is
    /// gone or no longer a character. Otherwise it keeps what it remembered, without looking
    /// at every entity.
    fn refresh_player(&mut self) {
        let settled = if self.player_stale {
            false
        } else {
            let world = self.host.session().current_world();
            (world.next_entity_id(), world.entity_count()) == self.player_stamp
                && self.player.is_none_or(|id| Self::is_character(world, id))
        };
        if !settled {
            self.seek_player();
        }
    }

    /// Searches the world shown for the character to follow ([`Follow`]) and remembers it.
    fn seek_player(&mut self) {
        let session = self.host.session();
        let world = session.current_world();
        // While playing, the simulation's bodies are exactly the characters, in id order, so
        // the first character is found without a walk of the world; a character named by
        // `--follow` is looked for in the world shown.
        self.player = match (&self.follow, session.live()) {
            (Follow::First, Some(sim)) => sim.bodies().map(|(id, _)| id).next(),
            _ => first_character(world, &self.follow),
        };
        self.player_stamp = (world.next_entity_id(), world.entity_count());
        self.player_stale = false;
        self.searches = self.searches.saturating_add(1);
    }

    /// The characters of the world shown, in id order: the simulation's bodies while playing
    /// (work in proportion to the characters); while stopped, the world is walked once per
    /// revision of the view and the list kept.
    fn character_ids(&mut self) -> Vec<EntityId> {
        let session = self.host.session();
        if let Some(sim) = session.live() {
            return sim.bodies().map(|(id, _)| id).collect();
        }
        let revision = session.view_revision();
        if self.stopped_characters.0 != Some(revision) {
            let ids = session
                .current_world()
                .entities()
                .filter(|e| e.character().is_some())
                .map(|e| e.id)
                .collect();
            self.stopped_characters = (Some(revision), ids);
        }
        self.stopped_characters.1.clone()
    }

    /// The camera that follows the player.
    pub fn view(&self) -> ViewMode {
        self.view
    }

    /// Whether the window uses the player's first-person rig.
    pub fn first_person_view(&self) -> bool {
        self.view() == ViewMode::FirstPerson && self.world_scene_camera().is_none()
    }

    fn world_scene_camera(&self) -> Option<&WorldCamera> {
        self.session()
            .current_world()
            .view
            .camera
            .as_ref()
            .filter(|camera| {
                matches!(
                    camera.mode,
                    CameraMode::Fixed | CameraMode::Follow | CameraMode::TopDown
                )
            })
    }

    /// How much of the look the camera in use takes (`docs/design/camera.md`, *Look*): the
    /// game master's free camera takes it all; else the block of the seat the player sits in,
    /// else the world's camera, each by its mode where it says nothing; a world without a
    /// camera block is the player's rig, which takes it all.
    fn camera_look(&self) -> CameraLook {
        if self.gm_camera().is_some() {
            return CameraLook::Free;
        }
        let session = self.session();
        let seat_block = session.live().and_then(|sim| {
            let seated = sim.seated(self.player()?)?;
            sim.seat_of(seated)?.1.camera.as_ref()
        });
        seat_block
            .or(session.current_world().view.camera.as_ref())
            .map_or(CameraLook::Free, WorldCamera::look)
    }

    /// Keeps the controls in step with the camera in use ([`Game::camera_look`]): called
    /// wherever the camera may have moved since the look was last read.
    fn sync_look(&mut self) {
        let look = self.camera_look();
        self.controls.set_look(look);
    }

    /// Whether the first person draws a crosshair: the rule of the world shown, read as it
    /// stands now (a `view.set` over a control line applies at once); not in the game master's
    /// camera, whose centre is no aim.
    pub fn crosshair(&self) -> bool {
        self.session().current_world().view.crosshair && self.gm_camera().is_none()
    }

    /// Whether the simulation is paused (P).
    /// Whether the start menu is open over a game that does not play yet: the simulation
    /// waits for Play, and neither Escape nor the keys of the other screens replace it
    /// (`game/menu.rs`).
    pub fn at_start_menu(&self) -> bool {
        self.showing_start()
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// A key of the default map went down or up; [`Game::input`] by the key's input.
    pub fn key(&mut self, key: Key, pressed: bool) -> Option<Action> {
        self.input(key.input(), pressed)
    }

    /// The events that come next happened at `seen`, counted from the last frame's start
    /// ([`Controls::happened`]): the window says it before it hands one over, so a tap, a
    /// hold and a double click are told apart by the events' own time and not by the frames
    /// between them.
    pub fn happened(&mut self, seen: Seen) {
        self.controls.happened(seen);
        self.gm_happened(seen);
    }

    /// A button went down or up: a key, a mouse button or a pad button, by the controls'
    /// input (`KeyR`, `MouseLeft`, `PadSouth`). What it does is the controls' map (the
    /// defaults, a pack's `controls.json`, the user's overrides). The window's actions act
    /// here (pause, restart, the view); `Some(Action::Release)` says the pointer is released.
    /// With the game master's camera up the mouse is the mode's (it selects and orders): the
    /// key that puts that camera up frees the pointer, and the window is told as by Esc.
    pub fn input(&mut self, input: Input, pressed: bool) -> Option<Action> {
        // A browser lets its audio sound from the user's first press on.
        self.audio.resume();
        if self.behind_the_screen() {
            return None;
        }
        let was_free = self.pointer_is_free();
        let was_over = self.screen_over();
        self.refresh_controls();
        // The key a rebind of the menu waits for is bound and read by nothing else.
        if self.menu_takes_key(input, pressed) {
            return Some(Action::Release);
        }
        // A text field of the menu that is focused takes the keys (the window's own actions
        // wait; Escape and Enter leave the field): the mouse stays the menu's.
        if self.menu_field_key(input, pressed) {
            return None;
        }
        // The keys of an open menu's tabs (2026-12-23), before what the game does with them.
        if self.menu_tab_key(input, pressed) {
            return None;
        }
        // The keys and the pad move over the open menu and press its rows (2026-12-22).
        if self.menu_nav_key(input, pressed) {
            return None;
        }
        self.controls.input(input, pressed);
        self.map_key(input, pressed);
        self.map_button(input, pressed);
        self.inventory_button(input, pressed);
        self.menu_button(input, pressed);
        if self.gm_camera().is_some() {
            // The game master's camera has the mouse: its right button orders and selects, and
            // a click of it must not leave the window's own character aiming once the camera
            // is gone.
            self.controls.unlatch("aim");
        }
        let release = self.acted();
        self.gm_input(input, pressed);
        if was_over || self.paused || self.screen_over() {
            self.controls.forget_shot();
        }
        (self.pointer_is_free() && !was_free)
            .then_some(Action::Release)
            .or(release)
    }

    /// Whether a screen over the game takes the clicks: a menu, the inventory, the map or the
    /// game master's camera.
    fn screen_over(&self) -> bool {
        self.menu_open() || self.inventory_open() || self.map_open() || self.gm_camera().is_some()
    }

    /// Whether `input` is held: the window said it went down and not yet up. What tells a
    /// modifier the platform announces ([`crate::keys::modifiers_changed`]) from one the
    /// controls already have.
    pub fn key_held(&self, input: Input) -> bool {
        self.controls.is_held(input)
    }

    /// One notch of the mouse wheel, up or down: a step of the walking pace by default; with
    /// Ctrl it adjusts the stance where something binds that; a pack or the user may bind
    /// either to something else. It changes the game master's camera speed, or the choice in
    /// its list, while the mode has the pointer; it scrolls the inventory screen's list under
    /// the pointer while that screen is open, and the open menu's bindings list and the
    /// columns of it that do not fit the window.
    pub fn wheel(&mut self, up: bool) -> Option<Action> {
        if self.behind_the_screen() {
            return None;
        }
        self.refresh_controls();
        if self.inventory_open() {
            // The pane's list under the pointer scrolls; the pace's axis does not step.
            self.inventory_wheel(up);
            return self.acted();
        }
        if self.menu_open() {
            self.menu_wheel(up);
            return self.acted();
        }
        if self.map_open() {
            // The sheet's zoom: the pace's axis does not step while the map is open.
            self.map_wheel(up);
            return self.acted();
        }
        self.controls.wheel(up);
        self.gm_wheel(up);
        self.acted()
    }

    /// Whether the map screen closed since this was last asked and is to give the pointer
    /// back to the window, which took it at the screen's opening
    /// ([`game::map::MapScreen`]'s `pointer_taken`): the window captures the pointer again,
    /// unless another screen holds it ([`Game::pointer_is_free`]). Read once: a screen that
    /// is open meanwhile keeps it, as any screen does.
    pub fn take_pointer_back(&mut self) -> bool {
        std::mem::take(&mut self.map_pointer_back)
    }

    /// Does what the window actions that fired ask of the game itself; whether one of them
    /// releases the pointer. The actions of a mode that is on (the game master's) are the
    /// mode's. While a text field of the menu, the game master's search or a marker's text is
    /// typed into, the keys are theirs: the window's own actions wait, except the one that
    /// releases the pointer (Esc), which ends the typing too.
    fn acted(&mut self) -> Option<Action> {
        let typing = self.menu_typing() || self.gm_typing() || self.map_typing();
        let mut release = false;
        for action in self.controls.take_actions() {
            if typing && action != Action::Release {
                continue;
            }
            release |= action == Action::Release;
            self.act(Some(action));
        }
        self.gm_fired();
        release.then_some(Action::Release)
    }

    /// Gives the controls the host's map when it moved (`input.bind` over a control line): a
    /// key held stays held and nothing fires.
    fn refresh_controls(&mut self) {
        if self.controls.revision() != self.host.controls().revision() {
            let map = Arc::new(self.host.controls().clone());
            self.controls.set_map(map);
        }
    }

    /// Keeps the user's own overrides when they changed: natively in the config folder, in
    /// the browser in the page's local storage. What cannot be kept is told once.
    fn keep_controls(&mut self) {
        let revision = self.host.controls().revision();
        if revision == self.controls_saved || !self.keeps_controls {
            return;
        }
        self.controls_saved = revision;
        #[cfg(not(target_arch = "wasm32"))]
        match self.host.save_user_controls() {
            Ok(_) => {}
            Err(e) => self.error(format!(
                "the controls are changed for this session only: {e}"
            )),
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(e) =
            crate::web::local_storage_set(crate::web::CONTROLS_KEY, &self.host.user_controls_text())
        {
            self.error(e);
        }
    }

    /// Natively, the user's own overrides of the controls from their file in the config
    /// folder (`docs/design/controls.md`): the window calls it once at its start. A file that
    /// cannot be used is told once, and the defaults stand for it. In the browser the page
    /// hands them over itself ([`Game::read_user_controls`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_user_controls(&mut self) {
        if let Some(warning) = self.host.load_user_controls() {
            self.told.push(format!("GameCraft: {warning}"));
        }
        self.controls_saved = self.host.controls().revision();
        self.refresh_controls();
    }

    /// Natively, the player's settings from their file in the config folder
    /// (`docs/design/locale.md`): the window calls it once at its start, with the system's
    /// language. A file that cannot be used is told once, and the defaults stand for it. In
    /// the browser the page hands them over itself ([`Game::read_user_settings`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_user_settings(&mut self) {
        if let Some(warning) = self.host.load_user_settings() {
            self.told.push(format!("GameCraft: {warning}"));
        }
        let system = gamecraft_project::locale::system_language(&|name| {
            std::env::var(name).ok().filter(|v| !v.is_empty())
        });
        self.host
            .session_mut()
            .set_system_language(system.as_deref());
        self.settings_saved = self.host.session().settings().clone();
    }

    /// The player's settings the page kept (its local storage), as the text of the settings
    /// file; a text that cannot be used is told, and the defaults stand for it.
    pub fn read_user_settings(&mut self, text: Option<String>) {
        if let Some(text) = text
            && let Some(warning) = self.host.take_settings_text(&text, "the page kept")
        {
            self.told.push(format!("GameCraft: {warning}"));
        }
        self.settings_saved = self.host.session().settings().clone();
    }

    /// What the page (or a host) read of the system's language: the browser's own, as
    /// `navigator.language` gives it. The language is used when the player chose none.
    pub fn read_system_language(&mut self, tag: Option<String>) {
        self.host.session_mut().set_system_language(tag.as_deref());
    }

    /// The settings the command line (`--lang`, `--ui-scale`, `--palette`, `--reduce-motion`)
    /// or the page's address (`?lang=`...) asks for, over the player's file. What is not
    /// given stays as it was. The error names the setting.
    pub fn apply_settings_overrides(
        &mut self,
        lang: Option<Option<&str>>,
        ui_scale: Option<f64>,
        palette: Option<&str>,
        reduce_motion: Option<bool>,
    ) -> Result<(), String> {
        let settings = &mut self.host.session_mut().locale_settings_mut();
        if let Some(lang) = lang {
            settings.set_lang(lang)?;
        }
        if let Some(scale) = ui_scale {
            settings.set_ui_scale(scale)?;
        }
        if let Some(palette) = palette {
            settings.set_palette(palette)?;
        }
        if let Some(on) = reduce_motion {
            settings.reduce_motion = on;
        }
        self.settings_saved = self.host.session().settings().clone();
        Ok(())
    }

    /// From now on the window keeps the player's settings whenever they change
    /// ([`Game::keep_settings`]): natively in the config folder, in the browser in the page's
    /// local storage. A game that is not a window (a test, a tool) keeps nothing.
    pub fn persist_settings(&mut self, on: bool) {
        self.keeps_settings = on;
    }

    /// Keeps the player's settings when they changed: natively in the config folder, in the
    /// browser in the page's local storage. What cannot be kept is told once.
    fn keep_settings(&mut self) {
        let settings = self.host.session().settings().clone();
        if settings == self.settings_saved || !self.keeps_settings {
            return;
        }
        self.settings_saved = settings;
        #[cfg(not(target_arch = "wasm32"))]
        match self.host.save_user_settings() {
            Ok(_) => {}
            Err(e) => self.error(format!(
                "the settings are changed for this session only: {e}"
            )),
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(e) =
            crate::web::local_storage_set(crate::web::SETTINGS_KEY, &self.host.settings_text())
        {
            self.error(e);
        }
    }

    /// What identifies the open world for its records: natively the host's save key (the
    /// project and its world, the file's path, else the document's name and seed); in the
    /// page, which has one world, the page's one key.
    fn records_key(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.host.save_key()
        }
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::RECORDS_KEY.to_string()
        }
    }

    /// Keeps the records of the player's runs beside the world (`docs/design/records.md`):
    /// natively in a `records.json` beside the saves of the open world, in the browser in the
    /// page's local storage. What changed is written in the frame it changed; when another
    /// world is opened, its records are read in place of the last world's. What cannot be
    /// kept or read is told once.
    fn keep_records(&mut self) {
        if !self.keeps_settings {
            return;
        }
        let key = self.records_key();
        if self.records_of.as_deref() != Some(key.as_str()) {
            self.records_of = Some(key);
            self.records_told = false;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(warning) = self.host.load_records() {
                self.told.push(format!("GameCraft: {warning}"));
            }
            #[cfg(target_arch = "wasm32")]
            if let Some(text) = crate::web::local_storage_get(crate::web::RECORDS_KEY)
                && let Some(warning) = self.host.take_records_text(&text, "the page kept")
            {
                self.told.push(format!("GameCraft: {warning}"));
            }
            self.records_saved = self.host.session().records_revision();
            return;
        }
        if self.host.session().records_revision() != self.records_saved {
            self.write_records();
        }
    }

    /// Writes the records the session holds now for the world they belong to; what cannot be
    /// kept is told once per world.
    fn write_records(&mut self) {
        self.records_saved = self.host.session().records_revision();
        if self.records_told {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        match self.host.save_records() {
            Ok(_) => {}
            Err(e) => {
                self.records_told = true;
                self.error(format!(
                    "the records are changed for this session only: {e}"
                ));
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(e) =
            crate::web::local_storage_set(crate::web::RECORDS_KEY, &self.host.records_text())
        {
            self.records_told = true;
            self.error(e);
        }
    }

    /// The interface's palette and text size, as the player's settings give them: what the
    /// renderer and the window's own hit-testing lay the screens out with.
    pub fn theme(&self) -> gamecraft_render::Theme {
        let settings = self.session().settings();
        gamecraft_render::Theme::new(settings.palette, settings.ui_scale)
    }

    /// Gives the renderer the interface's look and language when the settings or the language
    /// changed since the last call: the palette and the text size ([`gamecraft_render::Theme`])
    /// and the translator the screens' words are read with.
    pub fn apply_ui(&mut self, renderer: &mut gamecraft_render::WorldRenderer) {
        let settings = self.host.session().settings().clone();
        let lang = self.host.session().language();
        if let Some((given, given_lang, _)) = &self.ui_given
            && *given == settings
            && *given_lang == lang
        {
            return;
        }
        let texts = Arc::new(self.host.session().catalog_texts());
        let theme = gamecraft_render::Theme::new(settings.palette, settings.ui_scale);
        renderer.set_ui(theme, texts.clone());
        self.ui_given = Some((settings, lang, texts));
    }

    /// Gives the renderer the interface's fonts when they changed since the last call
    /// ([`Game::font_paths`]), and the menu's hit test the renderer's context, with the fonts
    /// the picture lays the rows out with.
    pub fn apply_fonts(&mut self, renderer: &mut gamecraft_render::WorldRenderer) {
        let fonts = self.font_paths();
        if fonts != self.fonts_given {
            self.fonts_given = fonts.clone();
            renderer.set_fonts(
                fonts.as_ref().map(|(body, _)| body.as_str()),
                fonts.as_ref().and_then(|(_, title)| title.as_deref()),
            );
        }
        let context = renderer.ui_context();
        if self.menu_measure().0 != context.clone() {
            self.set_menu_measure(EguiMeasure(context.clone()));
        }
        // The game master's screen measures its words with the same fonts.
        self.set_gm_measure(EguiMeasure(context));
    }

    /// From now on the window keeps the user's own settings whenever they change
    /// ([`Game::keep_controls`], [`Game::keep_player_mix`]): natively in the config folder,
    /// in the browser in the page's local storage. A game that is not a window (a test, a
    /// tool) keeps nothing.
    pub fn persist_controls(&mut self, on: bool) {
        self.keeps_controls = on;
    }

    /// The session's mixer to the window's sound, every frame: the buses as they sound now
    /// (the world's chains, the fades), the player's own volumes, and what music plays
    /// (`music.state`), which the window follows with its voices
    /// (`design/sound.md`, *Music and the mixer*). Nothing of it is in any state hash.
    pub fn mix_from_session(&mut self) {
        // Where the listener is, and in what environment (the window's zones, on their grid:
        // a frame never walks the world's entities), come first: they ask the session, which
        // is borrowed after.
        let at = self.listener().map(|l| l.position);
        let environment = at.map(|p| self.zones().environment_at(p).to_owned());
        let (buses, music, player): (Value, Value, Vec<(String, f32)>) = {
            let session = self.host.session();
            let player = session
                .buses()
                .get("buses")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|bus| {
                            let name = bus.get("name")?.as_str()?;
                            Some((name.to_owned(), session.player_volume(name) as f32))
                        })
                        .collect()
                })
                .unwrap_or_default();
            (session.buses(), session.music(), player)
        };
        let ambience = self.host.session_mut().ambience(at, environment.as_deref());
        // The vehicles' engines and tyres, and the tools and the actuators of machines, for
        // the listener: where it is, where it looks, and the vehicle it sits in
        // (`audio.vehicle.state`, `audio.tool.state`, `audio.actuator.state`).
        let [vehicles, tools, actuators] = {
            let session = self.host.session();
            let seated_in = self
                .player()
                .and_then(|id| session.live().and_then(|sim| sim.seated(id)))
                .map(|seated| seated.vehicle);
            let listener = self.listener();
            let listener = gamecraft_engine::VehicleListener {
                at: listener.map(|l| l.position),
                facing_deg: listener.map_or(0.0, |l| l.yaw_deg),
                seated_in,
            };
            session.sounds_to_mix(listener)
        };
        self.audio.set_buses(&buses);
        self.audio
            .music_follow(&music, self.host.session().current_world());
        self.audio.ambience_follow(&ambience);
        self.audio.engines_follow(&[
            ("vehicles", &vehicles),
            ("tools", &tools),
            ("actuators", &actuators),
        ]);
        for (bus, volume) in player {
            self.audio.set_player_volume(&bus, volume);
        }
        self.audio.poll();
    }

    /// The player's own volumes of the mixer, the pause menu's sliders: natively from their
    /// file in the config folder, in the browser from the page's local storage. The master
    /// follows `volume` when the flag gave one, else the saved one, else 1. A file that cannot
    /// be used is told once, and the defaults stand for it.
    pub fn load_player_mix(&mut self, volume: Option<f32>) {
        let text = self.read_player_mix();
        self.load_player_mix_from(text.as_deref(), volume);
    }

    /// [`Game::load_player_mix`] over a saved text (the volumes of the four buses as a JSON
    /// object), `None` for none saved.
    pub fn load_player_mix_from(&mut self, text: Option<&str>, volume: Option<f32>) {
        let saved = text.and_then(|text| match serde_json::from_str::<Value>(text) {
            Ok(value) => Some(value),
            Err(e) => {
                self.told
                    .push(format!("GameCraft: the saved volumes are not used: {e}"));
                None
            }
        });
        for (bus, _) in gamecraft_project::menu::MIXER {
            let volume = saved
                .as_ref()
                .and_then(|v| v.get(bus))
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                .map_or(1.0, |v| v as f32);
            let _ = self
                .host
                .execute("audio.player.set", &json!({"bus": bus, "volume": volume}));
        }
        if let Some(volume) = volume {
            let _ = self.host.execute(
                "audio.player.set",
                &json!({"bus": "master", "volume": volume}),
            );
        }
        self.mix_saved = self.host.session().player_volume_revision();
    }

    /// The saved volumes as text, natively from the config folder and in the browser from the
    /// page's local storage; `None` when there are none.
    #[cfg(not(target_arch = "wasm32"))]
    fn read_player_mix(&mut self) -> Option<String> {
        let path = gamecraft_automation::controls::config_dir()?
            .join("gamecraft")
            .join(MIXER_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                self.told.push(format!(
                    "GameCraft: the saved volumes in {} are not used: {e}",
                    path.display()
                ));
                None
            }
        }
    }

    /// The saved volumes as text from the page's local storage; `None` when there are none.
    #[cfg(target_arch = "wasm32")]
    fn read_player_mix(&mut self) -> Option<String> {
        crate::web::local_storage_get(MIXER_KEY)
    }

    /// The player's volumes as the settings keep them.
    pub fn player_mix_text(&self) -> String {
        let session = self.host.session();
        let volumes: serde_json::Map<String, Value> = gamecraft_project::menu::MIXER
            .iter()
            .map(|(bus, _)| ((*bus).to_owned(), json!(session.player_volume(bus))))
            .collect();
        Value::Object(volumes).to_string()
    }

    /// Keeps the player's own volumes when they changed ([`Game::mix_from_session`] follows
    /// the session's): natively in the config folder, in the browser in the page's local
    /// storage. What cannot be kept is told once.
    fn keep_player_mix(&mut self) {
        let revision = self.host.session().player_volume_revision();
        if revision == self.mix_saved || !self.keeps_controls {
            return;
        }
        self.mix_saved = revision;
        let text = self.player_mix_text();
        #[cfg(not(target_arch = "wasm32"))]
        match gamecraft_automation::controls::config_dir() {
            Some(dir) => {
                let path = dir.join("gamecraft").join(MIXER_FILE);
                if let Err(e) = std::fs::create_dir_all(dir.join("gamecraft"))
                    .and_then(|_| std::fs::write(&path, &text))
                {
                    self.error(format!(
                        "the volumes are changed for this session only: {e}"
                    ));
                }
            }
            None => self.error(
                "the volumes are changed for this session only: no config folder".to_owned(),
            ),
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(e) = crate::web::local_storage_set(MIXER_KEY, &text) {
            self.error(e);
        }
    }

    /// Keeps the notes drawn on the map screens in `dir` (a file per project and sheet)
    /// instead of the config folder: for a test or a tool.
    pub fn set_map_notes_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.map_notes_dir = dir;
    }

    /// The user's own overrides as the text of a controls file: what the page's local storage
    /// kept. A file that cannot be used is told, and the defaults stand.
    pub fn read_user_controls(&mut self, text: Option<String>) {
        let Some(text) = text else {
            return;
        };
        // The page's file may rebind an action a pack declares: the pack layer says of a
        // name what it is.
        let declared = |name: &str| self.host.controls().pack().declared(name).map(|d| d.kind);
        match Layer::parse_knowing(&text, &declared) {
            Ok(layer) => self.host.controls_mut().set_user(layer),
            Err(why) => self.told.push(format!(
                "GameCraft: the controls kept by this page are not used, and the defaults \
                 are: {why}"
            )),
        }
        self.controls_saved = self.host.controls().revision();
        self.refresh_controls();
    }

    /// A gamepad snapshot for a frame of `dt_s` seconds: every stick and button goes into the
    /// same controls as the keys, and the map says what each does (by default start pauses
    /// and select switches the view). Behind a screen that hides a world the player has not
    /// seen yet the pad is nobody's ([`Game::behind_the_screen`]) but for its Back button,
    /// which leaves a join's screen as Escape does ([`Game::pad_back`]).
    pub fn pad(&mut self, state: &PadState, dt_s: f64) {
        if self.behind_the_screen() {
            // The pad's Back button is the screen's, as Escape is: told once a frame, read
            // by the window.
            self.pad_back_pressed |= self.pad.behind_screen(state);
            return;
        }
        self.sync_look();
        // A button that goes down under a menu, the map or the inventory is that layer's:
        // once the screen is gone it is owed its release to the game (`PadMapper::layer`).
        let over = self.screen_over();
        self.pad.layer(state, over);
        for action in self.pad.update(state, dt_s, &mut self.controls) {
            self.act(Some(action));
        }
    }

    /// Whether the pad's Back button was pressed anew since the last call while the input was
    /// nobody's behind a screen ([`Game::pad`]): the window leaves a join's screen with it
    /// as with Escape (`GameView::loading_has_back`, `loading_back`). Read once a frame.
    pub fn pad_back(&mut self) -> bool {
        std::mem::take(&mut self.pad_back_pressed)
    }

    /// Whether a pad is in use: the platform dated an event of one since the game began
    /// ([`Game::pad_steps`]). A screen that says how to leave it names the pad's button
    /// only then.
    pub fn pad_in_use(&self) -> bool {
        self.pad_seen
    }

    /// What a pad did since the last frame, `dt_s` seconds ago: a snapshot for each button
    /// that went down or up, in order and at its own time, and the pad as it is now last
    /// ([`Game::pad`]).
    pub fn pad_steps(&mut self, steps: &[PadStep], dt_s: f64) {
        let Some((last, before)) = steps.split_last() else {
            return;
        };
        // A snapshot the platform dated is an event of a pad that is there; the one a frame
        // ends with is the pad as it is now, dated by nobody.
        self.pad_seen |= steps.iter().any(|step| step.age_ms.is_some());
        let elapsed_ms = frame_s_to_ms(dt_s);
        for step in before {
            self.happened(Seen::handed_over(elapsed_ms, step.age_ms));
            // The sticks turn the view once, by the pad as it is now.
            self.pad(&step.state, 0.0);
        }
        self.happened(Seen::handed_over(elapsed_ms, last.age_ms));
        self.pad(&last.state, dt_s);
        if self.paused || self.screen_over() {
            self.controls.forget_shot();
        }
    }

    /// How gamepads are read (dead zone, look speed, inverted look).
    pub fn set_pad_config(&mut self, config: PadConfig) {
        self.pad.config = PadConfig {
            invert_look: config.invert_look || self.inverts_look(),
            ..config
        };
    }

    /// Does what a window action asks of the game itself.
    fn act(&mut self, action: Option<Action>) {
        // The simulation of a window in a network session is not its own to start, stop,
        // save or load: the server's is the one every seat shares, and a client shows the
        // server's. `net.leave` gives the window its own again.
        if self.net.busy()
            && matches!(
                action,
                Some(Action::Restart | Action::QuickSave | Action::QuickLoad | Action::Pause)
            )
        {
            self.told.push(
                "The simulation is the network session's while the window hosts or joined                  one: it neither restarts, pauses, saves nor loads here (net.leave first)"
                    .to_string(),
            );
            return;
        }
        match action {
            Some(Action::ToggleView) => self.toggle_view(),
            Some(Action::Restart) => self.restart(),
            Some(Action::QuickSave) => self.quick_save(),
            Some(Action::QuickLoad) => self.quick_load(),
            Some(Action::Pause) => {
                self.paused = !self.paused;
                self.step.reset();
                self.told
                    .push(if self.paused { "Paused" } else { "Resumed" }.to_string());
            }
            Some(Action::RaiseHeld) => self.raise_held_pressed(),
            Some(Action::Map) => self.map_pressed(),
            Some(Action::MapTool) => self.map_tool_pressed(),
            Some(Action::MapErase) => self.map_erase_pressed(),
            // The magazine felt: the HUD remembers it (a world that is not played has no magazine
            // to feel, and says nothing).
            Some(Action::CheckMagazine) => {
                let _ = self.session_mut().run("hud.check", &json!({}));
            }
            Some(Action::Inventory) => self.inventory_pressed(),
            Some(Action::InventoryTake) => self.inventory_key(inventory::InventoryKey::Take),
            Some(Action::InventoryTakeAll) => {
                self.inventory_key(inventory::InventoryKey::TakeAll);
            }
            Some(Action::InventoryDrop) => self.inventory_key(inventory::InventoryKey::Drop),
            Some(Action::InventoryFold) => self.inventory_key(inventory::InventoryKey::Fold),
            Some(Action::InventorySplit) => self.inventory_key(inventory::InventoryKey::Split),
            // Esc also calls off what the game master was placing, and closes the map and the
            // inventory screen.
            Some(Action::Release) => {
                // Esc closes what is open, one thing at a time: the game master's camera or
                // placing, the map, the inventory screen (its count entry of a split first), a
                // menu. With none of them open it opens the pause menu (`game/menu.rs`).
                let other = self.gm_camera().is_some() || self.map_open() || self.inventory_open();
                self.gm_cancel();
                self.map_cancel();
                self.inventory_escape();
                if self.menu_open() || !other {
                    self.menu_pressed();
                }
            }
            Some(Action::Mute) => {
                self.toggle_mute();
            }
            None => {}
        }
    }

    /// F1, or the pad's select: the other view, where the world allows it. A world that
    /// forbids the third person stays in the first, and says why.
    fn toggle_view(&mut self) {
        self.honour_the_view_rule();
        if self.world_scene_camera().is_some() {
            return;
        }
        let other = self.view.toggled();
        if other == ViewMode::ThirdPerson && !self.third_person_allowed() {
            self.told.push(
                "The view stays in the first person: this world does not allow the third (its \
                 `view` setting has `third_person: false`)."
                    .to_string(),
            );
            return;
        }
        self.view = other;
    }

    /// Whether the world shown allows the third person, as its rule stands now.
    fn third_person_allowed(&self) -> bool {
        self.session().current_world().view.third_person
    }

    /// A world that stops allowing the third person while it is shown in it (a `view.set` over
    /// a control line) is honoured before a frame is drawn: the view is the first person from
    /// then on, and it is said.
    fn honour_the_view_rule(&mut self) {
        let mode = self
            .session()
            .current_world()
            .view
            .camera
            .as_ref()
            .map(|camera| camera.mode);
        if self.camera_mode != mode {
            self.camera_mode = mode;
            self.view = match mode {
                Some(CameraMode::FirstPerson) => ViewMode::FirstPerson,
                Some(CameraMode::ThirdPerson) => ViewMode::ThirdPerson,
                _ => self
                    .asked_view()
                    .unwrap_or(self.session().current_world().view.start),
            };
        }
        if self.view == ViewMode::ThirdPerson && !self.third_person_allowed() {
            self.view = ViewMode::FirstPerson;
            self.told.push(
                "The view is the first person now: this world no longer allows the third (its \
                 `view` setting has `third_person: false`)."
                    .to_string(),
            );
        }
    }

    /// The mouse moved by `dx`, `dy` pixels while the pointer is locked: right turns right,
    /// up looks up. With the game master's camera looking (its right button held) the camera
    /// turns rather than the player's view.
    pub fn look(&mut self, dx: f64, dy: f64) {
        if self.behind_the_screen() {
            return;
        }
        self.sync_look();
        let (dx, dy) = self.mouse_way(dx, dy);
        if !self.gm_look(dx, dy) {
            self.controls.look(dx, dy);
        }
    }

    /// The left mouse button went down or up (fire, unless the map says otherwise).
    pub fn fire(&mut self, held: bool) {
        self.controls.set_fire(held);
    }

    /// The aim button (right mouse, the pad's left trigger) went down or up. A click of the
    /// right mouse button toggles the aim: the character aims down the sights from the click's
    /// release (`aiming`, an input the simulation hears) until a second click, and in the first
    /// person its weapon moves to the eye over a quarter of a second. Holding the button past
    /// the click's time focuses instead ([`Game::focusing`]): the aim is not toggled, the view
    /// narrows and the weapon steadies while it is held. The pad's trigger aims while it is
    /// held, as ever.
    pub fn aim(&mut self, held: bool) {
        self.controls.set_aim(held);
    }

    /// Whether the aim button is held past a click: the view focuses while so
    /// (`docs/design/held-weapon.md`, *Focus*), from the hold's time until the button is let
    /// go. Nothing of it reaches the simulation.
    pub fn focusing(&self) -> bool {
        self.controls.focusing()
    }

    /// How far the view has focused, 0 to 1: eased over its stated time from the moment the
    /// button was held past a click, and back from its release.
    pub fn focus(&self) -> f64 {
        self.focus.amount()
    }

    /// How the first-person view holds the player's weapon this frame ([`Held`]): `None` in
    /// the third person and without a player, so nothing is held. A body that lies rests its
    /// weapon at the height of its sight; on a vault it is lowered. Nothing is kept out of the
    /// weapon's way here: that needs the eye ([`Game::held_from`]). Not in the game master's
    /// camera, whose eye is nobody's.
    pub fn held(&self) -> Option<Held> {
        if !self.first_person_view() || self.player().is_none() || self.gm_camera().is_some() {
            return None;
        }
        let lying = self
            .player()
            .and_then(|id| self.poses.at(id, self.step.alpha()))
            .map_or(0.0, |pose| rig::lying(&pose.posture));
        let lowered = self.lower.amount();
        let down = self
            .player()
            .and_then(|id| self.weapon_down().remove(&id))
            .unwrap_or(gamecraft_render::hold::Down::UP);
        // Lowered, on a vault or on a toggle, or in the run's pose, the weapon is off the
        // sights too, wherever the aim button is.
        let down_by = lowered
            .max(f64::from(down.lowered))
            .max(f64::from(down.run));
        let aim = self.aim.amount() * (1.0 - down_by);
        Some(
            Held {
                lower: lowered,
                ..Held::at(
                    aim,
                    self.eye_split().1,
                    self.player_speed_mps(),
                    self.time_s(),
                )
            }
            .lying(lying)
            // While the weapon reloads it tilts, as the simulation says the reload is far.
            .reloading(self.player_reload())
            // Lowered on a toggle, or in the run's pose, as the simulation says.
            .down(down),
        )
    }

    /// The weapon's sway as the eye and the weapon share it while aimed
    /// ([`gamecraft_render::held::eye_follow`]): how far the camera turns with it, and how far
    /// the weapon is turned off the camera (`[pitch, yaw]` degrees). The sight's axis is off the
    /// view's middle by the second, which is where a collimated dot is seen.
    fn eye_split(&self) -> ([f64; 2], [f64; 2]) {
        eye_follow(self.lag_deg, self.aim.amount(), AIM_EYE_FOLLOW)
    }

    /// Whether the player's body is on a vault ([`gamecraft_sim::Sim::vault`]): the window
    /// lowers what it holds until it lands.
    fn player_vaulting(&self) -> bool {
        self.player()
            .and_then(|id| self.session().live().and_then(|sim| sim.vault(id)))
            .is_some()
    }

    /// [`Game::held`] as the view through `camera` holds it: kept out of what is in front of
    /// the eye ([`gamecraft_render::obstruct`]). A ray goes from the eye along the weapon's
    /// axis against the solids the simulation knows (its shape index, read here and never
    /// written: nothing of this is in a state hash; without a running simulation nothing is
    /// cast), and where the muzzle would go into one the weapon is drawn back and turned up;
    /// where it would go under the ground, it is lifted. Smoothly, on the window's clock.
    /// While a solid is there (and until it has receded a little) the weapon counts as
    /// obstructed from the frame after ([`Game::obstructed`]): the aim is let go then. `None`
    /// as [`Game::held`].
    pub fn held_from(&mut self, camera: &Camera) -> Option<Held> {
        let Some(base) = self.held() else {
            self.obstruction.reset();
            self.obstructed = false;
            return None;
        };
        let eye = DVec3::from_array(camera.position);
        let forward = DVec3::from_array(camera.target) - eye;
        let (carried, ahead) = self.ahead(&base, eye, forward);
        let clear = self.obstruction.follow(ahead.target, self.clock_s);
        // A solid met is still met until it has receded a little beyond the muzzle's
        // clearance: the aim is not taken and given back at an edge.
        let hysteresis_m = if self.obstructed {
            obstruct::HYSTERESIS_M
        } else {
            0.0
        };
        self.obstructed = ahead.is_met(hysteresis_m);
        Some(match &carried {
            Some(carried) => {
                obstruct::kept_clear(eye, forward, base, carried, clear, &self.ground())
            }
            None => base.clear_of(clear),
        })
    }

    /// Whether a solid is in front of the player's eye where its weapon would go (and until
    /// it has receded a little, [`gamecraft_render::obstruct::HYSTERESIS_M`]): the weapon is
    /// then drawn back and raised, the aim is let go, and the simulation does not hear
    /// `aiming`.
    pub fn obstructed(&self) -> bool {
        self.obstructed
    }

    /// What the player carries, and what lies ahead of it in front of `eye` looking along
    /// `forward`: the weapon held as `base`, a cast against the running world's solids
    /// ([`Game::solid_cast`]). Nothing carried, nothing is kept out of the way; nothing
    /// playing, the cast is `None`'s and nothing lies ahead.
    fn ahead(&self, base: &Held, eye: DVec3, forward: DVec3) -> (Option<Carried>, Ahead) {
        let Some(carried) = self.carried() else {
            return (None, Ahead::OPEN);
        };
        let Some(cast) = self.solid_cast() else {
            return (Some(carried), Ahead::OPEN);
        };
        let ahead = obstruct::ahead_of(eye, forward, base, &carried, &cast);
        (Some(carried), ahead)
    }

    /// What the entity `id` fires, read from the running world: its launcher and its weapon's
    /// model ([`Shooter::of`]), and for a character that carries `weapons` the slot in its
    /// hands (the simulation's word while it plays).
    fn shooter(&self, id: EntityId, round: Option<&str>) -> Option<Shooter> {
        let entity = self.session().current_world().entity(id)?;
        let slot = self
            .session()
            .live()
            .and_then(|sim| sim.weapon_in_hands(id));
        let launcher = slot
            .map(|slot| &slot.launcher)
            .or_else(|| entity.launcher());
        Some(Shooter::of(
            entity,
            launcher,
            crate::audio::bank::weapon_model_in(entity, slot),
            round.and_then(|id| self.session().current_world().ammo(id)),
        ))
    }

    /// What the player carries, as the host measured it ([`gamecraft_render::held::carried`])
    /// in the world shown.
    fn carried(&self) -> Option<Carried> {
        let world = self.session().current_world();
        let entity = world.entity(self.player()?)?;
        let live = self.session().live();
        if live.is_some_and(|sim| gamecraft_automation::empty_handed(sim, entity.id)) {
            return None;
        }
        let slot = live.and_then(|sim| sim.carried(entity.id)).map(|carried| {
            carried.switching.map_or(carried.active, |s| {
                if s.progress() < 0.5 { s.from } else { s.to }
            })
        });
        gamecraft_render::held::carried_in(world, entity, slot)
    }

    /// The ray that finds what is solid in front of the player in the running world
    /// ([`obstruct::solid_cast`], through the simulation's index). `None` while nothing plays:
    /// the index is the simulation's.
    fn solid_cast(&self) -> Option<impl Fn(DVec3, DVec3, f64) -> Option<f64> + '_> {
        let sim = self.session().live()?;
        Some(obstruct::solid_cast(
            sim.world(),
            sim.heights(),
            Some(sim.index()),
            sim.layers(),
            self.player()?,
        ))
    }

    /// The height of the ground under (x, z) in the world shown, where there is any.
    fn ground(&self) -> impl Fn(f64, f64) -> Option<f64> + '_ {
        let heights = self.session().current_heights();
        move |x, z| heights.and_then(|h| h.height_at(x, z))
    }

    /// How fast the player walks, metres a second over the ground (0 while it stands, and
    /// when nothing plays).
    fn player_speed_mps(&self) -> f64 {
        self.player()
            .and_then(|id| self.session().live().and_then(|sim| sim.body(id)))
            .map_or(0.0, |body| {
                let [vx, _, vz] = body.velocity;
                (vx * vx + vz * vz).sqrt()
            })
    }

    /// The window's controls, for a test to read the record it would send.
    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    /// What the simulation has of each character's body for the picture, by entity
    /// ([`BodyMotion`], for the renderer to pose a skinned model): the posture as the display
    /// interpolates it, the body's velocity, whether it is on the ground, whether its input
    /// asks to run, how far the simulation puts a lying body's head end ahead of its feet, and
    /// how fast its facing turned over the last ticks. A character of the display poses that
    /// the simulation no longer has (nothing plays) stands tall and still.
    pub fn bodies(&self) -> BTreeMap<EntityId, BodyMotion> {
        let alpha = self.step.alpha();
        let live = self.host.session().live();
        let world = self.host.session().current_world();
        self.poses
            .ids()
            .filter_map(|id| {
                let posture = self.poses.posture_at(id, alpha)?;
                let e = world.entity(id)?;
                let character = e.character()?;
                // Down and alive, dead, or up again from lying: what the picture shows of it
                // (`gamecraft_render::downpose`), from what the simulation says under the
                // world's word.
                let life = live.map_or(gamecraft_render::downpose::Life::Up, |sim| {
                    gamecraft_render::downpose::Life::of(
                        sim.downed(id).is_some_and(|downed| !downed.is_dead()),
                        e.is_down(),
                        sim.up_since_tick(id),
                    )
                });
                // Where it sits: a seated body is posed sitting
                // (`gamecraft_render::seated`).
                let seat = gamecraft_render::seated::Seat::leaning(
                    live.and_then(|sim| sim.seat_pose(id))
                        .map(|pose| (pose.driver, pose.stands, pose.fit, pose.lean as f32)),
                );
                let still = ([0.0; 3], true, false, false);
                let (velocity, grounded, run, aiming) = live
                    .and_then(|sim| {
                        let body = sim.body(id)?;
                        let input = sim.input(id);
                        Some((
                            body.velocity,
                            body.grounded,
                            input.is_some_and(|i| i.run),
                            input.is_some_and(|i| i.aiming),
                        ))
                    })
                    .unwrap_or(still);
                // In the water ([`gamecraft_render::swim`]): afloat, and its eye under.
                let (swimming, under_water) = live
                    .map(|sim| {
                        (
                            sim.swimming(id).unwrap_or(false),
                            sim.diving(id).is_some_and(|d| d.under),
                        )
                    })
                    .unwrap_or((false, false));
                Some((
                    id,
                    BodyMotion {
                        upright: posture.upright as f32,
                        lean: posture.lean as f32,
                        head_yaw_deg: posture.head_yaw_deg as f32,
                        head_pitch_deg: posture.head_pitch_deg as f32,
                        reach_m: posture.reach(character) as f32,
                        velocity,
                        turn_rate_deg: self.poses.turn_rate_deg(id) as f32,
                        grounded,
                        run,
                        aiming,
                        seat,
                        swimming,
                        under_water,
                        life,
                        // A body in its hands (`gamecraft_render::carry`).
                        carry: live.and_then(|sim| sim.carry(id)),
                        // A body that is down in its hold (`gamecraft_render::drag`).
                        drag: live.and_then(|sim| sim.drag(id)),
                        dragged: live.is_some_and(|sim| sim.dragging_of(id).is_some()),
                        dragged_normal: live.and_then(|sim| sim.lying_normal(id)),
                        // The seat's own clip and its points for the hands.
                        place: live.and_then(|sim| sim.seat_place(id)),
                        // A body that has fallen: the simulation's record of its fall, as the
                        // picture takes it (`gamecraft_render::collapse_pose`), with the box
                        // where the body lies at this moment between two ticks, as the display
                        // interpolates it: the box moves with the picture, not a tick at a time.
                        fall: live.and_then(|sim| sim.fallen(id)).map(|fallen| {
                            gamecraft_render::collapse_pose::Fall::of(fallen, e.rotation_y_deg).at(
                                self.poses.at(id, alpha).map_or(e.position, |p| p.position),
                                posture.laid,
                            )
                        }),
                    },
                ))
            })
            .collect()
    }

    /// The ground under each character's feet for the picture, by entity
    /// ([`FootGround`], for the renderer to put the feet on uneven ground:
    /// `docs/design/animation.md`, *Feet on uneven ground*). It is found under where the
    /// renderer drew the feet in the picture before ([`WorldRenderer::character_feet`]) with
    /// the engine's own queries: a ray down from above each ankle, as `query.raycast` casts
    /// one, through the terrain, a road's surface, a solid's shape and a solid model's
    /// collider boxes ([`ray::cast_in`]); its height over the entity's position and the
    /// surface's normal in world axes. The ray starts [`STEP_HEIGHT_M`] over the ankle, as
    /// high as the simulation lets a character step, and reaches [`GROUND_LIMIT_M`] below
    /// the ankle; what the character's collisions pass over is passed over
    /// ([`gamecraft_sim::collisions_pass_over`]), the one rule of its walk. No ground there,
    /// a ray that started inside a solid or a surface that faces down (`None` for that foot):
    /// the foot keeps its clip. A character the renderer did not pose, or that lies down, is
    /// left out. The renderer never queries the simulation itself: this is the host's half.
    pub fn feet_ground(&self, renderer: &WorldRenderer) -> BTreeMap<EntityId, FootGround> {
        let session = self.session();
        let heights = session.current_heights();
        let sim = session.live();
        // The world the queries read and its index, whether a world plays or not
        // ([`gamecraft_engine::Session::with_query_world`]): a ray looks at what is near the
        // foot. Until 2026-12-25 a world that did not play (a menu over its scene) had no
        // index here, and every ray looked at every entity.
        session.with_query_world(|world, index| {
            let stopped;
            let layers = match sim {
                Some(sim) => sim.layers(),
                None => {
                    stopped = LayerTable::of(world);
                    &stopped
                }
            };
            let under = |e: &Entity| {
                e.character()?;
                let feet = renderer.character_feet(e.id)?;
                let ankles: Vec<[f32; 3]> = feet.iter().map(|at| at.to_array()).collect();
                Some((
                    e.id,
                    ground_under(world, heights, Some(index), layers, e, &ankles),
                ))
            };
            match sim {
                // While the world plays the simulation names its characters: they are
                // asked, and no other entity is looked at for a foot it has not.
                Some(sim) => sim
                    .bodies()
                    .filter_map(|(id, _)| world.entity(id))
                    .filter_map(under)
                    .collect(),
                // While none plays the renderer names those it drew: the world is not
                // walked for them.
                None => renderer
                    .drawn_characters()
                    .into_iter()
                    .filter_map(|id| world.entity(id))
                    .filter_map(under)
                    .collect(),
            }
        })
    }

    /// The ground under the support elbow of the player, for the picture
    /// ([`ElbowGround`], for the renderer to rest a lying body's elbows on the ground:
    /// `docs/design/held-weapon.md`, *Prone in the first person*). It is found under where
    /// the renderer drew the elbow in the picture before
    /// ([`WorldRenderer::support_elbow`]) with one ray, as [`Game::feet_ground`] casts its,
    /// from [`STEP_HEIGHT_M`] over the elbow; its height over the entity's position and the
    /// surface's normal in world axes. No player, a third-person view, a player that does not
    /// lie or no ground there: an empty map, and the elbows bend as low as the arm allows.
    /// One ground height a lying first person viewer a frame, no more.
    pub fn elbow_ground(&self, renderer: &WorldRenderer) -> BTreeMap<EntityId, ElbowGround> {
        let Some(player) = self.player() else {
            return BTreeMap::new();
        };
        if !self.first_person_view() {
            return BTreeMap::new();
        }
        let Some(at) = renderer.support_elbow(player) else {
            return BTreeMap::new();
        };
        let session = self.session();
        let heights = session.current_heights();
        session.with_query_world(|world, index| {
            let stopped;
            let layers = match session.live() {
                Some(sim) => sim.layers(),
                None => {
                    stopped = LayerTable::of(world);
                    &stopped
                }
            };
            let Some(e) = world.entity(player) else {
                return BTreeMap::new();
            };
            under_elbow(
                at,
                gamecraft_sim::STEP_HEIGHT_M,
                e.position[1],
                |origin, max_m| {
                    let found = ray::cast_in(
                        world,
                        heights,
                        Some(index),
                        origin,
                        [0.0, -1.0, 0.0],
                        max_m,
                        |hit| collisions_pass_over(world, layers, player, hit),
                    )?;
                    Some((found.hit.distance_m, found.hit.normal))
                },
            )
            .map(|ground| BTreeMap::from([(player, ground)]))
            .unwrap_or_default()
        })
    }

    /// What the simulation has of the launchers' separable parts for the picture
    /// ([`PartsState`], for the renderer): held by state, loose in the world, and the nodes
    /// of a weapon's model that are out while their parts are. Nothing when nothing plays.
    pub fn parts(&self) -> gamecraft_engine::PartsState {
        self.host.session().parts()
    }

    /// The reloads under way, by entity, as the simulation says of them
    /// ([`gamecraft_sim::Sim::reload_of`]; `design/held-weapon.md`, *A visible reload*):
    /// for the renderer to play on each character's weapon. Empty when nothing plays.
    pub fn reloads(&self) -> BTreeMap<EntityId, gamecraft_render::ReloadPose> {
        let Some(sim) = self.host.session().live() else {
            return BTreeMap::new();
        };
        sim.bodies()
            .filter_map(|(id, _)| {
                let r = sim.reload_of(id)?;
                Some((
                    id,
                    gamecraft_render::ReloadPose {
                        done: r.done,
                        empty: r.empty,
                        total_s: r.total_s,
                    },
                ))
            })
            .collect()
    }

    /// The clips characters play by name (`anim.play`), by entity, as the simulation says of
    /// them (`gamecraft_sim::Sim::clips_playing`): for the renderer to lay over the
    /// locomotion's pose. A play's time is the last tick's and the fraction of the next, as
    /// the bodies are drawn. Empty when nobody plays.
    pub fn plays(&self) -> BTreeMap<EntityId, gamecraft_render::plays::ClipPlay> {
        let Some(sim) = self.host.session().live() else {
            return BTreeMap::new();
        };
        let ahead = self.step.alpha() * DT;
        sim.clips_playing()
            .map(|(id, run)| {
                (
                    id,
                    gamecraft_render::plays::ClipPlay {
                        clip: run.clip,
                        time_s: run.time_s + ahead,
                        weight: run.weight,
                        looped: run.looping,
                        layer: gamecraft_render::plays::PlayLayer::of_name(run.layer.name())
                            .unwrap_or(gamecraft_render::plays::PlayLayer::UpperBody),
                    },
                )
            })
            .collect()
    }

    /// How far each character's weapon is down, by entity, as the simulation says of it
    /// ([`gamecraft_sim::Sim::weapon_down`]; `design/held-weapon.md`, *Lowered on a toggle*
    /// and *The run pose*): for the renderer to draw on each character. Empty when every
    /// weapon is up.
    pub fn weapon_down(&self) -> BTreeMap<EntityId, gamecraft_render::hold::Down> {
        let Some(sim) = self.host.session().live() else {
            return BTreeMap::new();
        };
        sim.bodies()
            .filter_map(|(id, _)| {
                let d = gamecraft_automation::DownState::of(sim.weapon_down(id)?);
                Some((
                    id,
                    gamecraft_render::hold::Down {
                        lowered: d.lowered as f32,
                        run: d.run as f32,
                    },
                ))
            })
            .collect()
    }

    /// The `raise_held` key was pressed. What the player carries decides (`game/held_view.rs`
    /// raises a view): something with a view of its own raises it as the key is held; a
    /// weapon, and nothing with a view, is lowered on a toggle the simulation keeps, with the
    /// next record; with neither it is said once.
    fn raise_held_pressed(&mut self) {
        let carries_view = self
            .player()
            .and_then(|id| {
                held_view::Raised::view_of(self.host.session().current_world(), Some(id))
            })
            .is_some();
        let armed = self
            .host
            .session()
            .live()
            .and_then(|sim| self.player().and_then(|id| sim.magazine_of(id)))
            .is_some();
        if armed && !carries_view {
            self.raise_asked = self.player();
        } else {
            self.held_view_pressed();
        }
    }

    /// How far the player's own reload is, 0 to 1 over its own time; `None` while the weapon
    /// does not reload.
    fn player_reload(&self) -> Option<f64> {
        let sim = self.host.session().live()?;
        sim.reload_of(self.player()?).map(|r| r.done)
    }

    /// Brings the held weapon's motions to this frame: the aim moves towards what the button
    /// asks from the moment it asked, and the weapon's look hangs behind the view's turn.
    fn held_motion(&mut self) {
        let vaulting = self.player_vaulting();
        // Against a solid the player does not aim: the view leaves the sights; nor on a vault,
        // nor through a raised view of its own.
        let aiming =
            self.controls.record().aiming && !self.obstructed && !vaulting && !self.raised.asked();
        if self.aiming_asked != Some(aiming) {
            self.aim.hold(aiming, self.clock_s);
            self.aiming_asked = Some(aiming);
        }
        if self.lowering_asked != Some(vaulting) {
            self.lower.hold(vaulting, self.clock_s);
            self.lowering_asked = Some(vaulting);
        }
        self.lower.advance(self.clock_s);
        self.aim.advance(self.clock_s);
        // The aim button held past a click focuses the view: eased over its own time, from
        // what the weapon and its sight declare (the defaults with nothing carried).
        let focusing = self.controls.focusing();
        if self.focusing_asked != Some(focusing) {
            self.focus.hold(focusing, self.clock_s);
            self.focusing_asked = Some(focusing);
        }
        self.focus.advance(self.clock_s);
        self.view_focus = self
            .carried()
            .map_or((Focus::default(), Focus::default()), |carried| {
                (carried.focus_hip, carried.focus_sight)
            });
        let aim = self.aim.amount();
        let focus = self.focus.amount();
        // The weapon's lag behind a turn is the picture's own. The wander of the sight line
        // is the simulation's (`gamecraft_sim::sway`): by stance, steadied by the held breath,
        // greater after a run; the camera turns with it ([`Game::sight_offset_deg`]), so the
        // picture shows where the rounds go and draws no wander of its own.
        self.lag_deg = steadied(
            self.sway.lag_deg(
                self.controls.view_yaw_deg(),
                self.controls.view_pitch_deg(),
                self.clock_s,
            ),
            aim,
            focus,
            self.view_focus.0,
            self.view_focus.1,
        );
        // The breath the character holds (`hold_breath`, the simulation's) steadies the
        // weapon by the simulation's own share of the dispersion, and sways it worse once it
        // is spent: the picture follows where the shots go (`docs/design/held-weapon.md`).
        let breath = self.breath_share();
        if breath != 1.0 {
            self.lag_deg = [self.lag_deg[0] * breath, self.lag_deg[1] * breath];
        }
    }

    /// The share of its dispersion the player's character shoots with from its breath
    /// ([`gamecraft_sim::weapon::Breath::spread`]): 1 with nothing held and nothing to
    /// recover, under 1 while the held breath steadies it, over 1 once it is spent.
    fn breath_share(&self) -> f64 {
        let share = self
            .player()
            .and_then(|id| self.session().live().and_then(|sim| sim.breath(id)))
            .map_or(1.0, |b| b.spread());
        if share.is_finite() {
            share.clamp(0.0, 4.0)
        } else {
            1.0
        }
    }

    /// Where the simulation's sight line of the player stands from its look at the time
    /// drawn, in degrees `[pitch, yaw]`: the kick its shots gave its aim
    /// ([`gamecraft_sim::Sim::kick`]) and the wander of its sight line
    /// ([`gamecraft_sim::Sim::sway_at`]). The camera turns with both, so the crosshair and
    /// the dot stay on the line the rounds leave along. `[0, 0]` without a player or a
    /// simulation.
    fn sight_offset_deg(&self) -> [f64; 2] {
        let Some(player) = self.player() else {
            return [0.0; 2];
        };
        let Some(sim) = self.session().live() else {
            return [0.0; 2];
        };
        let [sway_pitch, sway_yaw] = sim.sway_at(player, self.time_s());
        let (kick_up, kick_side) = sim
            .kick(player)
            .map_or((0.0, 0.0), |kick| (kick.up_deg(), kick.side_deg()));
        let to_degrees = |mrad: f64| (mrad * 1e-3).to_degrees();
        let [pitch, yaw] = [
            kick_up + to_degrees(sway_pitch),
            kick_side + to_degrees(sway_yaw),
        ];
        if pitch.is_finite() && yaw.is_finite() {
            [pitch, yaw]
        } else {
            [0.0; 2]
        }
    }

    /// The lamps the running simulation switched against the document's word, and where the
    /// player's character looks (its spot points that way): what the renderer is given
    /// before each sync ([`gamecraft_render::WorldRenderer::set_lamps`]). Nothing while no
    /// world plays.
    pub fn lamps(&self) -> Lamps {
        let Some(sim) = self.session().live() else {
            return (BTreeMap::new(), None);
        };
        let look = self.player().and_then(|id| sim.look(id).map(|v| (id, v)));
        (sim.lamps_switched().clone(), look)
    }

    /// The window lost the keyboard, or the loading screen came over a world not seen yet
    /// ([`Game::hold_input`]): every key, button and drag is let go.
    pub fn release_keys(&mut self) {
        self.controls.release_all();
        // The pad too: what is held is owed its release, and counts as a new press only once
        // it was let go (`crate::pad::PadMapper::release`).
        self.pad.release();
        self.gm_release_mouse();
        self.map_release();
        self.inventory_release();
        self.menu_release();
    }

    /// The pointer was released: the mouse's buttons are let go, the keys stay.
    pub fn release_mouse(&mut self) {
        self.controls.release_mouse();
        self.gm_release_mouse();
        self.map_release();
        self.inventory_release();
        self.menu_release();
    }

    /// A frame of `frame_s` seconds passed: honours the world's view rule as it stands now,
    /// brings the menus a condition opens in line with the world, flies the game master's
    /// camera, stores a changed input, runs the ticks that are due (none while paused,
    /// stopped, or waiting on a menu that makes the game wait) and reads what the scenario
    /// tells. Returns the ticks run.
    pub fn frame(&mut self, frame_s: f64) -> u32 {
        // A start under way goes on; nothing else of the game runs meanwhile.
        if self.beginning() {
            self.starting_frame();
        } else {
            // A menu's row that waits runs once a frame drew it busy; the menus' sounds play.
            self.menu_frame_begin();
        }
        if self.beginning() {
            self.step.reset();
            return 0;
        }
        self.follow_asked_view();
        self.honour_the_view_rule();
        self.sync_look();
        // A peer that waits for the relay's start shows the world, not the screen a condition
        // would open: the start menu was closed to play in the session (`net_command_ran`),
        // and it would come back over the wait; the round's own rules open what comes next.
        if !self.waiting_for_relay() {
            self.session_mut().sync_menus();
        }
        if frame_s.is_finite() && frame_s > 0.0 {
            self.clock_s += frame_s;
        }
        self.session_mut().advance_debug_wall_time(frame_s);
        self.mix_from_session();
        self.keep_player_mix();
        self.gm_begin(frame_s);
        self.refresh_controls();
        // The time of the controls: a hold or a long press that is due turns on, before the
        // held weapon's motions read what is on.
        self.controls.advance_ms(frame_s_to_ms(frame_s));
        self.held_motion();
        // A held item's view of its own is raised on the same controls' time, after the weapon's
        // motions (`docs/design/held-weapon.md`, *Held view*).
        self.held_view_motion();
        self.map_motion();
        self.acted();
        self.keep_controls();
        self.keep_settings();
        self.keep_records();
        // The tick the session stands on, for what the network session does between frames.
        self.net
            .at(self.session().live().map_or(0, |sim| sim.tick()));
        if self.net.joined() {
            return self.frame_joined(frame_s);
        }
        // A peer at a relay reads the relay first; before it says start nothing steps.
        if self.peering() && !self.peer_frame_begin(frame_s) {
            self.step.reset();
            return 0;
        }
        // A server, or a peer, keeps stepping for its seats, whatever menu is open over it.
        let keeps_stepping = self.serving() | self.peering();
        // A peer that reached the tick it holds at stands there (`Game::hold_at`): its clock
        // is not advanced, so no tick is due, and what it has goes on (the relay is read,
        // its packets go out, the others confirm the tick).
        let holding = self.peering()
            && self
                .hold
                .is_some_and(|tick| self.session().live().is_some_and(|sim| sim.tick() >= tick));
        if !self.session().is_playing()
            || ((self.paused || self.held) && !keeps_stepping)
            || (self.menu_waits() && !keeps_stepping)
        {
            // A step another host ran meanwhile (the control socket's) is told here too.
            self.note_shots();
            self.step.reset();
            self.refresh_player();
            let ids = self.character_ids();
            let world = self.host.session().current_world();
            let postures = postures(self.host.session().live());
            self.poses.observe(world, ids, &postures);
            return 0;
        }
        // A window that only serves and watches (`net.host {play: false}`) sends no input:
        // every character is a seat's. A peer that is behind the present of the others (it
        // joined late) catches up first, without input.
        if self.net_plays() && !self.peer_catches_up() {
            self.send_input();
        }
        self.place_ear();
        // A world that steps on its input does not step by the clock (`docs/design/turns.md`):
        // the session gives a tick when a move is pending (the player's input record changed
        // into one with a control on, or a rule asked for a turn with `request_turn()`) and
        // none otherwise, so it is asked once a frame, and the rules of what a menu changed
        // still run.
        let turns = self
            .session()
            .live()
            .is_some_and(|sim| sim.world().view.turn_based);
        let mut ticks = if turns {
            1
        } else if holding {
            // The frame's time is not spent: once the hold ends the clock goes on from here.
            // One pass of the loop all the same: it reads what came and sends the frame's
            // packets, so the others confirm the tick the window stands on.
            self.step.reset();
            1
        } else {
            self.step.advance(frame_s)
        };
        // A peer that is behind the present catches up: up to three ticks a frame.
        if self.peering() && !holding {
            let catch_up = self
                .session()
                .rollback()
                .map_or(0, |rollback| rollback.catch_up_ticks());
            ticks = ticks.max(1 + catch_up as u32);
        }
        // The time the frame took, for the clock of a session of peers (`sim.step
        // {frame_ticks}`): said with the frame's first step, whether it steps or only waits.
        let frame_ticks = if self.peering() {
            // The frame's time in whole ticks, the fraction kept for the next frame.
            if frame_s.is_finite() && frame_s > 0.0 {
                self.clock_owed += frame_s * f64::from(gamecraft_sim::TICK_HZ);
            }
            let whole = self.clock_owed.floor().max(0.0);
            self.clock_owed -= whole;
            let whole = whole.min(3600.0);
            self.clock_owed = self.clock_owed.min(1.0);
            whole as u64
        } else {
            0
        };
        let mut first = true;
        let mut ran: u32 = 0;
        // The tick the simulation stands on: a step's answer says whether it moved (a world
        // that steps on its input gives no tick for a step without a move, and the frame's
        // count is of ticks, not of steps).
        let mut at = self.session().live().map_or(0, |sim| sim.tick());
        for _ in 0..ticks.max(u32::from(self.peering())) {
            // A server the window hosts takes its seats' input before the step, and sends
            // what the step moved after it (`game/net.rs`).
            if self.serving() {
                self.serve_before_tick(at.saturating_add(1));
            }
            // `hash: false`: the answer's hash would walk every entity that has health, and
            // the window never reads it. A peer that waits for another within the rollback
            // window (a late joiner's handshake, a slow peer), or holds at its tick, steps
            // nothing this frame, but reads what came and sends the frame's packets.
            // The session's pace holds a peer that stands more than `pace_ticks` ahead of
            // the one furthest behind: the frame reads and sends as one that waits.
            let waiting = self.peering()
                && self.session().rollback().is_some_and(|rollback| {
                    !rollback.waiting_for(at.saturating_add(1)).is_empty()
                        || !rollback.pacing_for(at.saturating_add(1)).is_empty()
                });
            // The hold is met tick by tick: a long frame or a catch-up step ends on the tick
            // the window holds at, not over it (`Game::hold_at`), and the ticks left in the
            // frame read what came and send the packets all the same.
            let holding = holding || (self.peering() && self.hold.is_some_and(|tick| at >= tick));
            let said_ticks = if first { frame_ticks } else { 0 };
            first = false;
            match self.session_mut().run(
                "sim.step",
                &json!({
                    "ticks": u64::from(!waiting && !holding && ticks > 0),
                    "frame_ticks": said_ticks,
                    "hash": false
                }),
            ) {
                Ok(answer) => {
                    self.note_step(&answer);
                    let now = answer.get("tick").and_then(Value::as_u64).unwrap_or(at);
                    if now > at {
                        ran = ran.saturating_add(u32::try_from(now - at).unwrap_or(u32::MAX));
                        at = now;
                        if self.serving() {
                            self.serve_after_tick(now);
                        }
                        self.ticked();
                    }
                    if self.peering() {
                        self.peer_after_step();
                    }
                }
                Err(e) => {
                    self.error(e.to_string());
                    break;
                }
            }
            // No input while the peer is behind the present: it catches up first, and the
            // engine refuses input there (`Rollback::plays_now`).
            if self.net_plays() && !holding && !self.peer_catches_up() {
                self.send_input();
            }
        }
        if self.peering() {
            self.tell_peer_warning();
        }
        if self.serving() {
            self.serve_epoch(at);
        }
        self.note_shots();
        if ran == 0 {
            let ids = self.character_ids();
            let world = self.host.session().current_world();
            self.poses
                .observe(world, ids, &postures(self.host.session().live()));
        }
        // The player first: what the scenario tells is told to whoever is followed now.
        self.refresh_player();
        if ran > 0 {
            self.play_heard();
        }
        // What a frame without a tick may have told (a game master's message between two
        // moves) is read in a world that steps on its input, where the next tick waits for a
        // move.
        if ran > 0 || !self.noticed || turns {
            self.read_notices();
        }
        ran
    }

    /// Keeps what the answer of a `sim.step` says of its tick for the picture and the sound:
    /// the inventory screen's events, the puffs and what was heard, and whether a rule changed
    /// who the player is. The launchers' doings come from the engine with every frame
    /// ([`Game::note_shots`]). The window's own steps come through here, and so does the tick
    /// of a menu button's move, which the host sends while the menu handles the click
    /// ([`Game::menu_act`](crate::game::menu)).
    fn note_step(&mut self, answer: &Value) {
        self.inventory_note(answer);
        self.note_hits(answer);
        self.note_heard(answer);
        // A trigger's action is a command: it may have changed who the player is.
        if answer
            .get("fired")
            .and_then(Value::as_array)
            .is_some_and(|f| !f.is_empty())
        {
            self.player_stale = true;
        }
    }

    /// A tick ran (the window's own, or the one of a menu button's move): the poses move on
    /// with it, and the controls that act once a tick saw them are spent.
    fn ticked(&mut self) {
        let ids = self.character_ids();
        let world = self.host.session().current_world();
        self.poses
            .ticked(world, ids, &postures(self.host.session().live()));
        self.controls.ticked();
    }

    /// The window's sound ([`audio`]): the samples, the output and the volume. The game's own
    /// sounds nothing until the window sets it; what a pack gave that could not be read is
    /// told here ([`Game::take_notices`]).
    pub fn set_audio(&mut self, audio: Audio) {
        self.audio = audio;
        for problem in self.audio.take_problems() {
            self.told.push(problem);
        }
        // The ambience layers of every pack the bank holds are the session's to report from
        // now on (the page hands over what it fetched; natively the host did already).
        let layers: Vec<gamecraft_project::AmbienceLayer> = self.audio.bank().ambience().to_vec();
        self.host.session_mut().set_ambience(layers);
        self.audio_from_world();
    }

    /// The world's sound settings to the window's sound: the HDR window and release of its
    /// `audio_environment`, and the air of its `sound`.
    fn audio_from_world(&mut self) {
        let world = self.session().current_world();
        let (window_db, release_s) = world
            .audio_environment
            .as_ref()
            .map_or((40.0, 1.0), |a| (a.hdr_window_db, a.hdr_release_s));
        let air = world
            .sound
            .as_ref()
            .map_or(crate::audio::AIR_REFERENCE_DB_PER_KM, |s| s.air_db_per_km);
        self.audio.set_hdr(window_db, release_s);
        self.audio.set_air(air);
    }

    /// The window's sound.
    pub fn audio(&self) -> &Audio {
        &self.audio
    }

    /// The window's sound, to change.
    pub fn audio_mut(&mut self) -> &mut Audio {
        &mut self.audio
    }

    /// M or the pack's own binding for `mute`: whether nothing sounds now.
    pub fn toggle_mute(&mut self) -> bool {
        let muted = self.audio.toggle_mute();
        self.told
            .push(if muted { "Muted" } else { "Sound on" }.to_owned());
        muted
    }

    /// Where the window listens: the followed character's eye and the view's facing, else the
    /// camera's position and where it looks.
    fn listener(&self) -> Option<Listener> {
        let session = self.session();
        let world = session.current_world();
        let alpha = self.step.alpha();
        if self.world_scene_camera().is_none()
            && let Some((entity, character)) = self
                .player()
                .and_then(|id| world.entity(id))
                .and_then(|e| e.character().map(|c| (e, c)))
        {
            let pose = self.poses.at(entity.id, alpha).unwrap_or(Pose {
                position: entity.position,
                yaw_deg: entity.rotation_y_deg,
                posture: Posture::default(),
            });
            let yaw = self.controls.view_yaw_deg();
            return Some(Listener {
                position: rig::eye(&pose, character, self.controls.yaw_deg()).to_array(),
                yaw_deg: yaw,
            });
        }
        let camera = match self.sight() {
            Sight::Free(camera) => camera,
            Sight::Frame(_) => self.camera(self.aspect.get()),
            Sight::Follow { camera, .. } | Sight::Configured { camera, .. } => camera.camera,
        };
        let (dx, _, dz) = (
            camera.target[0] - camera.position[0],
            camera.target[1] - camera.position[1],
            camera.target[2] - camera.position[2],
        );
        Some(Listener {
            position: camera.position,
            yaw_deg: yaw_of(dx, dz).unwrap_or(0.0),
        })
    }

    /// Puts the host's ear where the camera is while nobody is followed (`sim.listen`), once
    /// per place it moves to; takes it away while a character is followed, whose own `heard`
    /// events the window plays.
    fn place_ear(&mut self) {
        let followed = self.player().is_some();
        let wanted = if followed {
            None
        } else {
            self.listener().map(|l| l.position)
        };
        let moved = match (wanted, self.ear) {
            (None, None | Some(None)) => false,
            (Some(_), None | Some(None)) | (None, Some(Some(_))) => true,
            (Some(a), Some(Some(b))) => a.iter().zip(b.iter()).any(|(x, y)| (x - y).abs() > 0.01),
        };
        if moved
            && self.session().is_playing()
            && let Err(e) = self
                .session_mut()
                .run("sim.listen", &json!({ "at": wanted }))
        {
            self.error(e.to_string());
            return;
        }
        self.ear = Some(wanted);
    }

    /// The listener's position and where it looks, for the window's sound.
    pub fn listener_pose(&self) -> Option<Listener> {
        self.listener()
    }

    /// Keeps the `heard` events of a `sim.step` answer that are the listener's: the followed
    /// character's, or the host's ear's (no `who`).
    fn note_heard(&mut self, answer: &Value) {
        let Some(events) = answer.get("events").and_then(Value::as_array) else {
            return;
        };
        let player = self.player().map(|id| json!(id.0));
        for e in events {
            if e.get("event").and_then(Value::as_str) != Some("heard") {
                continue;
            }
            let who = e.get("who");
            match (player.as_ref(), who) {
                (None, None) => self.heard.push(e.clone()),
                (Some(id), Some(who)) if who == id => self.heard.push(e.clone()),
                _ => {}
            }
        }
    }

    /// The audio zones of the world shown: looked at again when the view changed and an entity
    /// came or went, or every thirtieth frame a command may have moved one (the view's
    /// revision moves with every step), and built again when an entity that changed since is
    /// a zone or was one ([`Zones::stand`]): the world's entities are walked for them only
    /// then.
    pub(crate) fn zones(&mut self) -> &Zones {
        let revision = self.session().view_revision();
        let count = self.session().current_world().entity_count();
        let (at, frames, built_count, _) = &mut self.zones;
        *frames = frames.saturating_add(1);
        let stale = *at != Some(revision);
        if stale && (*built_count != count || *frames >= 30) {
            // Built again only when a zone may differ: the entities that changed since the
            // zones were built say so, and the world is not walked for the zones it still has.
            let world = self.session().current_world().clone();
            let stand = self
                .zones_of
                .as_ref()
                .is_some_and(|before| self.zones.3.stand(before, &world));
            let zones = if stand {
                std::mem::take(&mut self.zones.3)
            } else {
                Zones::build(&world)
            };
            self.zones_of = Some(world);
            self.zones = (Some(revision), 0, count, zones);
            self.audio_from_world();
        }
        &self.zones.3
    }

    /// The material of the hit nearest `point` within [`crate::audio::HIT_MATCH_M`], for the
    /// sound of an impact that reached the ear later than the hit itself.
    fn struck_material(&self, point: [f64; 3]) -> Option<String> {
        self.hit_materials
            .iter()
            .filter(|(at, _, _)| {
                (at[0] - point[0])
                    .hypot(at[1] - point[1])
                    .hypot(at[2] - point[2])
                    <= crate::audio::HIT_MATCH_M
            })
            .filter_map(|(_, material, _)| material.clone())
            .next_back()
    }

    /// Plays what reached the listener in the ticks this frame ran, when the picture shows
    /// it: the sound's clock is set to the picture's time first. A `heard` event plays by
    /// the zones the listener and the sound are in; the player's own shots play from the
    /// steps' `shots`.
    fn play_heard(&mut self) {
        let heard = std::mem::take(&mut self.heard);
        let own_shots = std::mem::take(&mut self.own_shots);
        if heard.is_empty() && own_shots.is_empty() {
            return;
        }
        if let Some(listener) = self.listener() {
            self.audio.set_listener(listener);
        }
        // The picture is between the last two ticks: a sound of the tick that just ended
        // plays as the picture reaches the moment it arrived.
        let picture_s = self.session().live().map_or(0.0, |sim| {
            (sim.tick() as f64 - 1.0 + self.step.alpha()) * DT
        });
        self.audio.sync(picture_s);
        let ear = self.listener().map_or([0.0; 3], |l| l.position);
        let listener_environment = Some(self.zones().environment_at(ear).to_owned());
        let player = self.player();
        let mut hearings: Vec<Hearing> = Vec::new();
        for event in &heard {
            let point = vec3_of(event.get("point"));
            let source_environment = point.map(|p| self.zones().environment_at(p).to_owned());
            let material = (event.get("kind").and_then(Value::as_str) == Some("impact"))
                .then_some(point)
                .flatten()
                .and_then(|p| self.struck_material(p));
            // What the event's shooter fires, read from the running world before the sound
            // is asked to play.
            let shooter = event
                .get("target")
                .and_then(Value::as_u64)
                .map(EntityId)
                .and_then(|id| self.shooter(id, event.get("round").and_then(Value::as_str)));
            hearings.push(Hearing {
                listener_environment: listener_environment.clone(),
                source_environment,
                shooter,
                material,
                surface: None,
                event: Some(event.clone()),
                own_shot: None,
            });
        }
        // The player's own shots: from the muzzle, for the launcher that fired.
        let mut own_hearings: Vec<Hearing> = Vec::new();
        for shot in own_shots {
            if Some(shot.entity) != player {
                continue;
            }
            let Some(shooter) = self.shooter(shot.entity, shot.round.as_deref()) else {
                continue;
            };
            // The shots of the launcher that fired: the one in the hands.
            let count = self
                .session()
                .live()
                .and_then(|sim| sim.magazine_of(shot.entity))
                .map_or(0, |m| m.shots);
            let here = self.zones().environment_at(shot.point).to_owned();
            own_hearings.push(Hearing {
                listener_environment: listener_environment.clone(),
                source_environment: Some(here),
                shooter: Some(shooter),
                material: None,
                surface: None,
                event: None,
                own_shot: Some(OwnShot {
                    point: shot.point,
                    at_s: shot.at_s,
                    count,
                }),
            });
        }
        hearings.extend(own_hearings);
        for hearing in hearings {
            self.audio.hear_in(hearing);
        }
        // What the HDR window left out is the mix's business, not a notice.
        let _ = self.audio.take_culled();
    }

    /// Runs one line of the control protocol (`gamecraft-cli serve`'s JSON lines) on the
    /// session and returns the reply line; `None` for a blank line. Never panics.
    pub fn control(&mut self, line: &str) -> Option<String> {
        // A command never meets half a start: the rest of it runs first.
        self.end_starting();
        // The view's revision moves with every command that changes the world shown, and with
        // no query: so only a line that changed something searches for the player again.
        let before = self.session().view_revision();
        let resume = self.session().resume_revision();
        let was_serving = self.serving();
        let was_joined = self.net.joined();
        #[cfg(not(target_arch = "wasm32"))]
        let was_peering = self.peering();
        #[cfg(target_arch = "wasm32")]
        let was_peering = false;
        let waited =
            !self.session().is_playing() && self.session().menu_open_or_behind(menu::START_ID);
        let reply = rpc::handle_line(&mut self.host, line);
        // The game began while the start menu waited (a row of it, by `ui.act`): the window
        // begins with it.
        if waited && self.session().is_playing() && self.session().resume_revision() == resume {
            self.started();
        }
        if self.session().resume_revision() != resume {
            self.present_loaded_game();
        } else if self.session().view_revision() != before {
            self.player_stale = true;
            self.refresh_player();
            // A server's seats follow what the host changed in the document.
            if self.serving() {
                self.serve_host_command();
            }
        }
        // What the network commands did to the window itself (`game/net.rs`): a join made
        // while the start menu waited is remembered, wherever it was asked from.
        self.net_command_ran(was_serving, was_joined, was_peering, waited);
        reply
    }

    /// Stops the simulation if it runs and starts it again from the document (F6). A menu
    /// that is open closes first: the start menu too, so F6 plays.
    pub fn restart(&mut self) {
        self.restart_then(&[]);
    }

    /// [`Game::restart`], then the commands of `then` on the new world, before a frame shows
    /// it: what a menu's `restart` brought. A start menu that opens on a variable they change
    /// is never seen. The first one refused ends it: the window says why, and so does the menu
    /// that is open then.
    pub fn restart_then(&mut self, then: &[MenuCommand]) {
        // The simulation of a window in a network session is not its own to start again
        // (`net.leave` gives it back): a server's is every seat's, a client's shows the
        // server's.
        if self.net.busy() {
            self.told.push(
                "The simulation is the network session's while the window hosts or joined \
                 one: it does not start again here (net.leave first)"
                    .to_string(),
            );
            return;
        }
        if self.menu_open() {
            self.session_mut().ui_close();
        }
        if self.session().is_playing()
            && let Err(e) = self.session_mut().run("sim.stop", &json!({}))
        {
            self.error(e.to_string());
        }
        self.begin_restart(then);
    }

    /// Runs the commands a menu's `restart` brought on the world that has just started.
    fn for_the_new_world(&mut self, then: &[MenuCommand]) {
        if then.is_empty() || !self.session().is_playing() {
            return;
        }
        for next in then {
            if let Err(why) = self.host.execute(&next.command, &next.params) {
                self.told.push(format!("The menu: {why}"));
                // The menu the new world opens is there to say it before the next frame.
                self.session_mut().sync_menus();
                self.session_mut().menu_refusal(Some(why));
                break;
            }
        }
        self.refresh_controls();
        self.player_stale = true;
    }

    /// The camera of the view, for a picture of width / height `aspect`: the player's eyes or
    /// boom at its interpolated pose; without a player (or with a camera that is not valid), a
    /// view of the whole world. [`Game::follows`] says which of the two, and why.
    pub fn camera(&self, aspect: f64) -> Camera {
        self.camera_kicked(aspect, 0.0).camera
    }

    /// [`Game::camera`] with a first-person view's pitch raised by `kick_deg` (the spring of
    /// the player's latest shot, the picture's) and turned by where the simulation's sight
    /// line stands from the look ([`Game::sight_offset_deg`]: the kick of its shots and the
    /// sway; always drawn, reduced motion or not, since they are where the rounds go).
    pub fn camera_kicked(&self, aspect: f64, kick_deg: f64) -> CameraView {
        self.aspect.set(aspect);
        // With reduced motion the player's shot does not kick the camera by the picture's
        // spring (the simulation's aim is unchanged: it is the picture's).
        let spring = if self.session().settings().reduce_motion {
            0.0
        } else {
            kick_deg
        };
        let [pitch, yaw] = self.sight_offset_deg();
        match self.sight_kicked([spring + pitch, yaw]) {
            Sight::Follow { camera, .. } | Sight::Configured { camera, .. } => camera,
            Sight::Free(camera) => camera.into(),
            Sight::Frame(why) => {
                let session = self.session();
                let world = session.current_world();
                let camera = Camera::framing(world, session.current_heights(), aspect);
                if matches!(why, Follows::NoCharacter { .. } | Follows::Gone { .. })
                    && let Some(settings) = &world.view.camera
                    && let Ok(view) = CameraView::with_settings(
                        Camera {
                            fov_y_deg: self.fov_y_deg(),
                            ..camera
                        },
                        settings,
                    )
                {
                    return view;
                }
                camera.into()
            }
        }
    }

    /// Whom the camera follows, or why the window shows the whole world from above.
    pub fn follows(&self) -> Follows {
        match self.sight() {
            Sight::Follow { id, .. } => Follows::Character {
                id,
                name: self
                    .session()
                    .current_world()
                    .entity(id)
                    .map_or_default(|e| e.name.clone()),
                view: self.view,
            },
            Sight::Configured { mode, target, .. } => Follows::Configured { mode, target },
            Sight::Free(_) => Follows::GameMaster,
            Sight::Frame(why) => why,
        }
    }

    /// The player's camera at its interpolated pose, or why there is none.
    fn sight(&self) -> Sight {
        self.sight_kicked([0.0; 2])
    }

    /// [`Game::sight`] with the view turned by `offset_deg`, `[pitch, yaw]`: the picture's
    /// spring of a shot and the simulation's kick and sway.
    fn sight_kicked(&self, offset_deg: [f64; 2]) -> Sight {
        // The game master's free camera is the picture, whoever is followed.
        if let Some(camera) = self.gm_camera() {
            return Sight::Free(camera);
        }
        let session = self.session();
        let world = session.current_world();
        if let Some(settings) = self.world_scene_camera() {
            let target = settings.resolve_target(world);
            let camera = match target {
                Some(entity) => {
                    let pose = self.poses.at(entity.id, self.step.alpha());
                    let (position, yaw) = pose
                        .map_or((entity.position, entity.rotation_y_deg), |pose| {
                            (pose.position, pose.yaw_deg)
                        });
                    CameraView::follow(settings, position, yaw, world.view.fov_y_deg)
                }
                None if settings.mode == CameraMode::Fixed => {
                    CameraView::fixed(settings, world.view.fov_y_deg)
                }
                None => Err(gamecraft_render::RenderError::BadRequest(
                    "camera.target does not name an entity in this world".into(),
                )),
            };
            return match camera {
                Ok(camera) => Sight::Configured {
                    camera,
                    mode: settings.mode,
                    target: target.map(|entity| entity.id),
                },
                Err(why) => Sight::Frame(Follows::InvalidWorldCamera(why.to_string())),
            };
        }
        if let Some(sight) = self.seat_camera(offset_deg) {
            return sight;
        }
        let heights = session.current_heights();
        let Some((entity, character)) = self
            .player()
            .and_then(|id| world.entity(id))
            .and_then(|e| e.character().map(|c| (e, c)))
        else {
            return Sight::Frame(self.why_nobody());
        };
        let camera = self.rig_for(entity, character, heights, offset_deg);
        let mut view = match &world.view.camera {
            Some(settings) => match CameraView::with_settings(camera, settings) {
                Ok(view) => view,
                Err(why) => return Sight::Frame(Follows::InvalidWorldCamera(why.to_string())),
            },
            None => CameraView::from(camera),
        };
        // Through the eyes of a body that lies, the picture rolls with it
        // (`docs/design/death.md`, *The picture*).
        view = view.rolled(self.rig_roll(entity.id));
        let camera = view.camera;
        // Aimed, a first-person view narrows by the stated share, with the weapon's move; the
        // aim button held past a click narrows it further by what is carried
        // (`docs/design/held-weapon.md`, *Focus*): the base times the aim's share times the
        // focus's. A telescopic lens aimed through magnifies the tangent of that field by its
        // magnification (*Magnification*), and so does what the mounts of the weapon declare
        // (`aim_zoom`, read from the running world every frame: a mount taken off while aiming
        // widens the view at once; `docs/design/attachments.md`, *What an attachment changes
        // about its weapon*); a held view raised narrows towards its item's own field (while
        // raised the window sends no `aiming`, so the two never narrow at once).
        let camera = if self.view == ViewMode::FirstPerson {
            Camera {
                fov_y_deg: self
                    .held_view_fov_deg(self.aimed_fov_deg(camera.fov_y_deg, self.focus.amount())),
                ..camera
            }
        } else {
            camera
        };
        view.camera = camera;
        match camera.validate() {
            Ok(()) => Sight::Follow {
                id: entity.id,
                camera: view,
            },
            Err(why) => Sight::Frame(Follows::InvalidCamera {
                id: entity.id,
                name: entity.name.clone(),
                why: why.to_string(),
            }),
        }
    }

    /// The player's camera from the camera block of the seat it sits in, when the seat has one
    /// (`docs/design/camera.md`, *A camera per seat*); `None` on foot or in a seat without a
    /// block, where the player's usual camera stands at the seat. A first- or third-person
    /// block keeps the player's rig where the seat is and gives it its field of view,
    /// projection and clipping; a fixed block's points are the vehicle's own; a following or
    /// top-down block follows the entity it names, else the vehicle of the seat, at its
    /// interpolated pose.
    fn seat_camera(&self, offset_deg: [f64; 2]) -> Option<Sight> {
        let session = self.session();
        let sim = session.live()?;
        let player = self.player()?;
        let seated = sim.seated(player)?;
        let (_, seat) = sim.seat_of(seated)?;
        let settings = seat.camera.as_ref()?;
        let world = session.current_world();
        let fov_deg = world.view.fov_y_deg;
        let followed = settings
            .resolve_target(world)
            .map_or(seated.vehicle, |e| e.id);
        let view = match settings.mode {
            CameraMode::FirstPerson | CameraMode::ThirdPerson => {
                let (entity, character) = world
                    .entity(player)
                    .and_then(|e| e.character().map(|c| (e, c)))?;
                let rig = self.seat_rig(
                    entity,
                    character,
                    seated.vehicle,
                    session.current_heights(),
                    offset_deg,
                );
                CameraView::with_settings(
                    Camera {
                        fov_y_deg: settings.fov_deg(fov_deg, None),
                        ..rig
                    },
                    settings,
                )
            }
            CameraMode::Fixed => CameraView::fixed(settings, fov_deg).map(|view| {
                match world.entity(seated.vehicle) {
                    Some(vehicle) => view.carried(
                        self.in_vehicle(vehicle, [0.0; 3]),
                        vehicle.orientation().quaternion(),
                    ),
                    None => view,
                }
            }),
            CameraMode::Follow | CameraMode::TopDown => {
                let (position, yaw_deg) = self
                    .poses
                    .at(followed, self.step.alpha())
                    .map(|pose| (pose.position, pose.yaw_deg))
                    .or_else(|| {
                        world
                            .entity(followed)
                            .map(|e| (e.position, e.rotation_y_deg))
                    })
                    .unwrap_or(([0.0; 3], 0.0));
                // A block without a target follows the vehicle: given it here, as the view
                // insists on one.
                let aimed = WorldCamera {
                    target: settings.target.clone().or(Some(CameraTarget::Id(followed))),
                    ..settings.clone()
                };
                CameraView::follow(&aimed, position, yaw_deg, fov_deg)
            }
        };
        let target = match settings.mode {
            CameraMode::Fixed => None,
            CameraMode::FirstPerson | CameraMode::ThirdPerson => Some(player),
            CameraMode::Follow | CameraMode::TopDown => Some(followed),
        };
        Some(match view {
            Ok(camera) => Sight::Configured {
                camera,
                mode: settings.mode,
                target,
            },
            Err(why) => Sight::Frame(Follows::InvalidWorldCamera(why.to_string())),
        })
    }

    /// Why there is nobody to follow: the world has no character, or the one `--follow` named
    /// is gone.
    fn why_nobody(&self) -> Follows {
        let world = self.session().current_world().name.clone();
        match &self.follow {
            Follow::First => Follows::NoCharacter { world },
            Follow::Named(name) => Follows::Gone {
                world,
                name: name.clone(),
            },
        }
    }

    /// How far the view of the player rolls with the body it lies in, degrees, in the first
    /// person only (`docs/design/death.md`, *The picture*): from its posture as the frame
    /// shows it, held to thirty while the body moves and level at rest. A body that is up, a
    /// third-person boom, or nobody: 0.
    fn rig_roll(&self, id: EntityId) -> f64 {
        if self.view != ViewMode::FirstPerson {
            return 0.0;
        }
        let laid = self
            .poses
            .posture_at(id, self.step.alpha())
            .and_then(|posture| posture.laid);
        let Some(laid) = laid else {
            return 0.0;
        };
        let resting = self.host.session().live().is_some_and(|sim| {
            sim.fallen(id)
                .is_some_and(|f| f.stage == gamecraft_sim::collapse::FallStage::Resting)
        });
        let roll = laid.eye_roll_deg(resting);
        if roll.is_finite() { roll } else { 0.0 }
    }

    /// The eye of a player whose body has fallen, on the free side of a wall
    /// (`collapse_pose::eye_off_the_wall`): the simulation's record gives the box, the ray that
    /// finds what is solid says how much room there is on either side of it, and the eye moves
    /// from the box's axis towards the room by as far as the box is thick and no further. A
    /// body that is up, one without a record, or nothing to ask what is solid: the eye as it
    /// was.
    fn rig_eye_off_the_wall(&self, id: EntityId, eye: DVec3) -> DVec3 {
        if self.view != ViewMode::FirstPerson {
            return eye;
        }
        let Some(sim) = self.session().live() else {
            return eye;
        };
        let Some(record) = sim.fallen(id) else {
            return eye;
        };
        let facing = sim.world().entity(id).map_or(0.0, |e| e.rotation_y_deg);
        let fall = gamecraft_render::collapse_pose::Fall::of(record, facing);
        let Some(cast) = self.solid_cast() else {
            return eye;
        };
        let cast = |from: [f64; 3], along: [f64; 3], reach: f64| -> Option<f64> {
            cast(DVec3::from_array(from), DVec3::from_array(along), reach)
        };
        let moved =
            gamecraft_render::collapse_pose::eye_off_the_wall_in(&fall, eye.to_array(), &cast);
        DVec3::from_array(moved)
    }

    /// The camera that follows the character `entity` at its interpolated pose: its eyes or
    /// its boom, by the view.
    fn rig_for(
        &self,
        entity: &Entity,
        character: &Character,
        heights: Option<&HeightField>,
        offset_deg: [f64; 2],
    ) -> Camera {
        let pose = self.poses.at(entity.id, self.step.alpha()).unwrap_or(Pose {
            position: entity.position,
            yaw_deg: entity.rotation_y_deg,
            posture: Posture::default(),
        });
        // Where the view looks: the body's facing and tilt, with the head's while free look is
        // held (the body and the muzzle stay; the simulation's head follows within a tick).
        let ([eye_pitch, eye_yaw], _) = self.eye_split();
        // The sight line of the simulation stands from the look by the kick and the sway.
        let [offset_pitch, offset_yaw] = offset_deg;
        // A gunner serving a ring mount rides the cradle (`docs/design/camera.md`, *A gunner's
        // camera*): the view looks where the bore points, which follows the mouse at the
        // mount's rates and stops at its limits.
        let [yaw, pitch] = rig::looks_along(
            self.mount_bore(),
            [self.controls.view_yaw_deg(), self.controls.view_pitch_deg()],
            [eye_yaw + offset_yaw, eye_pitch + offset_pitch],
        );
        // The eye by the posture (stance, lean, lying), turned to where the body looks: it
        // follows the mouse within a tick. In the first person of a seat that says where its
        // occupant's eyes are, it is there.
        let eye = Some(self.view)
            .filter(|view| *view == ViewMode::FirstPerson)
            .and_then(|_| self.seated_eye(entity.id, character))
            .unwrap_or_else(|| rig::eye(&pose, character, self.controls.yaw_deg()));
        // A box end by a wall keeps the eye on the free side of it
        // (`docs/design/death.md`, *The picture*).
        let eye = self.rig_eye_off_the_wall(entity.id, eye);
        let camera = match self.view {
            ViewMode::FirstPerson => rig::first_person_at(eye, yaw, pitch),
            ViewMode::ThirdPerson => rig::third_person_at(eye, yaw, pitch, heights),
        };
        // How wide it sees: the player's own field of view, else the world's rule as it stands
        // (a `view.set` while playing applies at the next frame).
        Camera {
            fov_y_deg: self.fov_y_deg(),
            ..camera
        }
    }

    /// A point of the own frame of `vehicle` in the world: turned as the last tick left it, and
    /// moved on to where the frame shows the vehicle.
    fn in_vehicle(&self, vehicle: &Entity, local: [f64; 3]) -> DVec3 {
        let turn: gamecraft_math::DQuat = vehicle.orientation().quaternion();
        let shown = self
            .poses
            .at(vehicle.id, self.step.alpha())
            .map_or(vehicle.position, |pose| pose.position);
        DVec3::from_array(shown) + turn * DVec3::from_array(local)
    }

    /// Where the eyes of the character `id` are while its seat says so (the seat's `eye`, or
    /// over its `cushion`: [`gamecraft_world::Seat::seated_eye`], as the simulation has them,
    /// [`gamecraft_sim::Sim::eye`]), where the frame shows the vehicle; `None` on foot and in
    /// any other seat, whose occupant's eyes are a standing body's over the seat.
    fn seated_eye(&self, id: EntityId, character: &Character) -> Option<DVec3> {
        let sim = self.session().live()?;
        let (vehicle, seat) = sim.seat_of(sim.seated(id)?)?;
        let eye = seat.seated_eye(character.height_m, character.eye_height_m)?;
        Some(self.in_vehicle(vehicle, eye))
    }

    /// The seated player's rig, where the seat looks from its own camera block
    /// (`docs/design/camera.md`, *A camera per seat*): in the first person the eye stands at
    /// the seat's `eye` when it has one, the model's camera socket turned with the vehicle, or
    /// over its `cushion` ([`Self::seated_eye`]), else where a character's would stand at the
    /// seat; in the third person the boom is an orbit around the vehicle, its length by the
    /// vehicle's size, and the mouse turns it.
    fn seat_rig(
        &self,
        player: &Entity,
        character: &Character,
        vehicle: EntityId,
        heights: Option<&HeightField>,
        offset_deg: [f64; 2],
    ) -> Camera {
        let pose = self.poses.at(player.id, self.step.alpha()).unwrap_or(Pose {
            position: player.position,
            yaw_deg: player.rotation_y_deg,
            posture: Posture::default(),
        });
        let ([eye_pitch, eye_yaw], _) = self.eye_split();
        let [offset_pitch, offset_yaw] = offset_deg;
        let (yaw, pitch) = (
            self.controls.view_yaw_deg() + eye_yaw + offset_yaw,
            self.controls.view_pitch_deg() + offset_pitch + eye_pitch,
        );
        let vehicle_entity = self.session().current_world().entity(vehicle);
        let camera = if self.view == ViewMode::ThirdPerson {
            let Some(vehicle_entity) = vehicle_entity else {
                return rig::first_person_at(DVec3::from_array(pose.position), yaw, pitch);
            };
            let extent = vehicle_entity
                .shape()
                .map_or([0.0; 3], |shape| shape.extent());
            let centre = self.in_vehicle(vehicle_entity, [0.0, extent[1] / 2.0, 0.0]);
            let ground = |x: f64, z: f64| heights.and_then(|h| h.height_at(x, z));
            rig::third_person_boom_at(centre, yaw, pitch, rig::vehicle_boom(extent), &ground)
        } else if let Some(eye) = self.seated_eye(player.id, character) {
            rig::first_person_at(eye, yaw, pitch)
        } else {
            rig::first_person_at(
                rig::eye(&pose, character, self.controls.yaw_deg()),
                yaw,
                pitch,
            )
        };
        Camera {
            fov_y_deg: self.fov_y_deg(),
            ..camera
        }
    }

    /// The base vertical field of view, degrees, before the aim and focus narrow it.
    /// The game master's free camera has its own field of view.
    pub fn fov_y_deg(&self) -> f64 {
        let own = self
            .session()
            .player_choice(PlayerSetting::Fov)
            .and_then(PlayerValue::number);
        let view = &self.session().current_world().view;
        match &view.camera {
            Some(camera) => camera.fov_deg(view.fov_y_deg, own),
            None => own.unwrap_or(view.fov_y_deg),
        }
    }

    /// The player's own vertical field of view for this run, degrees
    /// ([`crate::args::parse_fov`] reads `--fov` and `?fov=`), over the kept one
    /// (`ui.setting`'s `fov`). Applied at the next frame in perspective player views.
    pub fn set_fov(&mut self, fov: Option<f64>) {
        let fov = fov.filter(|degrees| degrees.is_finite());
        self.session_mut()
            .set_setting_over(PlayerSetting::Fov, fov.map(PlayerValue::Number));
    }

    /// The quality of the live frames for this run (`--quality`, `?quality=`), over the
    /// player's own.
    pub fn set_quality_over(&mut self, quality: Quality) {
        self.session_mut().set_setting_over(
            PlayerSetting::Quality,
            Some(PlayerValue::Name(quality.name().to_string())),
        );
    }

    /// The person the player asked for, by the command line or the kept setting; `None`: the
    /// world's.
    fn asked_view(&self) -> Option<ViewMode> {
        match self.session().player_choice(PlayerSetting::View)?.name()? {
            "first" => Some(ViewMode::FirstPerson),
            "third" => Some(ViewMode::ThirdPerson),
            _ => None,
        }
    }

    /// Takes up a change of the person asked for since the last frame, as far as the world
    /// allows it. The key that switches the view changes no setting.
    fn follow_asked_view(&mut self) {
        let asked = self.asked_view();
        if asked == self.followed_view {
            return;
        }
        self.followed_view = asked;
        if let Some(view) = asked
            && self.session().player_fixed(PlayerSetting::View).is_none()
        {
            self.view = view;
        }
    }

    /// The first-person field of view of `base_deg` as the aim, the sight, the mounts of the
    /// weapon and `focus` of the focus (0 to 1) leave it.
    fn aimed_fov_deg(&self, base_deg: f64, focus: f64) -> f64 {
        let carried = self.carried();
        let lens = carried.as_ref().and_then(|carried| carried.lens.as_ref());
        let (hip, sight) = self.view_focus;
        let aim = self.aim.amount();
        let through_the_lens = fov_lens_deg(base_deg, aim, focus, hip, sight, lens);
        fov_zoomed_deg(through_the_lens, aim, self.mounts_zoom())
    }

    /// What the mounts of the weapon in the player's hands magnify the aimed view by.
    fn mounts_zoom(&self) -> f64 {
        self.player()
            .zip(self.session().live())
            .map_or(1.0, |(id, sim)| sim.aim_zoom(id))
    }

    /// The mouse's way as the player's settings count it, before the controls read it: times
    /// the sensitivity, as far as the weapon has moved to the eye times the factor of the aim,
    /// or of the optic that magnifies; upside down when the look is inverted. Through an optic
    /// that magnifies the view turns by what its picture shows first
    /// ([`Game::optic_turn_share`]; `docs/design/locale.md`, *Through a sight that magnifies*),
    /// and so it does through a held view that is raised and a seat's own narrow camera.
    /// The input record is made of what comes out, so the simulation knows nothing of a
    /// setting.
    fn mouse_way(&self, dx: f64, dy: f64) -> (f64, f64) {
        let session = self.session();
        let number = |setting| {
            session
                .player_value(setting)
                .and_then(|v| v.number())
                .unwrap_or(1.0)
        };
        let optic = |amount: f64| 1.0 + (number(PlayerSetting::OpticSensitivity) - 1.0) * amount;
        let aimed = self.aim.amount().clamp(0.0, 1.0);
        let over = if let Some(share) = self.seat_turn_share() {
            share * optic(1.0)
        } else if aimed == 0.0 {
            1.0
        } else if let Some(share) = self.optic_turn_share(aimed) {
            share * optic(aimed)
        } else {
            1.0 + (number(PlayerSetting::AimSensitivity) - 1.0) * aimed
        };
        // An aim that goes down while the view is raised: each is slowed as far as it is there.
        let over = match self.raised_turn_share() {
            Some((share, raised)) => over * share * optic(raised),
            None => over,
        };
        let by = number(PlayerSetting::MouseSensitivity) * over;
        let down = if self.inverts_look() { -by } else { by };
        (dx * by, dy * down)
    }

    /// Whether the player's setting inverts the look.
    fn inverts_look(&self) -> bool {
        self.session()
            .player_value(PlayerSetting::InvertLook)
            .and_then(|v| v.switch())
            .unwrap_or(false)
    }

    /// The share of the plain aimed view's turn that moves the picture through the player's
    /// sight equally far across the screen, with the weapon `aimed` of the way to the eye: a
    /// quarter through 4x. The focus narrows it further. `None`: nothing the player looks
    /// through magnifies (no lens and no mount does, or the picture is not the first person's).
    fn optic_turn_share(&self, aimed: f64) -> Option<f64> {
        if !self.first_person_view() || self.seat_camera_block().is_some() {
            return None;
        }
        let base = self.fov_y_deg();
        let magnifies = self.mounts_zoom() > 1.0
            || self
                .carried()
                .is_some_and(|carried| lens_magnifies(carried.lens.as_ref(), base));
        if !magnifies {
            return None;
        }
        let through = self.aimed_fov_deg(base, 0.0);
        let focused = turn_share(self.aimed_fov_deg(base, self.focus.amount()), through);
        // The hip's focus slows no mouse, so the sight's comes in as the weapon does.
        Some(turn_share(through, fov_deg(base, aimed)) * (1.0 + (focused - 1.0) * aimed))
    }

    /// The same share through the view of what the player carries (binoculars), and how far it
    /// is raised, 0 to 1. `None`: nothing is raised, or it magnifies nothing (a compass).
    fn raised_turn_share(&self) -> Option<(f64, f64)> {
        let raised = self.raised.amount().clamp(0.0, 1.0);
        let shown = self.first_person_view()
            && self.gm_camera().is_none()
            && self.seat_camera_block().is_none();
        let base = self.fov_y_deg();
        if raised == 0.0 || !shown || !self.raised.magnifies(base) {
            return None;
        }
        let share = turn_share(self.held_view_fov_deg(base), fov_deg(base, raised));
        Some((share, raised))
    }

    /// The same share at a seat whose own camera is the player's eyes and sees less than the
    /// plain aimed view (a gunner's sight). `None` anywhere else: a camera that looks on from
    /// behind or stands fixed is no picture the mouse aims in.
    fn seat_turn_share(&self) -> Option<f64> {
        if !self.first_person_view() || self.gm_camera().is_some() {
            return None;
        }
        // Either block keeps the player's rig: which of the two is drawn is the window's view.
        let block = self.seat_camera_block().filter(|block| {
            matches!(
                block.mode,
                CameraMode::FirstPerson | CameraMode::ThirdPerson
            )
        })?;
        let field = block.fov_deg(self.session().current_world().view.fov_y_deg, None);
        let plain = fov_deg(self.fov_y_deg(), 1.0);
        (field < plain).then(|| turn_share(field, plain))
    }

    /// The camera block of the seat the player sits in, which no aim and no raised view
    /// narrows.
    fn seat_camera_block(&self) -> Option<&WorldCamera> {
        let sim = self.session().live()?;
        sim.seat_of(sim.seated(self.player()?)?)?.1.camera.as_ref()
    }

    /// What is in flight and what just hit, for the renderer: a streak behind the head of each
    /// projectile (between its last two ticks, like the characters: a round's tracer in its
    /// colour from where it ignites to where it burnt out, nothing of a round without one, the
    /// warm streak of every other shot) and the marks on what was hit. The burst of a hit is the
    /// engine's ([`Game::particle_runs`]).
    pub fn effects(&self) -> Effects {
        let Some(sim) = self.session().live() else {
            return Effects::default();
        };
        let ahead = self.step.alpha() * DT;
        // The rounds of the mount its seat has leave the mount's muzzle, not that of what it
        // holds: they are drawn where they fly.
        let own = self
            .hidden_character()
            .filter(|id| sim.mount_at(*id).is_none());
        let mut tracers = Vec::new();
        let mut launches = Vec::new();
        let mut own_tracers = Vec::new();
        for p in sim.projectiles() {
            let Some(streak) = p.streak(ahead) else {
                continue;
            };
            let tracer = Tracer {
                from: streak.from,
                to: streak.to,
                age_s: streak.age_s,
                look: TracerLook::of_round(
                    streak.color,
                    streak.width_m,
                    streak.brightness_cd,
                    streak.min_width_px,
                ),
            };
            if own == Some(p.shooter) {
                own_tracers.push(OwnTracer {
                    tracer,
                    launch: p.muzzle,
                });
            } else {
                if sim.mount_at(p.shooter).is_none() {
                    launches.push(Launch {
                        tracer: tracers.len(),
                        shooter: p.shooter,
                        at: p.muzzle,
                    });
                }
                tracers.push(tracer);
            }
        }
        // Through the player's eyes its body is not drawn: neither are the marks on it, which
        // would hang before the eye.
        let unseen = self.hidden_character();
        // The marks where what they stay on is shown, between the two ticks as the bodies
        // are (`crate::pose::Poses`), so a hole rides a walking soldier as smoothly as the
        // soldier walks; a body no pose covers yet is where the world has it, as the
        // simulation says it stands; an entity that is no character (a crate) is where the
        // world has it.
        let tick = sim.tick();
        let alpha = self.step.alpha();
        let world = self.session().current_world();
        let shown = |id: EntityId| {
            if let Some(pose) = self.poses.at(id, alpha) {
                return Some(gamecraft_engine::Shown {
                    position: pose.position,
                    yaw_deg: pose.yaw_deg,
                    posture: Some(pose.posture),
                });
            }
            let posture = sim.posture(id).copied()?;
            let e = world.entity(id)?;
            Some(gamecraft_engine::Shown {
                position: e.position,
                yaw_deg: e.rotation_y_deg,
                posture: Some(posture),
            })
        };
        let marks = self
            .session()
            .impact_marks()
            .marks()
            .filter(|m| !unseen.is_some_and(|id| m.stays_on(id)))
            .filter_map(|m| {
                let placed =
                    m.in_world_shown(|id| world.entity(id), shown, |id| sim.seated_place(id))?;
                Some(gamecraft_render::marks::Mark::placed(
                    m.picture(placed, tick),
                ))
            })
            .collect();
        Effects {
            tracers,
            launches,
            own_tracers,
            marks,
        }
    }

    /// The world as shown: the running world (or the document) with every character between
    /// its last two ticks, the player turned as the mouse points. For display only. While
    /// nothing plays it starts from the world a picture shows
    /// ([`gamecraft_engine::Session::picture_world`]): a door that stands open is where its
    /// panel stands, as a running world will show it.
    pub fn display_world(&self) -> World {
        let mut world = self.session().picture_world().into_owned();
        self.poses.apply(&mut world, self.step.alpha());
        if self.session().is_playing()
            && let Some(e) = self.player().and_then(|id| world.entity_mut(id))
        {
            e.rotation_y_deg = self.controls.yaw_deg();
        }
        world
    }

    /// The entity the active camera keeps present in the rendered scene.
    pub fn camera_target(&self) -> Option<EntityId> {
        if self.gm_camera().is_some() {
            return self.player();
        }
        match self.world_scene_camera() {
            Some(settings) => settings
                .resolve_target(self.session().current_world())
                .map(|entity| entity.id),
            None => self.player(),
        }
    }

    /// The character not to draw: the player in first person (the camera is inside it), by
    /// the rule every picture follows ([`gamecraft_automation::hidden_body`]). Everybody is
    /// drawn in the game master's camera.
    pub fn hidden_character(&self) -> Option<EntityId> {
        if self.gm_camera().is_some() {
            return None;
        }
        gamecraft_automation::hidden_body(self.player(), self.first_person_view())
    }

    /// The height field of the world shown.
    pub fn heights(&self) -> Option<&HeightField> {
        self.session().current_heights()
    }

    /// Titles the window with the name of the bundled game it opened ([`Game::from_bundle`])
    /// instead of GameCraft and the world's name.
    pub fn titled(mut self, name: impl Into<String>) -> Game {
        self.title = Some(name.into());
        self
    }

    /// The animation clock for the picture: the simulation's time between its last two ticks,
    /// 0 when stopped.
    pub fn time_s(&self) -> f64 {
        self.session()
            .live()
            .map_or(0.0, |sim| sim.time_s() + self.step.alpha() * DT)
    }

    /// The posture the picture draws the character `id` in at this moment between two ticks
    /// ([`Poses::posture_at`]): what the window interpolates, not a tick's. `None` for a
    /// character it does not pose.
    pub fn shown_posture(&self, id: EntityId) -> Option<Posture> {
        self.poses.posture_at(id, self.step.alpha())
    }

    /// The runs of the effects for a frame and the clock to step them to: while the world
    /// plays, what the engine lists on the clock drawn with ([`Self::time_s`]), without what a
    /// hit on the player raises while the view is through its eyes; a document that is not played
    /// shows its standing emitters warm at time 0 (a steady plume in the editor, the same in
    /// every frame).
    pub fn particle_runs(&self) -> (Vec<gamecraft_engine::effects::EffectRun>, f64) {
        if self.session().is_playing() {
            let unseen = self.hidden_character();
            (self.session().effect_runs_without(unseen), self.time_s())
        } else {
            let world = self.session().current_world();
            (gamecraft_engine::effects::document_effects(world, 0.0), 0.0)
        }
    }

    /// The window's title: the bundled game's name ([`Game::titled`]), else GameCraft's and
    /// the world's, then the state, the game master's mode while it is on, and the newest
    /// message of its player.
    pub fn title(&self) -> String {
        let mut title = self
            .title
            .clone()
            .unwrap_or_else(|| format!("GameCraft: {}", self.session().current_world().name));
        if !self.session().is_playing() && !self.at_start_menu() && !self.beginning() {
            title.push_str(" (stopped; F6 starts)");
        } else if self.paused {
            title.push_str(" (paused)");
        }
        if let Some(mode) = self.gm_title() {
            title.push_str(" | ");
            title.push_str(mode);
        }
        if let Some(message) = self.notices.message() {
            title.push_str(" | ");
            title.push_str(message);
        }
        title
    }

    /// Serves this window's world to clients that join it (`net.host`), on `port` (0: any
    /// free port). The answer is `ws://HOST:PORT/`, the address they join at. The world plays
    /// for the seats from now on, whatever menu is open.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn serve(&mut self, port: u16) -> Result<String, String> {
        let answer = self.run_line(&json!({
            "id": 0,
            "method": "engine.execute",
            "params": {"command": "net.host", "params": {"port": port}}
        }))?;
        answer
            .get("url")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "net.host did not say where the world is served".to_string())
    }

    /// Joins, as a client, the server at `url` (`ws://HOST:PORT/`) that serves this world
    /// (`net.join`): the page's `?net=`, the native `--net`. Once the server gives the window
    /// a seat it plays that seat's character, in the server's world.
    pub fn join(&mut self, url: &str) -> Result<(), String> {
        self.run_line(&json!({
            "id": 0,
            "method": "engine.execute",
            "params": {"command": "net.join", "params": {"url": url}}
        }))
        .map(|_| ())
    }

    /// Joins as [`Game::join`] does, and names the session as the one to return to when the
    /// server lets this window's seat go (`?net=`): it comes back with its token, at most
    /// `MAX_RETURNS` times in a row.
    pub fn join_returning(&mut self, url: &str) -> Result<(), String> {
        // The document `net.join` promises the fingerprint of, and starts from: the one being
        // edited, not the world the simulation shows.
        *self.net.returning.borrow_mut() = Some(crate::game::net::ReturnTo::new(
            url,
            self.session().document(),
        ));
        self.join(url)
    }

    /// Leaves the network session (`net.leave`): a server stops serving, a client closes its
    /// connection, and the window's own world plays here again.
    pub fn leave(&mut self) -> Result<(), String> {
        self.run_line(&json!({
            "id": 0,
            "method": "engine.execute",
            "params": {"command": "net.leave", "params": {}}
        }))
        .map(|_| ())
    }

    /// One command of the control protocol on the session, as a line of stdin or of the
    /// control socket runs it: the answer's `result`, or its `error`.
    fn run_line(&mut self, line: &Value) -> Result<Value, String> {
        let reply = self
            .control(&line.to_string())
            .unwrap_or_else(|| Value::Null.to_string());
        let reply: Value = serde_json::from_str(&reply)
            .map_err(|e| format!("the reply to {} is not JSON: {e}", line["method"]))?;
        if reply.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(reply.get("result").cloned().unwrap_or(Value::Null))
        } else {
            Err(reply
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("the command did not run")
                .to_string())
        }
    }

    /// The game's name as the loading screen shows it: the bundled game's, else the world's.
    pub fn game_name(&self) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| self.session().current_world().name.clone())
    }

    /// The world's files for the view given so far and still being read, counted in the
    /// reader's jobs: the loading screen's `files` stage ([`crate::loading`]). The browser
    /// is handed the files its world names; these are those it came to name since
    /// ([`crate::late`]).
    pub fn assets_progress(&self) -> (u64, u64) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.reader.progress()
        }
        #[cfg(target_arch = "wasm32")]
        self.late
            .as_ref()
            .map_or((0, 0), crate::late::LateFiles::progress)
    }

    /// Where a join of a session stands, for the loading screen ([`crate::loading`]).
    pub fn joining(&self) -> Option<crate::loading::Joining> {
        self.net.joining()
    }

    /// What the page shows of the network session (`window.__gcNet`, for a test or a tool
    /// that reads the page): the window's role, the character it plays and where, and the
    /// tick. `Null` in no session.
    pub fn net_brief(&self) -> Value {
        let Some(role) = self.net_role() else {
            return Value::Null;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let url = self.served_url();
        #[cfg(target_arch = "wasm32")]
        let url: Option<String> = None;
        json!({
            "role": role,
            "url": url,
            "joined": self.own.is_some(),
            "character": self.player().map(|id| id.0),
            "position": self
                .player()
                .and_then(|id| self.session().current_world().entity(id))
                .map(|entity| entity.position),
            // In a session the prediction's tick, in the server's tick numbers.
            "tick": self.net.predicted_tick_or(self.session()),
            // The plan the window follows, when it follows one (`?plan=`, `--plan`).
            "plan": self.plan_state(),
            // A peer's session at a relay: the connection's state and what the engine's
            // session knows, the tick it holds at, and the hash of the tick it stands on
            // (`?relay=`, `Game::join_peers`).
            "peer": self.peer_brief(),
            // The script the window follows, when it follows one (`?script=`).
            "script": self.script_state(),
            // What the link and the prediction counted (`Game::link_brief`).
            "link": self.link_brief(),
        })
    }

    /// What the page and a test show of the window's session of peers ([`Game::join_peers`]):
    /// `Null` when the window is no peer; else the connection's state (`NetBackend::state`:
    /// phase, seat, tick, confirmed tick, rollbacks, the links) with `holding`, whether it
    /// stands at the tick it holds at, and `hash`, the state hash of that tick (with the input
    /// delay's zeros, as every peer computes it): `Null` while the window does not hold, since
    /// the hash walks every entity and only a held tick's is asked for.
    fn peer_brief(&self) -> Value {
        let mut brief = match self.net.peer_brief(self.session()) {
            Some(brief) => brief,
            None => return Value::Null,
        };
        let holding = self
            .hold
            .is_some_and(|tick| self.session().live().is_some_and(|sim| sim.tick() >= tick));
        let hash = holding
            .then(|| {
                self.session()
                    .live()
                    .map(|sim| format!("{:016x}", sim.state_hash()))
            })
            .flatten();
        if let Some(brief) = brief.as_object_mut() {
            brief.insert("holding".into(), json!(holding));
            brief.insert("hash".into(), json!(hash));
        }
        brief
    }

    /// The lines to print since the last call: the messages of its player, objective changes,
    /// errors.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.told)
    }

    /// Tells what is wrong with the session of peers, in the sentence the engine gives
    /// (`Rollback::warning`: this peer is behind and catches up without input, a peer's
    /// repeats were rolled back, this peer waits by the pace), once each time it starts, and
    /// nothing while it goes on: the counts are in `net.state` and the page's `peer` readout.
    /// What was told is the session's own (`Net::peer_warning_told`): a session that ends
    /// with its warning on (`net.leave`, a failure) leaves nothing to the next one, whose
    /// first warning is told.
    fn tell_peer_warning(&mut self) {
        let said = self
            .session()
            .rollback()
            .and_then(|rollback| rollback.warning());
        match said {
            Some(said) if !self.net.peer_warning_told.get() => {
                self.tell_peer(said);
                self.net.peer_warning_told.set(true);
            }
            Some(_) => {}
            None => self.net.peer_warning_told.set(false),
        }
    }

    /// The lines the session of peers said since the last call (a handshake that went on, a
    /// peer that came or went, a refusal with its reason, a connection that ended): what the
    /// page shows beside the canvas, as the server's replies are ([`Game::take_net_lines`]).
    pub fn take_peer_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.peer_lines)
    }

    /// Says a line of the session of peers: printed as a notice, and kept for the page.
    pub(super) fn tell_peer(&mut self, line: String) {
        self.peer_lines.push(line.clone());
        self.told.push(line);
    }

    /// Keeps what the hits of a `sim.step` answer (its `hit` events) struck, for the sound of
    /// their impacts ([`Game::struck_material`]), and forgets those older than
    /// [`HIT_KEPT_S`]: those of a character's body, or a zone, and of the contacts of rigid
    /// bodies (`impulse_ns`).
    fn note_hits(&mut self, answer: &Value) {
        let now = self
            .session()
            .live()
            .map_or(0.0, gamecraft_sim::Sim::time_s);
        let vec3 = |v: Option<&Value>| -> Option<[f64; 3]> {
            let list = v?.as_array()?;
            let mut it = list.iter().map(Value::as_f64);
            let out = [it.next()??, it.next()??, it.next()??];
            it.next().is_none().then_some(out)
        };
        let events = answer.get("events").and_then(Value::as_array);
        // What is kept, decided with the world before anything of the window is changed.
        let world = self.session().current_world();
        let on_a_body = |e: &Value| {
            let zone = e.get("zone").is_some_and(|z| !z.is_null());
            let character = e
                .get("target")
                .and_then(Value::as_u64)
                .and_then(|id| world.entity(gamecraft_world::EntityId(id)))
                .is_some_and(|hit| hit.character().is_some());
            zone || character
        };
        let kept: Vec<([f64; 3], Option<String>)> = events
            .into_iter()
            .flatten()
            .filter(|e| e.get("event").and_then(Value::as_str) == Some("hit"))
            .filter(|e| e.get("impulse_ns").is_some() || on_a_body(e))
            .filter_map(|e| {
                let point = vec3(e.get("point"))?;
                let material = e
                    .get("material")
                    .and_then(Value::as_str)
                    .filter(|m| !m.trim().is_empty())
                    .map(str::to_owned);
                Some((point, material))
            })
            .collect();
        for (point, material) in kept {
            self.hit_materials.push((point, material, now));
        }
        self.hit_materials
            .retain(|&(_, _, at)| now - at < HIT_KEPT_S);
    }

    /// Hands out the shots of the ticks stepped since the last call, in order.
    pub fn take_shots(&mut self) -> Vec<WeaponShot> {
        std::mem::take(&mut self.shots)
    }

    /// Keeps what the launchers did in the steps since the last call, for the renderer and
    /// for the sound: the engine's own notes of the steps
    /// ([`gamecraft_engine::Session::take_shots`]), read as a host without a window reads them
    /// for a picture ([`ShotState::of`]), so the window and a picture play the same shot with
    /// the same clip fitted to the same numbers. A reload is not among them: it is played from
    /// the simulation's state of it, frame by frame ([`Game::reloads`]), not started by the
    /// shot that began it. Each shot is told once, in order; the player's own fire is kept a
    /// second for the sound.
    fn note_shots(&mut self) {
        let now = self
            .session()
            .live()
            .map_or(0.0, gamecraft_sim::Sim::time_s);
        let stepped = self.session_mut().take_shots();
        let states: Vec<(ShotState, Option<String>)> =
            self.session().live().map_or_else(Vec::new, |sim| {
                stepped
                    .iter()
                    .flat_map(|told| {
                        ShotState::of(told, |id| sim.launcher_of(id))
                            .into_iter()
                            .map(move |state| (state, told.round.clone()))
                    })
                    .collect()
            });
        for (state, round) in states {
            let kind = match state.shot {
                ShotKind::Fire => Shot::Fire,
                ShotKind::Dry => Shot::Dry,
                ShotKind::Selector(mode) => Shot::Selector(mode),
            };
            let shot = WeaponShot {
                entity: state.entity,
                kind,
                at_s: state.at_s,
                point: state.point,
                cycle: state.cycle.map(|c| Cycle {
                    rate_s: c.rate_s,
                    reload_s: c.reload_s,
                }),
                round,
                mount: state.mount,
            };
            if shot.kind == Shot::Fire {
                self.own_shots.push(shot.clone());
            }
            self.shots.push(shot);
        }
        // At most a second of shots wait for the sound.
        self.own_shots.retain(|s| now - s.at_s < 1.0);
    }

    /// The view every start begins in, the one asked for else the document's, and the camera
    /// on the player: at Play ([`Game::start`]) and already under the start menu, so the
    /// world is shown as it will be played while nothing plays. The game master's mode is
    /// not touched here: [`Game::reset_presentation`] starts it again after a start.
    fn starting_view(&mut self) {
        // Every start begins in the starting view: the one asked for, else the document's.
        self.view = self
            .asked_view()
            .unwrap_or(self.host.session().current_world().view.start);
        self.camera_on_player();
    }

    /// The window's camera on the player under the world's camera rule.
    fn camera_on_player(&mut self) {
        self.camera_mode = None;
        if self.session().current_world().view.camera.is_some() {
            self.honour_the_view_rule();
        }
        self.seek_player();
    }

    /// Rebuilds the window's transient presentation after a start, restart or quick load.
    fn reset_presentation(&mut self) {
        // Every start begins in the starting view: the one asked for, else the document's.
        self.view = self
            .asked_view()
            .unwrap_or(self.host.session().current_world().view.start);
        // The game master's mode plays again, and the rule is honoured as it stands.
        self.gm_restart();
        self.camera_on_player();
    }

    /// Starts the simulation and puts the controls, the step and the poses at its start; why
    /// it did not start, which is told as well.
    fn start(&mut self) -> Option<String> {
        let clock = Instant::now();
        let failed = self
            .session_mut()
            .run("sim.start", &json!({}))
            .err()
            .map(|e| e.to_string());
        if let Some(why) = &failed {
            self.error(why.clone());
        }
        self.start.sim_start_ms = clock.elapsed().as_secs_f64() * 1000.0;
        self.started();
        failed
    }

    /// The controls, the step and the poses at the start of the simulation, which was just
    /// made.
    fn started(&mut self) {
        self.reset_presentation();
        // A new game has no reader for the old one's map: it closes here, as a key or the
        // reader going down closes it (`game/map.rs`, the one close).
        if self.map_open() {
            self.map_close();
        }
        let yaw = self
            .player()
            .and_then(|id| self.session().current_world().entity(id))
            .map_or(0.0, |e| e.rotation_y_deg);
        self.controls.release_all();
        self.controls.face(yaw);
        self.step.reset();
        self.aim = Aim::HIP;
        self.sway.reset();
        self.lag_deg = [0.0; 2];
        self.aiming_asked = None;
        self.focus = Focusing::NONE;
        self.focusing_asked = None;
        self.obstruction.reset();
        self.obstructed = false;
        self.lower = Aim::HIP;
        self.lowering_asked = None;
        self.raise_asked = None;
        self.raised.reset();
        let ids = self.character_ids();
        let postures = postures(self.host.session().live());
        self.poses = Poses::new(self.host.session().current_world(), ids, &postures);
        self.paused = false;
        self.notices.clear();
        self.noticed = false;
        self.hit_materials.clear();
        self.shots.clear();
        self.own_shots.clear();
        self.audio.hdr_mut().reset();
        // A character's first input starts from standing still facing its rotation: that is
        // what the controls ask for now, so nothing is sent until they change (and an agent's
        // input is not overwritten meanwhile).
        self.sent = self.player().map(|id| (id, self.controls.record()));
    }

    /// Ends the simulation a button of the start menu started for its command, which was then
    /// refused (`game/menu.rs`, `menu_act`; 2026-12-20): no tick was stepped,
    /// so the window is as it was before the press, the start menu over a world that waits.
    /// Before, the world played on behind the screen, and the round began alone two seconds
    /// later, when the start menu's condition ended.
    fn unstart(&mut self) {
        if let Err(e) = self.session_mut().run("sim.stop", &json!({})) {
            self.error(e.to_string());
        }
        self.poses = Poses::default();
        self.step.reset();
        self.sent = None;
    }

    /// Stores the controls' record for the player when it differs from the last one sent
    /// (standing still while the game master's camera is up: the keys fly it then), or when
    /// a press the simulation spends was made again since the last tick.
    fn send_input(&mut self) {
        self.driving_sync();
        let Some(player) = self.player() else {
            return;
        };
        // A peer's script gives the tick its records, and then the keys are not read
        // (`Game::follow_script`); the tick the record is for is the one about to step.
        if let Some(records) = self.script_input() {
            for input in records {
                self.store_scripted(input);
            }
            return;
        }
        let Some((record, raise)) = self.player_input(player) else {
            return;
        };
        self.store_input(player, record, raise);
    }

    /// Stores a record of the script: the parameters of `sim.input` as the script holds them,
    /// for the character the window plays when the record names none (a peer's script is the
    /// records of its own character; one that names another entity plays it, as a peer that
    /// plays several may).
    fn store_scripted(&mut self, mut input: Value) {
        let next = self
            .session()
            .live()
            .map_or(0, |sim| sim.tick())
            .saturating_add(1);
        if let Some(player) = self.player()
            && let Some(record) = input.as_object_mut()
            && !record.contains_key("entity")
        {
            record.insert("entity".into(), json!(player.0));
        }
        if let Err(e) = self.host.session_mut().run("sim.input", &input) {
            self.error(format!("the script's record for tick {next}: {e}"));
        }
        // What was sent is the script's, not the keys': the keys' record is sent again whole
        // once they are read.
        self.sent = None;
    }

    /// Stores the player's record in the simulation, and forgets the press of `raise_held`
    /// it took. A window that joined a server sends the same record to the server instead
    /// (`game/net.rs`).
    fn store_input(&mut self, player: EntityId, record: InputRecord, raise: bool) {
        match record.send(self.host.session_mut(), player) {
            Ok(_) => {
                self.sent = Some((player, record));
                if raise {
                    self.raise_asked = None;
                }
            }
            Err(e) => self.error(e),
        }
    }

    /// The input record for `player` this frame, from the controls, as the window would
    /// store it in the simulation: `None` when it is the one sent before (a press the
    /// simulation spends on its tick is sent again). With it, whether it takes the press of
    /// `raise_held`.
    fn player_input(&mut self, player: EntityId) -> Option<(InputRecord, bool)> {
        // A camera that takes no look: the window does not own the facing, for it cannot turn
        // it. Its record carries the facing the simulation keeps the character at, so nothing
        // it sends turns the character back (`docs/design/camera.md`, *Look*); the record
        // sent before is brought in line, so this alone stores nothing (a held `face` a
        // script gave stands until the player's own input replaces it, as ever).
        if self.controls.look_taken() == CameraLook::None
            && let Some(yaw_deg) = self
                .player()
                .and_then(|id| self.poses.at(id, self.step.alpha()))
                .map(|pose| pose.yaw_deg)
        {
            self.controls.face(yaw_deg);
            if let Some((id, sent)) = self.sent.as_mut()
                && *id == player
            {
                sent.yaw_deg = self.controls.yaw_deg();
            }
        }
        if let Some(stance) = self.host.session().live().map(|sim| {
            sim.input(player)
                .map(|input| input.stance)
                .unwrap_or_else(|| {
                    sim.body(player)
                        .map_or(Default::default(), |body| body.posture.stance())
                })
        }) {
            self.controls.sync_stance(stance);
        }
        let mut record = self.gm_record().unwrap_or_else(|| self.controls.record());
        // Against a solid the character does not aim, whatever the button: an input the
        // player could give anyway, and the only thing the simulation hears of the weapon's
        // obstruction.
        if self.obstructed {
            record.aiming = false;
        }
        // Through a raised view the character walks and neither fires nor aims: an input the
        // player could give anyway, as for the obstruction (`game/held_view.rs`).
        if self.raised.asked() {
            record.fire = false;
            record.aiming = false;
            record.run = false;
        }
        // Over the map screen the character walks and neither fires, nor aims, nor runs (the
        // mouse is on the sheet); a marker being typed, it stands still (`game/map.rs`).
        if self.map_open() {
            record.fire = false;
            record.aiming = false;
            record.run = false;
        }
        // A press of `raise_held` with a weapon in the hands: the simulation's toggle.
        let raise = self.raise_asked == Some(player);
        if raise {
            record.extra.insert("raise_held", Value::Bool(true));
        }
        if self.map_typing() {
            record = InputRecord::parked(self.controls.yaw_deg(), self.controls.driving());
        }
        // Over the inventory screen or a menu the character stands still and does not fire;
        // the simulation runs on (`game/inventory.rs`, `game/menu.rs`).
        if self.inventory_open() || self.menu_open() {
            record = InputRecord::parked(self.controls.yaw_deg(), self.controls.driving());
        }
        // A press a menu button asked for (a Rematch): in this one record, as a tap of the
        // action's key is; the next record turns it off.
        if self
            .press_asked
            .as_ref()
            .is_some_and(|(who, _)| *who == player)
            && let Some((_, action)) = self.press_asked.take()
        {
            record.actions.insert(action, Value::Bool(true));
        }
        // A press the simulation spends on its tick (a vault, the fire mode, the lamp) is sent
        // again when its button was pressed again since the last tick, though the record is
        // the same: the simulation let the press it had go, and the last record sent still
        // says it.
        let pressed_again = SPENT_PRESSES.iter().any(|id| {
            record.extra.get(*id) == Some(&Value::Bool(true))
                && self.controls.pressed_since_tick(id)
        }) || record
            .weapon
            .is_some_and(|ask| self.controls.pressed_since_tick(ask.action()));
        if !pressed_again
            && self
                .sent
                .as_ref()
                .is_some_and(|(id, sent)| *id == player && *sent == record)
        {
            return None;
        }
        Some((record, raise))
    }

    /// Whether the player sits in a driver's seat, and keeping the controls and the host's map
    /// in step with it (`docs/design/controls.md`, *Driving*): the driving mode's layer goes
    /// into the map when it does and comes out when it does not, and while it drives the body's
    /// facing is the seat's (the pose the simulation keeps the character at), so the mouse
    /// turns the head apart from it.
    fn driving_sync(&mut self) {
        let seated = self.player().is_some_and(|id| self.sits(id));
        let driving = seated && self.player().is_some_and(|id| self.drives(id));
        // The driving mode's layer goes in while the player sits in any seat, a passenger's
        // too: R and T change seats from there, and the pedals mean nothing while the
        // character does not drive.
        if seated != self.seated {
            self.seated = seated;
            install_driving(self.host.controls_mut(), seated);
            self.controls.set_seated(seated);
            self.refresh_controls();
        }
        if driving != self.driving {
            self.driving = driving;
            let facing = self
                .player()
                .and_then(|id| self.poses.at(id, self.step.alpha()))
                .map_or(self.controls.yaw_deg(), |pose| pose.yaw_deg);
            self.controls.set_driving(driving, facing);
            self.refresh_controls();
        }
        if driving
            && let Some(pose) = self
                .player()
                .and_then(|id| self.poses.at(id, self.step.alpha()))
        {
            self.controls.face(pose.yaw_deg);
        }
        // Whether the player serves a ring mount, and the controls in step with it when it
        // starts to (`docs/design/physics.md`, *A ring mount*): the mouse looks where the
        // mount's bore points at that moment, so the ring does not slew to wherever the view
        // looked before. While it serves it, the view rides the cradle (`Game::rig_for`).
        let mounted = self.player().and_then(|id| self.serves(id));
        if mounted != self.mounted {
            self.mounted = mounted;
            if let Some([yaw_deg, pitch_deg]) = self.mount_bore() {
                self.controls.face_towards(yaw_deg, pitch_deg);
            }
        }
    }

    /// The ring mount the character `id` serves: its vehicle and the place of its seat.
    fn serves(&self, id: EntityId) -> Option<(EntityId, usize)> {
        let at = self.session().live()?.mount_at(id)?;
        Some((at.vehicle, at.seat))
    }

    /// Where the bore of the mount the player serves points, in the world: its yaw and pitch,
    /// degrees. `None` on foot or in a seat without a mount.
    fn mount_bore(&self) -> Option<[f64; 2]> {
        let aim = self.session().live()?.mount_aim_of(self.player()?)?;
        Some([aim.yaw_deg, aim.pitch_deg])
    }

    /// Whether `id` sits in a seat of the running world, a driver's or not.
    fn sits(&self, id: EntityId) -> bool {
        self.host
            .session()
            .live()
            .is_some_and(|sim| sim.seated(id).is_some())
    }

    /// Whether `id` sits in a driver's seat of the running world.
    fn drives(&self, id: EntityId) -> bool {
        self.host.session().live().is_some_and(|sim| {
            sim.seated(id).is_some_and(|seated| {
                sim.seat_of(seated)
                    .is_some_and(|(_, seat)| seat.is_driver())
            })
        })
    }

    /// Reads the messages showing and the objectives for new things to tell: only the messages
    /// addressed to the player ([`crate::notices::shown_to`]) are told, the others stay in the
    /// journal and in `gm.overview`. The messages are those `sim.state` answers
    /// ([`gamecraft_engine::Session::messages_showing`]); until 2026-12-25 the whole of
    /// `sim.state` was run for them at every frame, every vehicle and body of it made as JSON
    /// and thrown away.
    fn read_notices(&mut self) {
        // A joined window is told what the server sent its seat (`game/net.rs`).
        if self.net.joined() {
            self.read_net_notices();
            return;
        }
        let state = json!({"messages": self.session().messages_showing(None)});
        let objectives = self.session().current_world().objectives.clone();
        let texts = self.host.session().texts();
        let lines = self
            .notices
            .update(&state, &objectives, self.player(), &texts);
        self.told.extend(lines);
        self.noticed = true;
    }

    /// Tells an error once (until another one comes).
    fn error(&mut self, e: String) {
        if self.last_error.as_ref() != Some(&e) {
            self.told.push(format!("Error: {e}"));
            self.last_error = Some(e);
        }
    }
}
