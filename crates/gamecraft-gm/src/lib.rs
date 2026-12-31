//! The game master's mode of the window (layer L4): an extension a game turns on with the
//! world's rule `view.game_master` (`docs/architecture.md`, *Extensions*; `docs/decisions.md`,
//! 2026-11-30). It is the window's mode *around* the game master's commands of M2: no rule of
//! the simulation lives here. Everything it does is the command an agent would send
//! (`gm.order`, `prefab.spawn`, `entity.remove_many`, `sim.release`), so the journal records
//! and replays it (`docs/guide/game-master.md`).
//!
//! What the crate holds:
//!
//! - [`Gm`], the mode's state ([`State`]): off, playing, the free camera, or a character taken
//!   over. The window feeds it [`Event`]s (keys through the controls' map, the mouse, frame
//!   time) and acts on the [`Effect`]s it answers (follow a character, give it back, resume).
//!   The window's own code stays a thin hook: route the input to the crate while the mode is
//!   active, and draw what it asks.
//! - [`FreeCamera`]: the flight over the map.
//! - [`pick`]: the ray of a click, what it meets, the ground under it, the box of a drag.
//! - [`orders`], [`spawn`]: the parameters of the commands the clicks send.
//! - [`controls`]: the mode's actions and the layer that binds them while the mode is on.
//! - [`hud`]: the text of the mode for the window's title, the console and the page's corner.
//! - [`screen`]: the game master's screen, the strips, the chips, the journal line and the
//!   left panels, laid out as data the renderer paints (`docs/design/game-master-ui.md`).
//! - [`badges`]: the badges over the characters in view and their lines
//!   (`gamecraft_render::overlay`), laid out in pixels and hit-tested by the mode.
//! - [`order_bar`]: orders by mouse: the order bar on a held right button and the preview of
//!   what an order would do (`query.plan`).
//! - [`cursor_card`]: the one panel that follows the pointer: the ghost's while a prefab is
//!   placed, else what the pointer rests on and the refusals of the preview.
//!
//! All of it is display and interaction: nothing here is in a state hash.

mod attributes;
mod badges;
mod camera;
mod catalog;
mod controls;
mod cursor_card;
mod direct;
mod hud;
mod order_bar;
mod orders;
mod panels;
mod pick;
mod place;
mod screen;
mod select;
mod sides;
mod spawn;
mod waypoints;
mod world_panel;

pub use attributes::{Act, Row};
pub use badges::{
    ANCHOR_ABOVE_M, BAND_EDGE_M, CAPS_OVER_PLATE, MAX_BADGES, MAX_GROUP_STEPS, MAX_NAMED_LINES,
    MAX_SCAN, MAX_STEPS, MIN_PX, PLATE_FAR_SHARE, PLATE_NEAR_SHARE, SCAN_S,
};
pub use camera::FreeCamera;
pub use catalog::Kind;
pub use controls::{Command, KeyCaps, MODE, actions, install, layer};
pub use cursor_card::MAX_NAMED_REFUSALS;
pub use direct::Panel;
pub use hud::Hud;
pub use order_bar::{
    ORDER_BAR_S, Order, PREVIEW_ASKS_PER_S, PREVIEW_MAX, PREVIEW_MOVE_M, PREVIEW_REST_S, Slot,
};
pub use orders::Formation;
pub use pick::{Picked, Ray, Volume, ground, in_box, pick, pixel, ray};
pub use place::{Arrange, Blocked, Edit, Pose, TURN_FINE_DEG};
pub use screen::{JOURNAL_S, JournalLine, KEEP_CLEAR, MIN_CAPS_PX, journal_sentence, keep_clear};
pub use select::{MAX_SELECTED, Selection};
pub use spawn::Prefab;
pub use waypoints::{Chain, Group, Stop};

use gamecraft_engine::Session;
use gamecraft_engine::controls::{Input, Seen};
use gamecraft_math::{DVec3, Portable, wrap_deg, yaw_forward};
use gamecraft_project::locale::Translate;
use gamecraft_render::panel::PanelFrame;
use gamecraft_render::{Camera, Tracer};
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A press and a release less than this apart, in pixels, is a click; further apart, a drag.
pub const CLICK_SLOP_PX: f64 = 5.0;
/// Two presses of the left button less than this apart, seconds, on the same spot: a
/// double-click, which zooms to what is under the cursor.
pub const DOUBLE_CLICK_S: f64 = 0.35;
/// How far a double-click leaves the camera from what it zooms to: this many times its reach,
/// at least [`ZOOM_MIN_M`].
pub const ZOOM_SHARE: f64 = 4.0;
/// The nearest a zoom-to comes to anything, metres.
pub const ZOOM_MIN_M: f64 = 6.0;
/// How far a double-click on the ground leaves the camera from the point, metres.
pub const ZOOM_GROUND_M: f64 = 12.0;
/// Most points of a patrol route placed with the mouse.
pub const MAX_PATROL_POINTS: usize = 32;
/// How often the panel reads `gm.overview` again while something is selected, seconds.
pub const PANEL_REFRESH_S: f64 = 1.0;
/// Most selected entities the panel describes (the rest are counted).
pub const MAX_PANEL_ROWS: usize = 8;
/// Most selected entities a ring is drawn around (the rest are counted).
pub const MAX_MARKERS: usize = 100;
/// Segments of a ring the renderer's overlay lines draw.
const RING_SEGMENTS: u32 = 16;
/// How far a ring is lifted off what it rings, metres.
const RING_LIFT_M: f64 = 0.06;
/// Room a ring has around what it rings, metres.
const RING_PAD_M: f64 = 0.25;
/// The ring of a patrol point, metres.
const POINT_RING_M: f64 = 0.6;
/// Most characters a selection line of the panel names.
const MAX_NAMED: usize = 6;

/// What a frame brings: its length and the axes of the flight as held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    /// Seconds since the last frame.
    pub dt_s: f64,
    /// Along the heading, -1 (back) to 1 (forward).
    pub forward: f64,
    /// Across the heading, -1 (left) to 1 (right).
    pub right: f64,
    /// -1 (down) to 1 (up).
    pub up: f64,
    /// `run` held: faster.
    pub fast: bool,
}

/// Where the mode is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The world does not turn the game master on: no key of the mode is bound, nothing shows.
    Off,
    /// The mode is on and the window plays its own character, as without the mode.
    Playing,
    /// The free camera is over the map: the mouse selects and orders, the keys place.
    Camera,
    /// The mode plays the character `id` it took over, from its eyes or behind it.
    TakenOver(EntityId),
}

impl State {
    /// Whether the free camera is up, with the pointer free to click the world.
    pub fn is_camera(self) -> bool {
        self == State::Camera
    }

    /// Whether the mode is on at all.
    pub fn is_on(self) -> bool {
        self != State::Off
    }
}

/// What the window tells the mode. Device buttons come raw ([`Event::Button`]): the mode keeps
/// track of Shift itself, and of its own mouse buttons; its keys come as [`Event::Command`]
/// through the controls' map, so a game and a player rebind them.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A frame: its time and the flight's axes as held.
    Frame(Flight),
    /// A device button went down or up: a key, a mouse button, a pad button.
    Button(Input, bool),
    /// The cursor is at (`x`, `y`) pixels from the window's top-left corner, in a window of
    /// `width` by `height` pixels.
    Cursor {
        /// Pixels from the left.
        x: f64,
        /// Pixels from the top.
        y: f64,
        /// The window's width, pixels.
        width: f64,
        /// The window's height, pixels.
        height: f64,
    },
    /// The mouse moved by (`dx`, `dy`) pixels while the pointer is locked (on the platform
    /// that locks it for the mode's look).
    Motion(f64, f64),
    /// One notch of the wheel: up or down.
    Wheel(bool),
    /// Characters typed (the search of the list).
    Text(String),
    /// One of the mode's actions fired.
    Command(Command),
}

/// What the mode asks of the window, as answers to its events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Play the character from now on: the window follows and drives it, as it does its own.
    TakeOver(EntityId),
    /// The mode let go of the character (it ran `sim.release`): the window stops following it.
    Released(EntityId),
    /// Back to the window's own character and camera: the mode let the camera go.
    Resume,
}

/// What an event is handled with: the session the mode sends commands to, and the window's
/// camera as it is now (where the free camera starts from).
pub struct Ctx<'a> {
    /// The session of the window.
    pub session: &'a mut Session,
    /// The window's camera when the event came.
    pub view: Camera,
}

/// A button held down at a point of the window, until it is let go: a click or a drag.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    /// Which button.
    button: Input,
    /// Where it went down, pixels.
    from: [f64; 2],
}

/// The prefab list as the mode shows it.
#[derive(Clone, Debug, PartialEq)]
struct Listing {
    /// The prefabs shown, as indexes into the list, in its order.
    shown: Vec<usize>,
    /// The search, typed.
    query: String,
    /// Which shown line is chosen.
    highlight: usize,
}

/// A prefab chosen, waiting for a click on the ground.
#[derive(Clone, Debug, PartialEq)]
struct Ghost {
    /// The prefab, as an index into the list.
    prefab: usize,
    /// How far it is turned, degrees.
    yaw_deg: f64,
    /// Where it is drawn, under the cursor: the ground point as of the cursor's last move or
    /// the last frame, whichever came last ([`Gm::ghost_follows_cursor`]); `None` while the
    /// cursor is over the sky. The click places the prefab where the ground is under the
    /// cursor then, not here.
    at: Option<DVec3>,
    /// Why it cannot stand where it was `asked`; `None` where it can.
    blocked: Option<Blocked>,
    /// Where it was and how it was turned, degrees, when the engine was last asked whether it
    /// can stand there ([`Gm::ghost_asks`]).
    asked: Option<(DVec3, f64)>,
    /// The list it was chosen from: the catalog stays open beside the ghost, and a click on
    /// another row takes that prefab instead.
    listing: Listing,
}

/// The placing of a prefab: the list is open, or one is chosen and its ghost follows the cursor.
#[derive(Clone, Debug, PartialEq)]
enum Placing {
    Listing(Listing),
    Ghost(Ghost),
}

/// The mode's state, fed by the window.
#[derive(Clone, Debug)]
pub struct Gm {
    state: State,
    camera: FreeCamera,
    selection: Selection,
    formation: Formation,
    /// The patrol route being placed: the points so far, on the ground.
    patrol: Option<Vec<DVec3>>,
    placing: Option<Placing>,
    prefabs: Vec<Prefab>,
    pointer: Option<[f64; 2]>,
    size: [f64; 2],
    shift_left: bool,
    shift_right: bool,
    right: bool,
    drag: Option<Drag>,
    /// How far the mouse moved since the button went down, pixels.
    moved_px: f64,
    /// The press before this one: where and when, for a double-click.
    last_press: Option<([f64; 2], f64)>,
    /// The second press of a double-click went down and is not up yet: the camera zooms then.
    zoom_at: Option<[f64; 2]>,
    clock_s: f64,
    /// When the event being handled happened, since the last frame ([`Gm::happened`]).
    seen: Seen,
    hud: Hud,
    told: Vec<String>,
    /// The `gm.overview` rows of the selection, by id, as last read.
    panel: BTreeMap<EntityId, Value>,
    panel_at_s: Option<f64>,
    /// What was told of the HUD (its title and its selection line), so it is told again only
    /// when the mode or the selection changes: health and orders change by themselves.
    told_hud: Option<(String, String)>,
    /// Steering: the waypoints, the groups and the panels of rows ([`direct`]).
    direct: direct::Direct,
    /// The badges over the characters in view ([`badges`]).
    badges: badges::Badges,
    /// The character the window plays, for the side the sides panel lists first (the player's,
    /// as the badges colour it first); told by the window with [`Gm::set_player`].
    side_player: Option<EntityId>,
    /// Arranging: the drag of the selection, and the mode's own edits to take back.
    arrange: Arrange,
    /// The screen: its key caps, its journal line, the keys panel ([`screen`]).
    screen: screen::Screen,
    /// The right button held on the ground: the order bar's hold ([`order_bar`]).
    hold: Option<order_bar::Hold>,
    /// How long the right button is held before the order bar springs, seconds: the mode's
    /// own [`ORDER_BAR_S`], or the controls' hold as the host binds it ([`Gm::set_hold_s`]).
    hold_s: f64,
    /// Where the cursor came to rest last, and when: the preview's cue.
    rest: Option<([f64; 2], f64)>,
    /// The preview as last asked (`query.plan`), while the cursor rests or the bar is open.
    preview: Option<order_bar::Preview>,
    /// How many asks the preview made.
    preview_asked: u64,
}

/// A pixel position as the mode takes it: both finite, else `None`.
fn clean_point(x: f64, y: f64) -> Option<[f64; 2]> {
    (x.is_finite() && y.is_finite()).then_some([x, y])
}

/// A window size as the mode takes it: both finite and above 0, else `None`.
fn clean_size(width: f64, height: f64) -> Option<[f64; 2]> {
    (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
        .then_some([width, height])
}

/// The distance between two points of the window, pixels.
fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    let ([ax, ay], [bx, by]) = (a, b);
    let (dx, dy) = (ax - bx, ay - by);
    (dx * dx + dy * dy).sqrt()
}

/// A ring of overlay lines around `centre`, `radius` wide.
fn ring(centre: DVec3, radius: f64, out: &mut Vec<Tracer>) {
    if !(centre.is_finite() && radius.is_finite() && radius > 0.0) {
        return;
    }
    let point = |k: u32| {
        let angle = 2.0 * core::f64::consts::PI * f64::from(k) / f64::from(RING_SEGMENTS);
        centre + DVec3::new(angle.pcos() * radius, 0.0, angle.psin() * radius)
    };
    for k in 0..RING_SEGMENTS {
        out.push(Tracer {
            from: point(k).to_array(),
            to: point(k + 1).to_array(),
            age_s: 0.0,
            look: gamecraft_render::TracerLook::DEFAULT,
        });
    }
}

/// The entity's name as a sentence says it: its name, or `entity <id>`.
fn named(world: &World, id: EntityId) -> String {
    match world.entity(id) {
        Some(e) if !e.name.trim().is_empty() => e.name.clone(),
        _ => format!("entity {}", id.0),
    }
}

/// The characters of the world a session shows, in id order: while it plays the simulation's
/// bodies, each looked up, which is the same entities in the same order as a search of the
/// world for its `character` components without a walk over a large world (AGENTS.md rule
/// 18); while editing, that search of the document.
pub(crate) fn characters_of(
    session: &Session,
) -> Box<dyn Iterator<Item = &gamecraft_world::Entity> + '_> {
    match session.live() {
        Some(sim) => Box::new(
            sim.bodies()
                .filter_map(|(id, _)| session.current_world().entity(id)),
        ),
        None => Box::new(
            session
                .current_world()
                .entities()
                .filter(|entity| entity.character().is_some()),
        ),
    }
}

impl Gm {
    /// The mode as a world's rule leaves it: on (`Playing`) or off.
    pub fn new(on: bool) -> Gm {
        Gm {
            state: if on { State::Playing } else { State::Off },
            camera: FreeCamera::at(DVec3::ZERO, 0.0, 0.0),
            selection: Selection::new(),
            formation: Formation::default(),
            patrol: None,
            placing: None,
            prefabs: Vec::new(),
            pointer: None,
            size: [0.0; 2],
            shift_left: false,
            shift_right: false,
            right: false,
            drag: None,
            moved_px: 0.0,
            last_press: None,
            zoom_at: None,
            clock_s: 0.0,
            seen: Seen::default(),
            hud: Hud::default(),
            told: Vec::new(),
            panel: BTreeMap::new(),
            panel_at_s: None,
            told_hud: None,
            direct: direct::Direct::default(),
            badges: badges::Badges::default(),
            side_player: None,
            arrange: Arrange::default(),
            screen: screen::Screen::default(),
            hold: None,
            hold_s: ORDER_BAR_S,
            rest: None,
            preview: None,
            preview_asked: 0,
        }
    }

    /// Where the mode is.
    pub fn state(&self) -> State {
        self.state
    }

    /// The mode's camera while it is up.
    pub fn camera(&self) -> Option<Camera> {
        self.state.is_camera().then(|| self.camera.camera())
    }

    /// The free camera itself, for a test.
    pub fn free_camera(&self) -> &FreeCamera {
        &self.camera
    }

    /// The selection.
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// The formation of the next order.
    pub fn formation(&self) -> Formation {
        self.formation
    }

    /// The prefabs the list showed the last time it opened.
    pub fn prefabs(&self) -> &[Prefab] {
        &self.prefabs
    }

    /// The text of the mode for the window.
    pub fn hud(&self) -> &Hud {
        &self.hud
    }

    /// Whether the search of the list is open: typed characters are the search's then, and
    /// the keys bound to the flight do nothing.
    pub fn is_typing(&self) -> bool {
        self.state.is_camera()
            && (matches!(self.placing, Some(Placing::Listing(_))) || self.screen.editing.is_some())
    }

    /// Whether the mode looks with the mouse now (the right button is held in the camera):
    /// the platform that can, locks the pointer meanwhile.
    pub fn is_looking(&self) -> bool {
        self.state.is_camera() && self.right && !self.order_bar_open()
    }

    /// Whether the pointer is the mode's to click the world with (the camera is up): the
    /// window then does not lock it on a click.
    pub fn pointer_is_free(&self) -> bool {
        self.state.is_camera()
    }

    /// The lines to tell since the last take.
    pub fn take_told(&mut self) -> Vec<String> {
        std::mem::take(&mut self.told)
    }

    /// The world's rule changed (`view.game_master`): the mode is on or off from now. Going
    /// off while the camera is up or a character is taken over ends that: the character is
    /// released and the window resumes its own.
    pub fn set_enabled(&mut self, on: bool, ctx: &mut Ctx<'_>) -> Vec<Effect> {
        let mut effects = Vec::new();
        if on == self.state.is_on() {
            return effects;
        }
        if on {
            self.state = State::Playing;
        } else {
            if let State::TakenOver(id) = self.state {
                self.release(ctx, id, &mut effects);
            }
            self.leave(&mut effects, false);
            self.state = State::Off;
        }
        self.after_change(ctx.session.current_world());
        effects
    }

    /// A new start of the simulation (F6): the mode is on and playing, and the camera, the
    /// selection and what was being placed are forgotten.
    pub fn restart(&mut self) {
        let on = self.state.is_on();
        self.state = if on { State::Playing } else { State::Off };
        self.selection.clear();
        self.patrol = None;
        self.placing = None;
        self.drag = None;
        self.right = false;
        self.hud.clear();
        self.panel.clear();
        self.panel_at_s = None;
        self.told_hud = None;
        self.direct.restart();
        self.badges.restart();
        self.arrange.clear();
        self.screen.journal = None;
        self.screen.hash = None;
        self.hold = None;
        self.rest = None;
        self.preview = None;
        self.screen.editing = None;
        self.screen.press = None;
        self.screen.scroll = 0;
        self.screen.panel_seen = None;
    }

    /// Handles one event; returns what it asks of the window. Never panics: a command that
    /// fails is told.
    pub fn handle(&mut self, event: Event, ctx: &mut Ctx<'_>) -> Vec<Effect> {
        let mut effects = Vec::new();
        // What the journal and the console held, for the journal line ([`Gm::screen_after`]).
        let entries_before = ctx.session.journal().map_or(0, |j| j.entries.len());
        let told_before = self.told.len();
        match event {
            Event::Frame(flight) => self.frame(flight, ctx, &mut effects),
            Event::Command(command) => {
                self.command(command, ctx, &mut effects);
                // A key changes the list, the patrol or the formation the panel speaks of.
                self.after_change(ctx.session.current_world());
            }
            Event::Button(input, pressed) => self.button(input, pressed, ctx, &mut effects),
            Event::Cursor {
                x,
                y,
                width,
                height,
            } => self.cursor(x, y, width, height, ctx),
            Event::Motion(dx, dy) => self.motion(dx, dy),
            Event::Wheel(up) => {
                // The wheel scrolls the left panel under the pointer when it has more rows than
                // fit (card 4); otherwise it is the camera's, the list's or the order bar's.
                if !self.panel_wheel(up, ctx) {
                    self.wheel(up, ctx);
                }
                self.after_change(ctx.session.current_world());
            }
            Event::Text(text) => {
                self.text(&text);
                self.after_change(ctx.session.current_world());
            }
        }
        self.screen_after(ctx.session, entries_before, told_before);
        effects
    }

    /// Esc, as the window's `release` action fires it: what was being placed is called off.
    /// `world` is the world shown, for the panel.
    pub fn cancel(&mut self, world: &World) {
        // A field being typed into is left as it was.
        if self.screen.editing.take().is_some() {
            self.after_change(world);
            return;
        }
        if !self.state.is_camera() {
            return;
        }
        if self.order_bar_open() {
            self.bar_cancel();
            self.tell("Game master: the order bar is called off.");
        }
        if self.placing.is_some() || self.patrol.is_some() {
            self.placing = None;
            self.patrol = None;
            self.tell("Game master: called off.");
            self.after_change(world);
        }
    }

    /// Tells a line, unless it is the last one told.
    fn tell(&mut self, line: impl Into<String>) {
        let line = line.into();
        if self.told.last() != Some(&line) {
            self.told.push(line);
        }
    }

    /// The window lost the mouse or the focus: the buttons the mode keeps track of itself are
    /// let go (Shift, the mouse's), a drag under way ends without selecting or ordering, and
    /// a held right button stops looking. The keys of the controls are the window's to let go.
    pub fn release_all(&mut self) {
        self.shift_left = false;
        self.shift_right = false;
        self.right = false;
        self.drag = None;
        self.arrange.release();
        self.hold_released();
        // A control the button held is let go without sending; a field stays open.
        self.screen.press = None;
    }

    /// Puts the free camera at `position`, looking at `target`: where a test or a script wants
    /// it over the map, instead of flying there. Nothing moves when the camera is not up, or a
    /// point is not a number.
    pub fn look_from(&mut self, position: DVec3, target: DVec3) {
        if !self.state.is_camera() || !position.is_finite() || !target.is_finite() {
            return;
        }
        self.camera = FreeCamera::looking_from(position, target);
    }

    // ---- the frame ----

    /// A frame: the camera flies and stays above the ground; a character taken over that is
    /// gone is let go; the panel is read again now and then; the HUD is rebuilt.
    fn frame(&mut self, flight: Flight, ctx: &mut Ctx<'_>, effects: &mut Vec<Effect>) {
        let Flight {
            dt_s,
            forward,
            right,
            up,
            fast,
        } = flight;
        if dt_s.is_finite() && dt_s > 0.0 {
            self.clock_s += dt_s;
        }
        self.seen = Seen::default();
        match self.state {
            State::Camera => {}
            State::TakenOver(id) => {
                let gone = !ctx
                    .session
                    .current_world()
                    .entity(id)
                    .is_some_and(|e| e.character().is_some());
                if gone {
                    self.state = State::Camera;
                    effects.push(Effect::Released(id));
                    self.tell(format!(
                        "Game master: the character taken over (entity {}) is gone; back to \
                         the camera.",
                        id.0
                    ));
                } else {
                    return;
                }
            }
            State::Off | State::Playing => return,
        }
        if !self.is_typing() {
            self.camera.fly(forward, right, up, fast, dt_s);
            self.camera.advance(dt_s);
        }
        {
            let heights = ctx.session.current_heights();
            self.camera
                .stay_above(&|x, z| heights.and_then(|h| h.height_at(x, z)));
        }
        // The ghost follows the cursor as the camera flies under it.
        self.ghost_follows_cursor(ctx);
        self.ghost_asks(ctx);
        let changed = self.selection.retain_existing(ctx.session.current_world());
        let due = self
            .panel_at_s
            .is_none_or(|at| self.clock_s - at >= PANEL_REFRESH_S);
        if self.selection.is_empty() {
            self.panel.clear();
            self.panel_at_s = None;
        } else if changed || due {
            self.read_panel(ctx);
            self.panel_at_s = Some(self.clock_s);
        }
        self.hold_frame();
        self.direct_frame(ctx);
        self.badges_frame(ctx);
        self.preview_frame(ctx);
        self.after_change(ctx.session.current_world());
    }

    /// Reads the rows of the first selected characters in one ask (`gm.characters {ids}`,
    /// without the lists of who sees whom, which no panel shows), so a large world costs what
    /// the selection is. A failing ask is told and keeps the rows read before.
    fn read_panel(&mut self, ctx: &mut Ctx<'_>) {
        let ids: Vec<u64> = self
            .selection
            .entities(ctx.session.current_world())
            .take(MAX_PANEL_ROWS)
            .filter(|entity| entity.character().is_some())
            .map(|entity| entity.id.0)
            .collect();
        if ids.is_empty() {
            self.panel.clear();
            return;
        }
        match ctx.session.run("gm.characters", &json!({ "ids": ids })) {
            Ok(answer) => {
                self.panel = answer
                    .get("characters")
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .filter_map(|row| {
                                let id = row.get("id").and_then(Value::as_u64)?;
                                Some((EntityId(id), row.clone()))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
    }

    /// Rebuilds the HUD for `world` and tells it when the mode or the selection changed (the
    /// rest of it changes by itself and is only shown).
    fn after_change(&mut self, world: &World) {
        let selection_line = self.selection_line(world);
        self.hud = self.hud_for(world, &selection_line);
        let key = (self.hud.title.clone(), selection_line);
        if self.told_hud.as_ref() != Some(&key) {
            self.told_hud = Some(key);
            let text = self.hud.text();
            if !text.is_empty() {
                // The panel's title names the mode ("Game master · ...").
                self.tell(text);
            }
        }
    }

    /// The line of the panel that names the selection.
    fn selection_line(&self, world: &World) -> String {
        let selected = self.selection.len();
        if selected == 0 {
            return String::new();
        }
        let names: Vec<String> = self
            .selection
            .entities(world)
            .take(MAX_NAMED)
            .map(|e| format!("`{}`", e.name))
            .collect();
        let more = selected.saturating_sub(names.len());
        let mut line = format!("Selected {selected}: {}", names.join(", "));
        if more > 0 {
            line.push_str(&format!(" and {more} more"));
        }
        line
    }

    /// The HUD of the moment.
    fn hud_for(&self, world: &World, selection_line: &str) -> Hud {
        let mut hud = Hud::default();
        match self.state {
            State::Off | State::Playing => return hud,
            State::TakenOver(id) => {
                hud.title = format!("Game master · playing {}", named(world, id));
                hud.lines.push(
                    "Playing the character: the same key gives it back to its behaviour, F10 \
                     returns to your own."
                        .to_string(),
                );
                return hud;
            }
            State::Camera => {}
        }
        // The strips and the journal line are the screen's, in the language in use
        // ([`screen`]); they stay while the rest is rebuilt.
        hud.strip = self.hud.strip.clone();
        hud.journal = self.hud.journal.clone();
        let selected = self.selection.len();
        let what = match &self.placing {
            Some(Placing::Ghost(ghost)) => match self.prefabs.get(ghost.prefab) {
                Some(prefab) => format!("placing {}", prefab.id),
                None => "placing".to_string(),
            },
            Some(Placing::Listing(_)) => "the list of prefabs".to_string(),
            None => match &self.patrol {
                Some(points) => format!("patrol, {} point(s)", points.len()),
                None if selected == 0 => "free camera".to_string(),
                None => format!("{selected} selected"),
            },
        };
        hud.title = format!("Game master · {what}");
        hud.lines.push(format!(
            "Free camera at {:.0} m, {:.0} m/s: W A S D fly, Q E down and up, the right mouse \
             looks, the wheel changes speed, a double-click zooms.",
            self.camera.position().y,
            self.camera.speed_mps()
        ));
        if !selection_line.is_empty() {
            hud.lines.push(selection_line.to_string());
            for entity in self.selection.entities(world).take(MAX_PANEL_ROWS) {
                hud.lines.push(format!(
                    "  {}",
                    hud::row(entity, self.panel.get(&entity.id))
                ));
            }
        }
        if let Some(line) = hud::objectives(&world.objectives) {
            hud.lines.push(line);
        }
        match &self.placing {
            Some(Placing::Listing(listing)) => {
                hud.lines.push(format!(
                    "Prefabs, {} of {} (type to search, Backspace erases, the arrows choose, \
                     Enter places, Tab or Esc closes):",
                    listing.shown.len(),
                    self.prefabs.len()
                ));
                for (at, index) in listing.shown.iter().take(spawn::MAX_LISTED).enumerate() {
                    let chosen = if at == listing.highlight { ">" } else { " " };
                    match self.prefabs.get(*index) {
                        Some(prefab) if prefab.instances > 0 => hud.lines.push(format!(
                            "{chosen} {} ({}) x{}",
                            prefab.id, prefab.name, prefab.instances
                        )),
                        Some(prefab) => hud
                            .lines
                            .push(format!("{chosen} {} ({})", prefab.id, prefab.name)),
                        None => {}
                    }
                }
                if listing.shown.is_empty() {
                    hud.lines
                        .push("  nothing matches; Backspace erases the search".to_string());
                }
            }
            Some(Placing::Ghost(ghost)) => {
                hud.lines.push(format!(
                    "Click the ground to place, Shift and a click to place again and again; \
                     the wheel turns it by {TURN_FINE_DEG}, R by {}; a click on a row of the \
                     catalog takes another; Tab or Esc stops.",
                    spawn::ROTATE_STEP_DEG
                ));
                if let Some(blocked) = &ghost.blocked {
                    hud.lines
                        .push(format!("It cannot stand here: {}.", blocked.said()));
                }
            }
            None => {}
        }
        self.direct_lines(world, &mut hud.lines);
        if let Some(points) = &self.patrol {
            hud.lines.push(format!(
                "Patrol: click the points on the ground ({} so far); Enter or T sends the \
                 patrol to the selected characters, Esc cancels.",
                points.len()
            ));
        }
        hud.lines.push(format!(
            "Right-click: move (over the navigation mesh where there is ground) · Shift and a \
             click or a box: add · H hold · T patrol · F formation (next: {}) · G take over · \
             Delete removes · drag a selected one to move it · R turns · Ctrl and D duplicates · Z \
             takes back · Y does again · Tab place · F10 play · Shift and a right-click, H or Enter: \
             the order waits behind the others · C group · I inspector, world panel. The default \
             keys; input.actions lists the bindings.",
            self.formation.next().said()
        ));
        hud
    }

    // ---- keys ----

    fn command(&mut self, command: Command, ctx: &mut Ctx<'_>, effects: &mut Vec<Effect>) {
        if command == Command::Toggle {
            self.toggle(ctx, effects);
            return;
        }
        if command == Command::TakeOver {
            // A letter typed into the search is no take-over.
            if !self.is_typing() {
                self.take_over(ctx, effects);
            }
            return;
        }
        if !self.state.is_camera() {
            return;
        }
        let typing = self.is_typing();
        // The order bar's keys are the bar's while it is open, before the panels take theirs
        // (card 4): Enter and the arrows are both of theirs, and the bar is held at the
        // pointer. While a field is typed into, every key is the field's.
        if !typing && self.bar_key(command, ctx) {
            return;
        }
        if self.panel_command(command, ctx) {
            return;
        }
        if !typing && self.direct_command(command, ctx) {
            return;
        }
        if command == Command::Help && !typing {
            self.help_key();
            return;
        }
        if command == Command::Badges && !typing {
            self.show_badges(!self.badges_shown());
            return;
        }
        match command {
            Command::Toggle | Command::TakeOver => {}
            Command::Hold if !typing => {
                self.hold(ctx);
                self.bar_done();
            }
            Command::Patrol if !typing => {
                self.patrol_key(ctx);
                self.bar_done();
            }
            Command::Formation if !typing => {
                self.formation = self.formation.next();
                self.tell(format!(
                    "Game master: the next move or patrol is in a {}.",
                    self.formation.said()
                ));
            }
            Command::Delete if !typing => self.delete(ctx),
            Command::Place => self.place_key(ctx),
            Command::Rotate if !typing => {
                let step = if self.shift() {
                    TURN_FINE_DEG
                } else {
                    spawn::ROTATE_STEP_DEG
                };
                if let Some(Placing::Ghost(ghost)) = &mut self.placing {
                    ghost.yaw_deg = wrap_deg(ghost.yaw_deg + step);
                } else {
                    self.turn_selection(ctx, step);
                }
            }
            Command::Duplicate if !typing => self.duplicate(ctx),
            Command::Undo if !typing => self.take_back(ctx, false),
            Command::Redo if !typing => self.take_back(ctx, true),
            Command::Confirm if !typing => self.confirm_patrol(ctx),
            Command::Confirm => self.confirm_listing(ctx),
            Command::ListUp | Command::ListDown if typing => {
                self.list_highlight(command == Command::ListDown);
            }
            Command::Erase if typing => {
                if let Some(Placing::Listing(listing)) = &mut self.placing {
                    listing.query.pop();
                }
                self.refilter();
            }
            Command::Hold
            | Command::Patrol
            | Command::Formation
            | Command::Delete
            | Command::Rotate
            | Command::Duplicate
            | Command::Undo
            | Command::Redo
            | Command::ListUp
            | Command::ListDown
            | Command::Erase
            | Command::Panel
            | Command::Less
            | Command::More
            | Command::Group
            | Command::Help
            | Command::Badges
            | Command::PanelInspector
            | Command::PanelWorld
            | Command::PanelSides => {}
        }
    }

    /// The character the window plays, as [`Gm::set_player`] is told it at each frame: the
    /// sides panel lists its side first, the one the badges draw as the player's.
    pub fn set_players_side(&mut self, id: Option<EntityId>) {
        self.side_player = id;
    }

    /// F10: play or direct.
    fn toggle(&mut self, ctx: &mut Ctx<'_>, effects: &mut Vec<Effect>) {
        match self.state {
            State::Off => self.tell(
                "The game master is off in this world: its `view` rule has `game_master: \
                 false` (view.set {game_master: true} turns it on).",
            ),
            State::Playing => {
                self.camera = FreeCamera::looking_from(
                    DVec3::from_array(ctx.view.position),
                    DVec3::from_array(ctx.view.target),
                );
                self.state = State::Camera;
                self.tell(
                    "Game master: the free camera is up. F10 returns to your character; the \
                     keys are in the panel.",
                );
            }
            State::Camera => self.leave(effects, true),
            State::TakenOver(id) => {
                self.release(ctx, id, effects);
                // Released: the camera is where it was, and leaving it resumes the window.
                self.state = State::Camera;
                self.leave(effects, true);
            }
        }
    }

    /// Ends the camera: back to the window's own character.
    fn leave(&mut self, effects: &mut Vec<Effect>, tell: bool) {
        if self.state.is_camera() && tell {
            self.tell("Game master: back to your character.");
        }
        self.placing = None;
        self.patrol = None;
        self.drag = None;
        self.right = false;
        self.arrange.release();
        self.hold_released();
        if self.state.is_camera() {
            self.state = State::Playing;
            effects.push(Effect::Resume);
        }
    }

    /// G: take the first selected character over, or give the one played back.
    fn take_over(&mut self, ctx: &mut Ctx<'_>, effects: &mut Vec<Effect>) {
        match self.state {
            State::Camera => {
                let first = self.selection.first().filter(|&id| {
                    ctx.session
                        .current_world()
                        .entity(id)
                        .is_some_and(|e| e.character().is_some())
                });
                match first {
                    Some(id) => {
                        self.placing = None;
                        self.patrol = None;
                        self.drag = None;
                        self.state = State::TakenOver(id);
                        effects.push(Effect::TakeOver(id));
                        let name = named(ctx.session.current_world(), id);
                        self.tell(format!(
                            "Game master: playing `{name}`. The same key gives it back."
                        ));
                    }
                    None => self.tell(
                        "Game master: select a character to take over (click one, or drag a \
                         box round several and the first is played).",
                    ),
                }
            }
            State::TakenOver(id) => {
                self.release(ctx, id, effects);
                // The camera comes back behind the character, looking at it.
                let behind = ctx.session.current_world().entity(id).map(|e| {
                    let eye = DVec3::from_array(e.position) + DVec3::Y * 1.6;
                    (
                        eye - yaw_forward(e.rotation_y_deg) * 8.0 + DVec3::Y * 3.0,
                        eye,
                    )
                });
                if let Some((from, at)) = behind {
                    self.camera = FreeCamera::looking_from(from, at);
                }
                self.state = State::Camera;
            }
            State::Off | State::Playing => {}
        }
    }

    /// Gives the character `id` back to its behaviour (`sim.release`).
    fn release(&mut self, ctx: &mut Ctx<'_>, id: EntityId, effects: &mut Vec<Effect>) {
        match ctx.session.run("sim.release", &json!({ "entity": id.0 })) {
            Ok(answer) => {
                let behaviour = answer
                    .get("behaviour")
                    .and_then(|b| b.get("state"))
                    .and_then(Value::as_str)
                    .unwrap_or("no behaviour of its own");
                self.tell(format!(
                    "Game master: entity {} is back with its behaviour ({behaviour}).",
                    id.0
                ));
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
        effects.push(Effect::Released(id));
    }

    /// H: the selected characters hold where they stand.
    fn hold(&mut self, ctx: &mut Ctx<'_>) {
        let ids = self.selection.characters(ctx.session.current_world());
        if ids.is_empty() {
            self.tell("Game master: select characters to give an order.");
            return;
        }
        let count = ids.len();
        let params = orders::hold_order(&ids, Self::has_ground(ctx.session.current_world()));
        let params = self.as_asked(params);
        self.send("gm.order", params, ctx, || {
            format!("hold of {count} character(s)")
        });
    }

    /// T: a patrol route is placed, or the one placed is sent.
    fn patrol_key(&mut self, ctx: &mut Ctx<'_>) {
        match &self.patrol {
            None => {
                // From the order bar the pressed point is the patrol's first point.
                self.patrol = Some(
                    self.order_bar_point(ctx)
                        .map(|p| vec![p])
                        .unwrap_or_default(),
                );
                self.placing = None;
                self.tell(
                    "Game master: click the points of the patrol on the ground; Enter or T \
                     sends it, Esc cancels.",
                );
            }
            Some(points) if points.is_empty() => {
                self.tell("Game master: click a point of the ground for the patrol first.");
            }
            Some(_) => self.confirm_patrol(ctx),
        }
    }

    /// Enter: the patrol placed is sent to the selected characters.
    fn confirm_patrol(&mut self, ctx: &mut Ctx<'_>) {
        let Some(points) = self.patrol.take() else {
            return;
        };
        let ids = self.selection.characters(ctx.session.current_world());
        if ids.is_empty() {
            self.tell("Game master: select characters to send the patrol to.");
            return;
        }
        let route: Vec<[f64; 2]> = points
            .iter()
            .map(|p| [orders::round_cm(p.x), orders::round_cm(p.z)])
            .collect();
        let count = route.len();
        let params = orders::patrol_order(
            &ids,
            &route,
            self.formation_for(ctx.session.current_world(), &ids),
            Self::has_ground(ctx.session.current_world()),
        );
        let params = self.as_asked(params);
        self.send("gm.order", params, ctx, move || {
            format!("patrol over {count} point(s)")
        });
    }

    /// Delete: the selection is removed, as one command.
    fn delete(&mut self, ctx: &mut Ctx<'_>) {
        if self.selection.is_empty() {
            self.tell("Game master: nothing is selected to remove.");
            return;
        }
        let ids: Vec<u64> = self.selection.as_slice().iter().map(|id| id.0).collect();
        let again = self.removal_of_selection(ctx.session.current_world());
        match ctx
            .session
            .run("entity.remove_many", &json!({ "ids": ids }))
        {
            Ok(answer) => {
                self.removed(again);
                let removed = answer.get("removed").and_then(Value::as_u64).unwrap_or(0);
                self.tell(format!(
                    "Game master: removed {removed} entit{}.",
                    if removed == 1 { "y" } else { "ies" }
                ));
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
        self.selection.clear();
        self.panel.clear();
        self.panel_at_s = None;
    }

    /// Tab: the list of prefabs opens, or closes.
    fn place_key(&mut self, ctx: &mut Ctx<'_>) {
        if self.placing.is_some() {
            self.placing = None;
            return;
        }
        self.patrol = None;
        match ctx.session.run("prefab.list", &json!({})) {
            Ok(answer) => {
                self.prefabs = spawn::prefabs(ctx.session.current_world(), &answer);
                if self.prefabs.is_empty() {
                    self.tell(
                        "Game master: this world has no prefab to place (prefab.add makes one).",
                    );
                    return;
                }
                let shown = catalog::grouped(&self.prefabs, (0..self.prefabs.len()).collect());
                self.placing = Some(Placing::Listing(Listing {
                    shown,
                    query: String::new(),
                    highlight: 0,
                }));
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
    }

    /// Enter in the list: the highlighted prefab is chosen; its ghost follows the cursor.
    fn confirm_listing(&mut self, ctx: &mut Ctx<'_>) {
        let Some(Placing::Listing(listing)) = &self.placing else {
            return;
        };
        let Some(&index) = listing.shown.get(listing.highlight) else {
            return;
        };
        let listing = listing.clone();
        self.choose(ctx, index, listing);
    }

    /// The prefab `index` of the list is chosen (Enter, or a click on its row): its ghost
    /// follows the cursor, and the catalog stays beside it.
    fn choose(&mut self, ctx: &Ctx<'_>, index: usize, listing: Listing) {
        if self.prefabs.get(index).is_none() {
            return;
        }
        let yaw_deg = match &self.placing {
            Some(Placing::Ghost(ghost)) => ghost.yaw_deg,
            _ => 0.0,
        };
        self.placing = Some(Placing::Ghost(Ghost {
            prefab: index,
            yaw_deg,
            at: None,
            blocked: None,
            asked: None,
            listing,
        }));
        self.ghost_follows_cursor(ctx);
    }

    /// The catalog's panel in a window or a picture of `size` pixels, while the list is open
    /// or a ghost is under the cursor; `None` otherwise. `pointer` is the cursor in pixels of
    /// the same size (the tiles light under it). `texts` is the language in use.
    pub fn catalog_panel(
        &self,
        size: [f64; 2],
        pointer: Option<[f64; 2]>,
        texts: &dyn Translate,
    ) -> Option<PanelFrame> {
        if !self.state.is_camera() {
            return None;
        }
        let (listing, placing) = match &self.placing {
            Some(Placing::Listing(listing)) => (listing, None),
            Some(Placing::Ghost(ghost)) => (&ghost.listing, Some(ghost.prefab)),
            None => return None,
        };
        catalog::layout(
            &catalog::Shown {
                measure: &self.screen.measure,
                list: &self.prefabs,
                shown: &listing.shown,
                query: &listing.query,
                highlight: listing.highlight,
                placing,
                texts,
            },
            size,
            pointer,
        )
    }

    /// The screen's panels in the window's own pixels, with the cursor: what a click is
    /// tested against ([`Gm::panels`]): the catalog's when it is shown, and the strips, the
    /// chips and the left panel.
    fn panel_here(&self, ctx: &Ctx<'_>) -> Option<PanelFrame> {
        self.panels(
            ctx.session.current_world(),
            self.size,
            self.pointer,
            &ctx.session.texts(),
        )
    }

    /// Whether the cursor is on one of the screen's panels: a click there is the panel's.
    pub fn pointer_on_panel(&self, ctx: &Ctx<'_>) -> bool {
        match (self.panel_here(ctx), self.pointer) {
            (Some(panel), Some([x, y])) => panel.covers([x as f32, y as f32]),
            _ => false,
        }
    }

    /// A click on one of the screen's panels: a row of the catalog takes that prefab, a
    /// chip sends its key's command, a segment of the top strip opens a panel, a row of the
    /// inspector is chosen ([`Gm::screen_click`]).
    fn panel_click(&mut self, ctx: &mut Ctx<'_>, effects: &mut Vec<Effect>) {
        // A control of the panels sends when the button comes up; a field opens.
        if self.panel_release(ctx) {
            self.after_change(ctx.session.current_world());
            return;
        }
        let Some((row, at)) = self
            .panel_here(ctx)
            .zip(self.pointer)
            .and_then(|(panel, [x, y])| {
                panel
                    .hit([x as f32, y as f32])
                    .map(|row| (row.clone(), [x, y]))
            })
        else {
            return;
        };
        let _ = at;
        if let Some(id) = catalog::prefab_of(&row).map(str::to_string) {
            let Some(index) = self.prefabs.iter().position(|p| p.id == id) else {
                return;
            };
            let listing = match &self.placing {
                Some(Placing::Listing(listing)) => listing.clone(),
                Some(Placing::Ghost(ghost)) => ghost.listing.clone(),
                None => return,
            };
            self.choose(ctx, index, listing);
        } else if !self.screen_click(ctx, &row, effects) {
            return;
        }
        self.after_change(ctx.session.current_world());
    }

    /// The arrows (or the wheel) in the list.
    fn list_highlight(&mut self, down: bool) {
        if let Some(Placing::Listing(listing)) = &mut self.placing {
            let last = listing.shown.len().saturating_sub(1);
            listing.highlight = if down {
                listing.highlight.saturating_add(1).min(last)
            } else {
                listing.highlight.saturating_sub(1)
            };
        }
    }

    /// Narrows the list again after the search changed.
    fn refilter(&mut self) {
        let Some(Placing::Listing(listing)) = &self.placing else {
            return;
        };
        let query = listing.query.clone();
        let shown: Vec<usize> = spawn::filter(&self.prefabs, &query)
            .into_iter()
            .filter_map(|shown| self.prefabs.iter().position(|p| p == shown))
            .collect();
        let shown = catalog::grouped(&self.prefabs, shown);
        if let Some(Placing::Listing(listing)) = &mut self.placing {
            listing.shown = shown;
            listing.highlight = 0;
        }
    }

    /// A character typed into the search.
    fn text(&mut self, text: &str) {
        if self.edit_text(text) {
            return;
        }
        let Some(Placing::Listing(listing)) = &mut self.placing else {
            return;
        };
        listing.query = spawn::typed(&listing.query, text);
        self.refilter();
    }

    /// The wheel: the speed of the camera, the choice in the list, or the order bar's
    /// highlight.
    fn wheel(&mut self, up: bool, ctx: &Ctx<'_>) {
        if !self.state.is_camera() {
            return;
        }
        if self.bar_wheel(up, ctx) {
            return;
        }
        if self.is_typing() {
            self.list_highlight(!up);
        } else if let Some(Placing::Ghost(ghost)) = &mut self.placing {
            // With a ghost under the cursor the wheel turns it.
            let step = if up { TURN_FINE_DEG } else { -TURN_FINE_DEG };
            ghost.yaw_deg = wrap_deg(ghost.yaw_deg + step);
        } else {
            self.camera.wheel(up);
        }
    }

    /// Runs a command of the mode and tells what became of it in a sentence.
    fn send(
        &mut self,
        command: &str,
        params: Value,
        ctx: &mut Ctx<'_>,
        what: impl FnOnce() -> String,
    ) {
        match ctx.session.run(command, &params) {
            Ok(_) => {
                let what = what();
                self.tell(format!("Game master: {command}, {what}."));
            }
            Err(e) => self.tell(format!("Error: {e}")),
        }
    }

    /// Whether the world has ground a route can be planned over.
    fn has_ground(world: &World) -> bool {
        world.terrain.is_some()
    }

    // ---- the mouse ----

    fn button(
        &mut self,
        input: Input,
        pressed: bool,
        ctx: &mut Ctx<'_>,
        effects: &mut Vec<Effect>,
    ) {
        match input {
            Input::ShiftLeft => self.shift_left = pressed,
            Input::ShiftRight => self.shift_right = pressed,
            Input::ControlLeft | Input::ControlRight => self.direct.key(input, pressed),
            Input::MouseLeft if self.state.is_camera() => {
                if pressed {
                    self.left_down(ctx);
                } else {
                    self.left_up(ctx, effects);
                }
            }
            Input::MouseRight if self.state.is_camera() => {
                self.right = pressed;
                if pressed {
                    self.right_down();
                } else {
                    self.right_up(ctx);
                }
            }
            _ => {}
        }
    }

    /// The events that come next happened at `seen`, counted from the last frame
    /// ([`Event::Frame`]): the window says it, so a click, a hold and a double click are told
    /// apart by the events' own time. It stands until the next frame or the next call.
    pub fn happened(&mut self, seen: Seen) {
        self.seen = Seen::between(seen.from_ms, seen.to_ms);
    }

    /// The mode's clock at the first and at the last moment the event being handled can have
    /// happened, seconds.
    pub(crate) fn seen_s(&self) -> (f64, f64) {
        (
            self.clock_s + self.seen.from_ms / 1000.0,
            self.clock_s + self.seen.to_ms / 1000.0,
        )
    }

    /// How long the right button is held before the order bar springs, from the controls'
    /// hold (`ActionMap::hold_ms`: the user's, a pack's or the engine's default): the window
    /// hands it over with the keys. A time that is not a positive number leaves the mode's
    /// own; one over the controls' largest is that largest.
    pub fn set_hold_s(&mut self, hold_s: f64) {
        if hold_s.is_finite() && hold_s > 0.0 {
            self.hold_s = hold_s.min(gamecraft_engine::controls::HOLD_MS_MAX / 1000.0);
        }
    }

    /// How long the right button is held before the order bar springs, seconds.
    pub fn hold_s(&self) -> f64 {
        self.hold_s
    }

    /// Whether Shift is held.
    pub(crate) fn shift(&self) -> bool {
        self.shift_left || self.shift_right
    }

    /// The left button went down: a drag begins, or it is the second press of a double-click.
    fn left_down(&mut self, ctx: &Ctx<'_>) {
        let Some(at) = self.pointer else {
            return;
        };
        // A press on one of the screen's panels is the panel's; while the search is typed
        // into, a press beside it is nobody's.
        self.arrange.panel_press = self.pointer_on_panel(ctx);
        if self.arrange.panel_press {
            self.panel_press(ctx);
        }
        if self.arrange.panel_press || self.is_typing() {
            self.drag = None;
            return;
        }
        if self.grab_waypoint() {
            return;
        }
        let (from_s, to_s) = self.seen_s();
        let double = self.last_press.is_some_and(|(was, t)| {
            from_s - t <= DOUBLE_CLICK_S && apart(was, at) <= CLICK_SLOP_PX
        });
        if double {
            self.last_press = None;
            self.drag = None;
            self.zoom_at = Some(at);
            return;
        }
        self.last_press = Some((at, to_s));
        self.drag = Some(Drag {
            button: Input::MouseLeft,
            from: at,
        });
        self.arrange_begin(ctx);
    }

    /// The left button went up: a click selects (or adds with Shift, or places a point of a
    /// patrol, or spawns the ghost), a box selects several.
    fn left_up(&mut self, ctx: &mut Ctx<'_>, effects: &mut Vec<Effect>) {
        if std::mem::take(&mut self.arrange.panel_press) {
            self.panel_click(ctx, effects);
            return;
        }
        // A double-click zooms when its second press ends; nothing is selected by it.
        if let Some(at) = self.zoom_at.take() {
            let _ = at;
            self.zoom(ctx);
            return;
        }
        if self.drop_waypoint(ctx) {
            return;
        }
        let Some(drag) = self.drag.take().filter(|d| d.button == Input::MouseLeft) else {
            return;
        };
        let Some(to) = self.pointer else {
            return;
        };
        let click = apart(drag.from, to) <= CLICK_SLOP_PX;
        if self.patrol.is_some() {
            if click
                && let Some(point) = self.ground_under_cursor(ctx)
                && self
                    .patrol
                    .as_ref()
                    .is_some_and(|p| p.len() < MAX_PATROL_POINTS)
                && let Some(points) = self.patrol.as_mut()
            {
                points.push(point);
            }
            return;
        }
        if matches!(self.placing, Some(Placing::Ghost(_))) {
            // Where the ground is under the cursor as of the click, not as of the cursor's
            // last move: the camera may have flown since.
            self.place_click(ctx, click);
            self.after_change(ctx.session.current_world());
            return;
        }
        if self.arrange_end(ctx, drag.from) {
            self.read_panel(ctx);
            self.after_change(ctx.session.current_world());
            return;
        }
        // A click on a badge is the badge's: it selects what it marks (a character, a group).
        if click && self.badge_clicked(ctx) {
            return;
        }
        if click && self.click_group(ctx) {
            return;
        }
        let changed = if click {
            match (self.pick_under(ctx), self.shift()) {
                (Some(picked), true) => self.selection.add([picked.id]),
                (Some(picked), false) => self.selection.set([picked.id]),
                (None, true) => false,
                (None, false) => self.selection.clear(),
            }
        } else {
            let [width, height] = self.size;
            let Some(size) = clean_size(width, height) else {
                return;
            };
            let ids = in_box(
                ctx.session.current_world(),
                &self.camera.camera(),
                size,
                drag.from,
                to,
            );
            if self.shift() {
                self.selection.add(ids)
            } else {
                self.selection.set(ids)
            }
        };
        if changed {
            self.read_panel(ctx);
            self.panel_at_s = Some(self.clock_s);
            self.after_change(ctx.session.current_world());
        }
    }

    /// A double-click: the camera travels to what is under the cursor.
    fn zoom(&mut self, ctx: &Ctx<'_>) {
        let Some(ray) = self.ray_under() else {
            return;
        };
        let (point, distance_m) = match pick(ctx.session.current_world(), &ray, pick::PICK_REACH_M)
        {
            Some(picked) => {
                let volume = ctx.session.current_world().entity(picked.id).and_then(|e| {
                    pick::volume(ctx.session.current_world(), e, &mut BTreeMap::new())
                });
                match volume {
                    Some(volume) => (
                        volume.focus(),
                        (volume.radius() * ZOOM_SHARE).max(ZOOM_MIN_M),
                    ),
                    None => return,
                }
            }
            None => match ground(&ray, ctx.session.current_heights(), pick::GROUND_REACH_M) {
                Some(point) => (point, ZOOM_GROUND_M),
                None => return,
            },
        };
        let heights = ctx.session.current_heights();
        self.camera.zoom_to(point, distance_m, &|x, z| {
            heights.and_then(|h| h.height_at(x, z))
        });
    }

    /// The right button went down: a drag that looks, or a click that orders.
    fn right_down(&mut self) {
        let Some(at) = self.pointer else {
            return;
        };
        self.moved_px = 0.0;
        self.drag = Some(Drag {
            button: Input::MouseRight,
            from: at,
        });
        // Held still, the button springs the order bar ([`order_bar`]).
        self.hold_pressed(at);
    }

    /// The right button went up without moving: the selected characters move to the point
    /// under the cursor, in the formation chosen, over the navigation mesh where there is one.
    fn right_up(&mut self, ctx: &mut Ctx<'_>) {
        // A hold that sprung the bar is never a quick click, whatever the bar sent (its
        // chips, the mode's keys): the drag of the press ends with it.
        let bar = self.order_bar_open();
        let handled = self.bar_release(ctx);
        self.hold_released();
        if bar {
            self.drag = None;
        }
        if handled {
            return;
        }
        let Some(drag) = self.drag.take().filter(|d| d.button == Input::MouseRight) else {
            return;
        };
        let _ = drag;
        if self.moved_px > CLICK_SLOP_PX {
            return;
        }
        if self.remove_waypoint(ctx) {
            return;
        }
        let ids = self.selection.characters(ctx.session.current_world());
        if ids.is_empty() {
            self.tell("Game master: select characters to send (click one, or drag a box).");
            return;
        }
        let Some(point) = self.ground_under_cursor(ctx) else {
            return;
        };
        let count = ids.len();
        let (x, z) = (point.x, point.z);
        let params = orders::move_order(
            &ids,
            point.to_array(),
            self.formation_for(ctx.session.current_world(), &ids),
            Self::has_ground(ctx.session.current_world()),
        );
        let params = self.as_asked(params);
        self.send("gm.order", params, ctx, move || {
            format!("move of {count} character(s) to ({x:.0}, {z:.0})")
        });
    }

    /// The cursor moved.
    fn cursor(&mut self, x: f64, y: f64, width: f64, height: f64, ctx: &mut Ctx<'_>) {
        if let Some(size) = clean_size(width, height) {
            if size != self.size {
                // The picture's size arrived or changed: the badges list the characters in
                // view again at the next frame.
                self.picture_resized();
            }
            self.size = size;
        }
        let Some(at) = clean_point(x, y) else {
            return;
        };
        let before = self.pointer.replace(at);
        // Looking with a free pointer (the platform that does not lock it): the cursor's own
        // motion turns the camera.
        if self.is_looking()
            && let Some(was) = before
        {
            let (dx, dy) = (at[0] - was[0], at[1] - was[1]);
            self.moved_px += dx.abs() + dy.abs();
            self.camera.look(dx, dy);
        }
        // The cursor came here now: the preview waits for it to rest, and a held right
        // button that moved is a look, never a bar; with the bar open the pointer steers its
        // highlight.
        if before != Some(at) || before.is_none() {
            self.rest = Some((at, self.clock_s));
        }
        self.hold_moved();
        if self.order_bar_open() {
            self.bar_pointer(at, &ctx.session.texts());
        }
        self.ghost_follows_cursor(ctx);
        self.arrange_drag(ctx);
    }

    /// Puts the ghost of the prefab to place over the ground under the cursor, as the camera
    /// stands now: the cursor's moves bring it there, and so does each frame while the camera
    /// flies under a cursor that stays ([`Gm::frame`]).
    fn ghost_follows_cursor(&mut self, ctx: &Ctx<'_>) {
        if !matches!(self.placing, Some(Placing::Ghost(_))) {
            return;
        }
        // Over one of the screen's panels the cursor points at a row, not at the ground
        // behind it.
        let under = self
            .ground_under_cursor(ctx)
            .filter(|_| !self.pointer_on_panel(ctx));
        if let Some(Placing::Ghost(ghost)) = &mut self.placing {
            ghost.at = under;
            if under.is_none() {
                ghost.blocked = None;
                ghost.asked = None;
            }
        }
    }

    /// Asks the engine whether the ghost can stand where it is, when it moved or was turned
    /// since it was last asked. Once a frame ([`Gm::frame`]) and no more: a mouse reports many
    /// moves in one.
    fn ghost_asks(&mut self, ctx: &Ctx<'_>) {
        let Some(Placing::Ghost(ghost)) = &self.placing else {
            return;
        };
        let now = ghost.at.map(|at| (at, ghost.yaw_deg));
        let (Some((at, yaw_deg)), Some(prefab)) = (now, self.prefabs.get(ghost.prefab)) else {
            return;
        };
        if ghost.asked == now {
            return;
        }
        let blocked = self.ghost_standing(ctx, &prefab.id, at, yaw_deg);
        if let Some(Placing::Ghost(ghost)) = &mut self.placing {
            ghost.blocked = blocked;
            ghost.asked = now;
        }
    }

    /// The mouse moved while the pointer is locked.
    fn motion(&mut self, dx: f64, dy: f64) {
        if self.is_looking() {
            if dx.is_finite() && dy.is_finite() {
                self.moved_px += dx.abs() + dy.abs();
            }
            self.camera.look(dx, dy);
        }
    }

    // ---- picking helpers ----

    /// The ray through the cursor, from the free camera.
    fn ray_under(&self) -> Option<Ray> {
        let pointer = self.pointer?;
        let [width, height] = self.size;
        ray(&self.camera.camera(), pointer, [width, height])
    }

    /// What the cursor is over, or `None`.
    fn pick_under(&self, ctx: &Ctx<'_>) -> Option<Picked> {
        let r = self.ray_under()?;
        pick(ctx.session.current_world(), &r, pick::PICK_REACH_M)
    }

    /// The ground point under the cursor.
    fn ground_under_cursor(&self, ctx: &Ctx<'_>) -> Option<DVec3> {
        let r = self.ray_under()?;
        ground(&r, ctx.session.current_heights(), pick::GROUND_REACH_M)
    }

    // ---- markers ----

    /// What the mode draws over the world, with the renderer's overlay lines: a ring round
    /// each selected entity, the ghost of the prefab to place, the points of the patrol being
    /// placed. `shown` is the world as the window shows it (the poses between two ticks).
    pub fn markers(&self, shown: &World) -> Vec<Tracer> {
        let mut out = Vec::new();
        if !self.state.is_camera() {
            return out;
        }
        let mut plants = BTreeMap::new();
        let mut blocked = Vec::new();
        for entity in self.selection.entities(shown).take(MAX_MARKERS) {
            let Some(volume) = pick::volume(shown, entity, &mut plants) else {
                continue;
            };
            let base = match volume {
                Volume::Cylinder { base, .. } => base,
                Volume::Box { centre, half } => centre - DVec3::Y * half.y,
            };
            ring(
                base + DVec3::Y * RING_LIFT_M,
                volume.radius() + RING_PAD_M,
                &mut out,
            );
        }
        if let Some(points) = &self.patrol {
            let mut previous: Option<DVec3> = None;
            for &point in points {
                ring(point + DVec3::Y * RING_LIFT_M, POINT_RING_M, &mut out);
                if let Some(last) = previous {
                    out.push(Tracer {
                        from: (last + DVec3::Y * RING_LIFT_M).to_array(),
                        to: (point + DVec3::Y * RING_LIFT_M).to_array(),
                        age_s: 0.0,
                        look: gamecraft_render::TracerLook::DEFAULT,
                    });
                }
                previous = Some(point);
            }
        }
        self.direct_markers(&mut out);
        if let Some(Placing::Ghost(ghost)) = &self.placing
            && let (Some(at), Some(prefab)) = (ghost.at, self.prefabs.get(ghost.prefab))
        {
            place::ghost_footprint(prefab, at, ghost.yaw_deg, ghost.blocked.is_some(), &mut out);
            // What stands in the way: its footprint in the ghost's refusal colour, so the
            // game master sees what the cursor card names.
            if let Some(place::Blocked::Occupied { by, .. }) = &ghost.blocked
                && let Some(entity) = shown.entity(*by)
                && let Some(volume) = pick::volume(shown, entity, &mut plants)
            {
                let base = match volume {
                    Volume::Cylinder { base, .. } => base,
                    Volume::Box { centre, half } => centre - DVec3::Y * half.y,
                };
                ring(
                    base + DVec3::Y * RING_LIFT_M,
                    volume.radius() + RING_PAD_M,
                    &mut blocked,
                );
            }
        }
        if !blocked.is_empty() {
            let look = place::blocker_look();
            for tracer in &mut blocked {
                tracer.look = look;
            }
            out.extend(blocked);
        }
        self.arrange_markers(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_engine::controls::Input;
    use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource};

    /// The window the clicks are placed in, pixels.
    const SIZE: [f64; 2] = [960.0, 540.0];

    /// Two characters on flat ground and a prefab to place, the game master on.
    fn world(on: bool) -> World {
        let mut world = World::new("Skirmish", 3);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        world.view.game_master = on;
        for (name, x) in [("Scout", 0.0), ("Sentry", 5.0)] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, 0.0, 0.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world
    }

    /// The window's view: 5 m up and 10 m south, looking north at the ground.
    fn view() -> Camera {
        Camera {
            position: [2.5, 5.0, 10.0],
            target: [2.5, 0.0, 0.0],
            fov_y_deg: 60.0,
        }
    }

    /// The mode over a session of the world, playing; the camera is up.
    fn camera(on: bool) -> (Gm, Session) {
        let mut session = Session::new(world(on));
        session.run("sim.start", &json!({})).unwrap();
        let mut gm = Gm::new(on);
        let mut ctx = Ctx {
            session: &mut session,
            view: view(),
        };
        let effects = gm.handle(Event::Command(Command::Toggle), &mut ctx);
        assert_eq!(effects, Vec::new());
        (gm, session)
    }

    fn frame(gm: &mut Gm, session: &mut Session, dt_s: f64) -> Vec<Effect> {
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        gm.handle(
            Event::Frame(Flight {
                dt_s,
                forward: 0.0,
                right: 0.0,
                up: 0.0,
                fast: false,
            }),
            &mut ctx,
        )
    }

    /// A button goes down and up where the world point `point` is.
    fn click(gm: &mut Gm, session: &mut Session, button: Input, point: DVec3) -> Vec<Effect> {
        let [x, y] = pixel(&gm.camera().unwrap(), point, SIZE).unwrap();
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        let mut effects = gm.handle(
            Event::Cursor {
                x,
                y,
                width: SIZE[0],
                height: SIZE[1],
            },
            &mut ctx,
        );
        effects.extend(gm.handle(Event::Button(button, true), &mut ctx));
        effects.extend(gm.handle(Event::Button(button, false), &mut ctx));
        effects
    }

    fn shift(gm: &mut Gm, session: &mut Session, pressed: bool) {
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        let _ = gm.handle(Event::Button(Input::ShiftLeft, pressed), &mut ctx);
    }

    fn key(gm: &mut Gm, session: &mut Session, command: Command) -> Vec<Effect> {
        let mut ctx = Ctx {
            session,
            view: view(),
        };
        gm.handle(Event::Command(command), &mut ctx)
    }

    fn id(session: &Session, name: &str) -> EntityId {
        session
            .current_world()
            .entities()
            .find(|e| e.name == name)
            .unwrap()
            .id
    }

    /// The commands the journal holds, as (command, params).
    fn journal(session: &Session) -> Vec<(String, Value)> {
        session
            .journal()
            .unwrap()
            .entries
            .iter()
            .map(|e| (e.command.clone(), e.params.clone()))
            .collect()
    }

    #[test]
    fn a_world_without_the_rule_has_no_mode_and_with_it_f10_switches() {
        let (mut gm, mut session) = camera(false);
        assert_eq!(gm.state(), State::Off);
        assert!(!gm.pointer_is_free());
        assert!(gm.camera().is_none());
        let effects = key(&mut gm, &mut session, Command::Toggle);
        assert!(effects.is_empty());
        assert_eq!(gm.state(), State::Off);
        assert!(
            gm.take_told()
                .iter()
                .any(|l| l.contains("off in this world")),
            "told why the key does nothing"
        );
        assert!(gm.hud().is_empty());
        let (mut gm, mut session) = camera(true);
        assert_eq!(gm.state(), State::Camera);
        assert!(gm.pointer_is_free());
        assert!(!gm.is_looking());
        // The camera starts where the window looked.
        assert_eq!(gm.camera().unwrap().position, view().position);
        assert!(gm.hud().text().starts_with("Game master · free camera"));
        assert!(
            gm.take_told()
                .iter()
                .any(|l| l.contains("the free camera is up"))
        );
        // Back: the window resumes its own.
        assert_eq!(
            key(&mut gm, &mut session, Command::Toggle),
            [Effect::Resume]
        );
        assert_eq!(gm.state(), State::Playing);
        assert!(gm.hud().is_empty());
    }

    #[test]
    fn a_click_selects_shift_adds_an_empty_click_clears_and_a_box_takes_both() {
        let (mut gm, mut session) = camera(true);
        let (scout, sentry) = (id(&session, "Scout"), id(&session, "Sentry"));
        assert!(
            click(
                &mut gm,
                &mut session,
                Input::MouseLeft,
                DVec3::new(5.0, 0.9, 0.0)
            )
            .is_empty()
        );
        assert_eq!(gm.selection().as_slice(), &[sentry]);
        assert!(gm.hud().text().contains("Selected 1: `Sentry`"));
        // A frame reads the panel: the character's row comes from gm.overview.
        frame(&mut gm, &mut session, 0.5);
        assert!(gm.hud().text().contains("order"), "{}", gm.hud().text());
        // Shift adds.
        shift(&mut gm, &mut session, true);
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        shift(&mut gm, &mut session, false);
        assert_eq!(gm.selection().as_slice(), &[sentry, scout]);
        // A ring round each, of overlay lines.
        let markers = gm.markers(session.current_world());
        assert_eq!(markers.len(), 2 * 16);
        assert!(markers.iter().all(|t| t.age_s == 0.0));
        // A box from above Scout to below Sentry takes both (a plain box replaces).
        let (a, b) = (
            pixel(&gm.camera().unwrap(), DVec3::new(-1.0, 3.0, 0.0), SIZE).unwrap(),
            pixel(&gm.camera().unwrap(), DVec3::new(6.0, -0.5, 0.0), SIZE).unwrap(),
        );
        let mut ctx = Ctx {
            session: &mut session,
            view: view(),
        };
        for (at, pressed) in [(a, true), (b, false)] {
            let _ = gm.handle(
                Event::Cursor {
                    x: at[0],
                    y: at[1],
                    width: SIZE[0],
                    height: SIZE[1],
                },
                &mut ctx,
            );
            let _ = gm.handle(Event::Button(Input::MouseLeft, pressed), &mut ctx);
        }
        assert_eq!(gm.selection().as_slice(), &[scout, sentry]);
        // A click on the sky clears.
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(2.5, 40.0, -60.0),
        );
        assert!(gm.selection().is_empty());
        assert!(gm.markers(session.current_world()).is_empty());
    }

    #[test]
    fn a_right_click_orders_the_selection_over_the_mesh_and_keys_give_the_other_orders() {
        let (mut gm, mut session) = camera(true);
        let (scout, sentry) = (id(&session, "Scout"), id(&session, "Sentry"));
        // Nothing selected: nothing is sent.
        click(
            &mut gm,
            &mut session,
            Input::MouseRight,
            DVec3::new(5.0, 0.0, 4.0),
        );
        assert!(!journal(&session).iter().any(|(c, _)| c == "gm.order"));
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(5.0, 0.9, 0.0),
        );
        shift(&mut gm, &mut session, true);
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        shift(&mut gm, &mut session, false);
        click(
            &mut gm,
            &mut session,
            Input::MouseRight,
            DVec3::new(5.0, 0.0, 4.0),
        );
        let (_, order) = journal(&session)
            .into_iter()
            .rev()
            .find(|(c, _)| c == "gm.order")
            .unwrap();
        // Sentry was chosen first: the command's list is the selection's order.
        assert_eq!(order["entity"], json!([sentry.0, scout.0]));
        assert_eq!(order["order"], "move");
        assert_eq!(order["point"], json!([5.0, 4.0]));
        assert_eq!(order["path"], "nav");
        // Hold, a formation, a patrol.
        key(&mut gm, &mut session, Command::Hold);
        key(&mut gm, &mut session, Command::Formation);
        let orders: Vec<Value> = journal(&session)
            .into_iter()
            .filter(|(c, _)| c == "gm.order")
            .map(|(_, p)| p)
            .collect();
        assert_eq!(orders[1]["order"], "hold");
        // A patrol of two clicks, sent with the confirm key.
        key(&mut gm, &mut session, Command::Patrol);
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(5.0, 0.0, 4.0),
        );
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.0, 4.0),
        );
        assert_eq!(
            gm.markers(session.current_world()).len(),
            2 * 16 + 2 * 16 + 1
        );
        assert!(key(&mut gm, &mut session, Command::Confirm).is_empty());
        let orders: Vec<Value> = journal(&session)
            .into_iter()
            .filter(|(c, _)| c == "gm.order")
            .map(|(_, p)| p)
            .collect();
        assert_eq!(orders[2]["order"], "patrol");
        assert_eq!(orders[2]["route"], json!([[5.0, 4.0], [0.0, 4.0]]));
        assert_eq!(orders[2]["formation"], "line");
        // Esc calls off what is being placed.
        key(&mut gm, &mut session, Command::Patrol);
        assert!(gm.hud().text().contains("Patrol: click the points"));
        gm.cancel(session.current_world());
        assert!(!gm.hud().text().contains("Patrol:"), "{}", gm.hud().text());
        assert!(gm.take_told().iter().any(|l| l.contains("called off")));
    }

    #[test]
    fn the_character_taken_over_is_played_until_given_back_or_gone() {
        let (mut gm, mut session) = camera(true);
        let (scout, sentry) = (id(&session, "Scout"), id(&session, "Sentry"));
        // Nobody selected: told so.
        assert!(key(&mut gm, &mut session, Command::TakeOver).is_empty());
        assert!(
            gm.take_told()
                .iter()
                .any(|l| l.contains("select a character"))
        );
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(5.0, 0.9, 0.0),
        );
        assert_eq!(
            key(&mut gm, &mut session, Command::TakeOver),
            [Effect::TakeOver(sentry)]
        );
        assert_eq!(gm.state(), State::TakenOver(sentry));
        assert!(!gm.pointer_is_free());
        assert!(gm.hud().text().contains("playing Sentry"));
        assert!(gm.markers(session.current_world()).is_empty());
        // The same key gives it back: the camera returns behind it.
        assert_eq!(
            key(&mut gm, &mut session, Command::TakeOver),
            [Effect::Released(sentry)]
        );
        assert_eq!(gm.state(), State::Camera);
        assert!(
            journal(&session)
                .iter()
                .any(|(c, p)| c == "sim.release" && p["entity"] == sentry.0)
        );
        // A character that is gone is let go by the next frame.
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        let _ = key(&mut gm, &mut session, Command::TakeOver);
        assert_eq!(gm.state(), State::TakenOver(scout));
        // F10 while it is played gives it back and returns to the window's own character.
        let _ = key(&mut gm, &mut session, Command::TakeOver);
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        let _ = key(&mut gm, &mut session, Command::TakeOver);
        assert_eq!(
            key(&mut gm, &mut session, Command::Toggle),
            [Effect::Released(scout), Effect::Resume]
        );
        assert_eq!(gm.state(), State::Playing);
        let _ = key(&mut gm, &mut session, Command::Toggle);
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(0.0, 0.9, 0.0),
        );
        let _ = key(&mut gm, &mut session, Command::TakeOver);
        assert_eq!(gm.state(), State::TakenOver(scout));
        session
            .run("entity.remove", &json!({ "id": scout.0 }))
            .unwrap();
        assert_eq!(frame(&mut gm, &mut session, 0.1), [Effect::Released(scout)]);
        assert_eq!(gm.state(), State::Camera);
    }

    #[test]
    fn the_rule_turned_off_ends_the_camera_and_releases_what_was_taken_over() {
        let (mut gm, mut session) = camera(true);
        let sentry = id(&session, "Sentry");
        click(
            &mut gm,
            &mut session,
            Input::MouseLeft,
            DVec3::new(5.0, 0.9, 0.0),
        );
        let _ = key(&mut gm, &mut session, Command::TakeOver);
        let mut ctx = Ctx {
            session: &mut session,
            view: view(),
        };
        assert_eq!(gm.set_enabled(false, &mut ctx), [Effect::Released(sentry)]);
        assert_eq!(gm.state(), State::Off);
        assert!(gm.hud().is_empty());
        // Told the same again: nothing happens.
        assert!(gm.set_enabled(false, &mut ctx).is_empty());
        assert_eq!(
            gm.set_enabled(true, &mut ctx),
            Vec::<Effect>::new(),
            "on again: playing, the camera is not put back up"
        );
        assert_eq!(gm.state(), State::Playing);
        // From the camera, the rule going off resumes the window's own.
        let _ = key(&mut gm, &mut session, Command::Toggle);
        let mut ctx = Ctx {
            session: &mut session,
            view: view(),
        };
        assert_eq!(gm.set_enabled(false, &mut ctx), [Effect::Resume]);
        assert_eq!(gm.state(), State::Off);
        // A restart keeps the rule as it stands: off is off.
        gm.restart();
        assert_eq!(gm.state(), State::Off);
        assert!(gm.set_enabled(true, &mut ctx).is_empty());
        gm.restart();
        assert_eq!(gm.state(), State::Playing, "on again: a restart plays");
        assert!(gm.selection().is_empty());
    }

    #[test]
    fn a_double_click_is_one_at_long_frames_too() {
        // The two presses are 300 ms apart, within the 350 of a double-click; at 170 ms frames
        // the mode hears of them 340 ms apart, or 510.
        let (mut gm, mut session) = camera(true);
        gm.look_from(DVec3::new(0.0, 60.0, 8.0), DVec3::ZERO);
        let point = DVec3::new(3.0, 0.0, 0.0);
        gm.happened(Seen::handed_over(170.0, None));
        click(&mut gm, &mut session, Input::MouseLeft, point);
        for _ in 0..3 {
            frame(&mut gm, &mut session, 0.17);
        }
        assert!(gm.last_press.is_some());
        gm.happened(Seen::handed_over(170.0, None));
        let _ = gm.handle(
            Event::Button(Input::MouseLeft, true),
            &mut Ctx {
                session: &mut session,
                view: view(),
            },
        );
        assert!(gm.zoom_at.is_some(), "the second press of a double-click");
    }

    #[test]
    fn hostile_inputs_move_and_select_nothing() {
        let (mut gm, mut session) = camera(true);
        let before = gm.camera().unwrap();
        let mut ctx = Ctx {
            session: &mut session,
            view: view(),
        };
        let _ = gm.handle(
            Event::Cursor {
                x: f64::NAN,
                y: 0.0,
                width: SIZE[0],
                height: SIZE[1],
            },
            &mut ctx,
        );
        let _ = gm.handle(
            Event::Cursor {
                x: 10.0,
                y: 10.0,
                width: 0.0,
                height: f64::INFINITY,
            },
            &mut ctx,
        );
        // No pointer: a click selects nothing and orders nobody.
        let _ = gm.handle(Event::Button(Input::MouseLeft, true), &mut ctx);
        let _ = gm.handle(Event::Button(Input::MouseLeft, false), &mut ctx);
        assert!(gm.selection().is_empty());
        let _ = gm.handle(
            Event::Frame(Flight {
                dt_s: f64::NAN,
                forward: f64::NAN,
                right: f64::INFINITY,
                up: -5.0,
                fast: true,
            }),
            &mut ctx,
        );
        let _ = gm.handle(Event::Motion(f64::NAN, 1e9), &mut ctx);
        let _ = gm.handle(Event::Wheel(true), &mut ctx);
        assert_eq!(gm.camera().unwrap().position, before.position);
        // Putting the camera nowhere does nothing; the buttons let go end a drag.
        gm.look_from(DVec3::new(f64::NAN, 0.0, 0.0), DVec3::ZERO);
        assert_eq!(gm.camera().unwrap().position, before.position);
        let _ = gm.handle(Event::Button(Input::MouseRight, true), &mut ctx);
        assert!(gm.is_looking());
        gm.release_all();
        assert!(!gm.is_looking());
        let _ = gm.handle(Event::Button(Input::MouseRight, false), &mut ctx);
        assert!(!journal(&session).iter().any(|(c, _)| c == "gm.order"));
    }
}
