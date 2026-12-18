//! The window's side of the game master's mode: the hook that keeps the window's own code
//! thin. The mode itself (`gamecraft-gm`, an extension a game turns on with its `view` rule's
//! `game_master`) keeps the state, the picking, the orders and the text; the game feeds it
//! what the window gets (keys through the controls' map, the mouse, frame time) and does what
//! it answers ([`Effect`]: follow and drive a character it took over, give it back, resume the
//! window's own camera), and the view draws what it asks ([`Game::gm_markers`], and the badges
//! over the characters in view through [`Game::gm_overlay`]). Nothing of
//! the mode is simulation state: every order is a command on the session, so the journal has
//! it. Without the cargo feature `game-master` the same hooks do nothing (`no_gm.rs`).

use super::Game;
use crate::input::InputRecord;
use gamecraft_automation::Host;
use gamecraft_engine::controls::Input;
use gamecraft_gm::{Command, Ctx, Effect, Event, Flight, Gm, MODE, State, actions, install};
use gamecraft_math::DVec3;
use gamecraft_render::overlay::OverlayFrame;
use gamecraft_render::panel::PanelFrame;
use gamecraft_render::{Camera, Tracer};
use gamecraft_world::{CameraLook, EntityId, World};

/// A camera the mode reads nothing of: where a context is needed and the window's view is not
/// (a frame, a mouse button). The mode puts its own camera up from the window's view only on
/// a command ([`Game::gm_fired`]).
/// Most characters of a line of the panel in the picture (the HUD's own cap is 64).
const PANEL_LINE_CHARS: usize = 46;
/// Most lines of the panel in the picture.
const PANEL_MAX_LINES: usize = 34;
/// Where the panel starts, and how far its lines are apart, shares of the frame's height.
const PANEL_LEFT: f64 = 0.012;
const PANEL_TOP: f64 = 0.02;
const PANEL_LINE_STEP: f64 = 0.027;
/// The height of the panel's capitals, a share of the frame's height.
const PANEL_TEXT_SIZE: f64 = 0.015;

const NO_VIEW: Camera = Camera {
    position: [0.0; 3],
    target: [0.0, 0.0, -1.0],
    fov_y_deg: 60.0,
};

/// The mode as the game holds it: the mode's own state, and the character it plays.
pub struct Mode {
    /// The mode.
    gm: Gm,
    /// The character the mode took over: the window follows and drives it as its own while
    /// it is played ([`Game::player`]).
    driven: Option<EntityId>,
    /// Where the window's own character faced and aimed when the mode took a character over:
    /// (yaw, pitch) in degrees, put back when that character is given back, so the take-over
    /// does not turn the window's own.
    own_facing: Option<(f64, f64)>,
    /// The cursor and the window's size as last told, in the window's own pixels: the panels
    /// light the row under it.
    cursor: Option<([f64; 2], [f64; 2])>,
}

impl Mode {
    /// The mode as the world's rule leaves it: playing, or off.
    pub(super) fn new(host: &Host) -> Mode {
        Mode {
            gm: Gm::new(host.session().current_world().view.game_master),
            driven: None,
            own_facing: None,
            cursor: None,
        }
    }
}

impl Game {
    /// Whether the window joined a server: the mode acts on the window's own session, which
    /// is then the server's world shown, so it stays off while the window is joined (the
    /// commands of a game master go to the server over the control channel instead).
    fn gm_joined(&self) -> bool {
        self.own.is_some()
    }

    /// Binds the mode's keys as the world's rule stands (the layer of the mode in the host's
    /// action map, under the packs' and the user's): a world without the game master binds
    /// nothing of its keys. The game calls it at each start; a rule that changes afterwards
    /// is honoured at the next frame ([`Game::gm_begin`]).
    pub(super) fn gm_install(&mut self) {
        let on = self.host.session().current_world().view.game_master;
        if self.host.controls().mode(MODE).is_some() != on {
            install(self.host.controls_mut(), on);
        }
    }

    /// A new start of the simulation: the mode plays again, the camera, the selection and the
    /// character taken over are forgotten, and the rule is honoured as it stands.
    pub(super) fn gm_restart(&mut self) {
        self.gm.gm.restart();
        self.gm.driven = None;
        self.gm.own_facing = None;
        self.gm_sync_rule();
    }

    /// The start of a frame: the world's rule, then the frame of the mode (the camera flies as
    /// the keys are held and stays over the ground, the panel is read now and then).
    pub(super) fn gm_begin(&mut self, frame_s: f64) {
        self.gm_sync_rule();
        if self.gm_joined() || !self.gm.gm.state().is_on() {
            return;
        }
        // The badges draw the side of the character the window plays as the player's.
        let player = self.gm_driven().or_else(|| self.player());
        self.gm.gm.set_player(player);
        let flight = Flight {
            dt_s: frame_s,
            // The camera reuses the walking keys: whoever moved the character flies it.
            forward: self.controls.axis("move_forward"),
            right: self.controls.axis("move_right"),
            up: f64::from(self.controls.held(actions::UP))
                - f64::from(self.controls.held(actions::DOWN)),
            fast: self.controls.held("run"),
        };
        let effects = {
            let session = self.host.session_mut();
            let mut ctx = Ctx {
                session,
                view: NO_VIEW,
            };
            self.gm.gm.handle(Event::Frame(flight), &mut ctx)
        };
        self.gm_apply(effects);
        self.gm_told();
    }

    /// Does what the mode's actions that fired ask: the keys of its layer, as the controls'
    /// map binds them (F10, the orders, the list). Called where the window's own actions are,
    /// after every input.
    pub(super) fn gm_fired(&mut self) {
        let fired = self.controls.take_mode_fired();
        if self.gm_joined() || fired.is_empty() {
            return;
        }
        for id in fired {
            let Some(command) = Command::of(&id) else {
                continue;
            };
            // The window's view: F10 starts the free camera where the window looked.
            let view = self.camera(self.aspect.get());
            let effects = {
                let session = self.host.session_mut();
                let mut ctx = Ctx { session, view };
                self.gm.gm.handle(Event::Command(command), &mut ctx)
            };
            if self.map_open() && self.gm.gm.state().is_camera() {
                self.map_close();
            }
            self.gm_apply(effects);
        }
        self.gm_told();
    }

    /// A mouse button or a Shift key went down or up: the mode keeps track of its own mouse (a
    /// click selects, the right button looks and orders) and of Shift.
    pub(super) fn gm_input(&mut self, input: Input, pressed: bool) {
        if self.gm_joined() || !self.gm.gm.state().is_on() {
            return;
        }
        let effects = {
            let session = self.host.session_mut();
            let mut ctx = Ctx {
                session,
                view: NO_VIEW,
            };
            self.gm.gm.handle(Event::Button(input, pressed), &mut ctx)
        };
        self.gm_apply(effects);
        self.gm_told();
    }

    /// One notch of the wheel: the camera's speed, or the choice in the list of prefabs.
    pub(super) fn gm_wheel(&mut self, up: bool) {
        if self.gm_joined() || !self.gm.gm.state().is_camera() {
            return;
        }
        let effects = {
            let session = self.host.session_mut();
            let mut ctx = Ctx {
                session,
                view: NO_VIEW,
            };
            self.gm.gm.handle(Event::Wheel(up), &mut ctx)
        };
        self.gm_apply(effects);
        self.gm_told();
    }

    /// The mouse moved while the pointer is locked, by `dx`, `dy` pixels. Whether the mode's
    /// camera took it (the right button is held in it): the player's view then does not turn.
    pub(super) fn gm_look(&mut self, dx: f64, dy: f64) -> bool {
        if self.gm_joined() || !self.gm.gm.is_looking() {
            return false;
        }
        let effects = {
            let session = self.host.session_mut();
            let mut ctx = Ctx {
                session,
                view: NO_VIEW,
            };
            self.gm.gm.handle(Event::Motion(dx, dy), &mut ctx)
        };
        self.gm_apply(effects);
        true
    }

    /// Esc, as the window's `release` action fires it: what was being placed is called off.
    pub(super) fn gm_cancel(&mut self) {
        self.gm.gm.cancel(self.host.session().current_world());
        self.gm_told();
    }

    /// The window lost the mouse or the focus: the buttons the mode tracks are let go.
    pub(super) fn gm_release_mouse(&mut self) {
        self.gm.gm.release_all();
    }

    /// The mode's free camera while it is up.
    pub(super) fn gm_camera(&self) -> Option<Camera> {
        self.gm.gm.camera()
    }

    /// The title of the mode's panel, when it has one: the window's title carries it.
    pub(super) fn gm_title(&self) -> Option<&str> {
        (!self.gm.gm.hud().title.is_empty()).then_some(self.gm.gm.hud().title.as_str())
    }

    /// The character the mode took over, if any: the window's player then.
    pub(super) fn gm_driven(&self) -> Option<EntityId> {
        self.gm.driven
    }

    /// The record the window's own character is given instead of the controls' while the free
    /// camera is up and the keys fly it: standing still.
    pub(super) fn gm_record(&self) -> Option<InputRecord> {
        (self.gm.gm.state() == State::Camera)
            .then(|| InputRecord::parked(self.controls.yaw_deg(), self.controls.driving()))
    }

    /// Whether the mode's search is typed into: the keys are the search's then, and the
    /// window's own actions wait for it ([`Game::acted`]).
    pub(super) fn gm_typing(&self) -> bool {
        self.gm.gm.is_typing()
    }

    /// Does what the mode asks of the window.
    fn gm_apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::TakeOver(id) => {
                    self.gm.driven = Some(id);
                    // Driven as the window's own from rest, facing where the character faces.
                    self.sent = None;
                    // Where the window's own character looked is kept for its return.
                    self.gm.own_facing = Some((self.controls.yaw_deg(), self.controls.pitch_deg()));
                    if let Some(entity) = self.host.session().current_world().entity(id) {
                        self.controls.face(entity.rotation_y_deg);
                    }
                }
                Effect::Released(id) => {
                    if self.gm.driven == Some(id) {
                        self.gm.driven = None;
                        self.gm_stand_still(id);
                    }
                    self.sent = None;
                    self.gm_resume_facing();
                }
                Effect::Resume => {
                    self.gm.driven = None;
                    self.sent = None;
                    self.gm_resume_facing();
                }
            }
        }
    }

    /// A character the mode gives back without a behaviour of its own is asked to stand still
    /// where it stands: the input it was given holds until another replaces it (`sim.input`),
    /// and `sim.release` only hands a character with a behaviour back to it, so nothing else
    /// would stop it walking. One with a behaviour is left alone: its behaviour decides again
    /// from the next tick, and an input after the release would take it over again.
    fn gm_stand_still(&mut self, id: EntityId) {
        let still = self
            .host
            .session()
            .current_world()
            .entity(id)
            .filter(|e| e.character().is_some() && e.behaviour().is_none())
            .map(|e| e.rotation_y_deg);
        let Some(yaw_deg) = still else {
            return;
        };
        // One taken over in a driver's seat drives on at rest: the vehicle's shares go with it.
        let driving = self.drives(id);
        if let Err(e) = InputRecord::parked(yaw_deg, driving).send(self.host.session_mut(), id) {
            self.error(e);
        }
    }

    /// The window's own character faces and aims where it did before the take-over.
    fn gm_resume_facing(&mut self) {
        if let Some((yaw_deg, pitch_deg)) = self.gm.own_facing.take() {
            self.controls.face_towards(yaw_deg, pitch_deg);
        }
    }

    /// The lines the mode tells go to the window's console.
    fn gm_told(&mut self) {
        let lines = self.gm.gm.take_told();
        if !lines.is_empty() {
            self.told.extend(lines);
        }
    }

    /// Honours the world's rule as it stands now (`view.set` over a control line, another world
    /// opened): the mode is on or off from now, and its layer of the controls goes with that.
    fn gm_sync_rule(&mut self) {
        let on = self.host.session().current_world().view.game_master;
        if on == self.gm.gm.state().is_on() {
            return;
        }
        let effects = {
            let session = self.host.session_mut();
            let mut ctx = Ctx {
                session,
                view: NO_VIEW,
            };
            self.gm.gm.set_enabled(on, &mut ctx)
        };
        install(self.host.controls_mut(), on);
        self.gm_apply(effects);
        self.gm_told();
    }

    // ---- what the window and the view ask of the game ----

    /// The game master's mode, when the window has it (the cargo feature `game-master`): its
    /// state, its camera, its selection. For a test or a tool that reads along.
    pub fn game_master(&self) -> Option<&Gm> {
        Some(&self.gm.gm)
    }

    /// The same, to change what the player chooses of it (whether the badges are shown).
    pub fn game_master_mut(&mut self) -> Option<&mut Gm> {
        Some(&mut self.gm.gm)
    }

    /// Puts the free camera at `position`, looking at `target`, where the camera is up: for a
    /// test or a tool that wants it over the map instead of flying there. Nothing moves when
    /// the camera is not up.
    pub fn place_free_camera(&mut self, position: DVec3, target: DVec3) {
        self.gm.gm.look_from(position, target);
    }

    /// The cursor is at (`x`, `y`) pixels from the window's top-left corner, in a window of
    /// `width` by `height` pixels. The mode's camera state is the one state of the window
    /// where the pointer is free: it clicks and drags the world there, and while the right
    /// button is held the cursor's own motion turns the camera (on a platform that does not
    /// lock the pointer).
    pub fn cursor(&mut self, x: f64, y: f64, width: f64, height: f64) {
        self.inventory_cursor(x, y, width, height);
        self.menu_cursor(x, y, width, height);
        if self.map_open() {
            self.map_cursor(x, y, width, height);
            return;
        }
        if !self.gm.gm.state().is_camera() {
            return;
        }
        self.gm.cursor = [x, y, width, height]
            .iter()
            .all(|v| v.is_finite())
            .then_some(([x, y], [width, height]));
        let effects = {
            let session = self.host.session_mut();
            let mut ctx = Ctx {
                session,
                view: NO_VIEW,
            };
            self.gm.gm.handle(
                Event::Cursor {
                    x,
                    y,
                    width,
                    height,
                },
                &mut ctx,
            )
        };
        self.gm_apply(effects);
        self.gm_told();
    }

    /// Characters typed (the search of the list of prefabs, while it is open).
    pub fn text(&mut self, text: &str) {
        if self.map_text(text) {
            return;
        }
        if !self.gm.gm.is_typing() {
            return;
        }
        let effects = {
            let session = self.host.session_mut();
            let mut ctx = Ctx {
                session,
                view: NO_VIEW,
            };
            self.gm.gm.handle(Event::Text(text.to_string()), &mut ctx)
        };
        self.gm_apply(effects);
        self.gm_told();
    }

    /// Whether the pointer is the mode's to click the world with (the free camera is up), or
    /// nobody's to turn a view with: a camera that takes no look leaves it free
    /// ([`Game::camera_look`]). The window then does not lock it on a click.
    pub fn pointer_is_free(&self) -> bool {
        self.map_open()
            || self.inventory_open()
            || self.menu_open()
            || self.gm.gm.pointer_is_free()
            || self.camera_look() == CameraLook::None
    }

    /// Whether the mode looks with the mouse now (the right button is held in the free
    /// camera): the platform that can keeps the cursor inside the window meanwhile, so a long
    /// drag does not leave it.
    pub fn pointer_confined(&self) -> bool {
        self.map_dragging() || self.gm.gm.is_looking()
    }

    /// The text of the mode's panel (its title first) for the page's corner, empty when the
    /// mode shows nothing. A native window carries the title in its title bar and tells the
    /// rest on its console when it changes; the picture has it too ([`Game::gm_hud_frame`]).
    pub fn hud_text(&self) -> String {
        self.gm.gm.hud().text()
    }

    /// The mode's panel as a HUD of the window's own: its title, the selection, the open
    /// panel's rows and the keys, as lines of text down the left of the picture, in the place
    /// of the player's HUD while the game master's camera is up (the character is parked).
    /// `width` x `height` is the picture: while the catalog stands at the left too
    /// ([`Game::gm_panels`]), the lines start to the right of it. `None` while the mode shows
    /// nothing.
    pub fn gm_hud_frame(&self, width: u32, height: u32) -> Option<gamecraft_render::hud::HudFrame> {
        use gamecraft_project::hud::{Anchor, Kind, Profile, Shown, Widget, Words};
        if !self.gm.gm.state().is_camera() {
            return None;
        }
        let lines = self.gm.gm.hud().wrapped(PANEL_LINE_CHARS, PANEL_MAX_LINES);
        if lines.is_empty() {
            return None;
        }
        let left = self.gm_text_left(width, height);
        let mut widgets = Vec::with_capacity(lines.len());
        let mut shown = Vec::with_capacity(lines.len());
        for (index, line) in lines.into_iter().enumerate() {
            widgets.push(Widget {
                kind: Kind::Text {
                    format: None,
                    bands: Vec::new(),
                    color: [1.0; 4],
                    // The window's own words, not a pack's: white under every palette.
                    role: None,
                    backing: Some([0.0, 0.0, 0.0, 0.6]),
                },
                anchor: Anchor::TopLeft,
                offset: [left, PANEL_TOP + PANEL_LINE_STEP * index as f64],
                size: PANEL_TEXT_SIZE,
                bind: None,
                when: None,
                views: Vec::new(),
            });
            shown.push(Shown {
                index,
                kind: "text",
                bind: None,
                value: serde_json::Value::Null,
                text: Some(line),
                text_key: None,
                image: None,
                strength: None,
                key: None,
                points: Vec::new(),
                lines: Vec::new(),
                drawn: true,
            });
        }
        Some(gamecraft_render::hud::HudFrame {
            profile: std::sync::Arc::new(Profile {
                id: "game-master".into(),
                // The window's own words, as the panel's.
                name: Words::Literal("Game master".into()),
                inventory_rounds: false,
                widgets,
            }),
            shown,
        })
    }

    /// Where the lines of text start, a share of the picture's height: at the left, or one
    /// [`PANEL_LEFT`] to the right of the catalog's panel while it is shown. A HUD's offsets
    /// are shares of the frame's height, on both axes (`gamecraft_project::hud`).
    fn gm_text_left(&self, width: u32, height: u32) -> f64 {
        let height = f64::from(height.max(1));
        self.gm
            .gm
            .catalog_panel([f64::from(width.max(1)), height], None)
            .and_then(|catalog| {
                catalog
                    .panels
                    .iter()
                    .map(|panel| f64::from(panel.area.x + panel.area.w))
                    .reduce(f64::max)
            })
            .map_or(PANEL_LEFT, |right| {
                (right / height + PANEL_LEFT).max(PANEL_LEFT)
            })
    }

    /// The mode's panels (the catalog of what can be placed) on a picture of `width` x
    /// `height` pixels, with the cursor in the picture's pixels; `None` while it shows none.
    pub fn gm_panels(&self, width: u32, height: u32) -> Option<PanelFrame> {
        let size = [f64::from(width.max(1)), f64::from(height.max(1))];
        let pointer = self.gm.cursor.and_then(|([x, y], [w, h])| {
            (w > 0.0 && h > 0.0).then(|| [x / w * size[0], y / h * size[1]])
        });
        self.gm.gm.catalog_panel(size, pointer)
    }

    /// What the mode draws over the world, with the renderer's overlay lines: a ring round
    /// each selected entity, the ghost of the prefab to place, the points of a patrol being
    /// placed. `shown` is the world as the window shows it (the poses between two ticks).
    pub fn gm_markers(&self, shown: &World) -> Vec<Tracer> {
        self.gm.gm.markers(shown)
    }

    /// The mode's badges over the characters in view and their lines (the groups' boxes, the
    /// outline of what the pointer rests on) on a picture of `width` x `height` pixels, with
    /// the player's text size and language; `None` while the camera is down or nothing is to
    /// draw. `shown` is the world as the window shows it, as for [`Game::gm_markers`].
    pub fn gm_overlay(&self, shown: &World, width: u32, height: u32) -> Option<OverlayFrame> {
        let session = self.host.session();
        let size = [f64::from(width.max(1)), f64::from(height.max(1))];
        let settings = session.settings();
        let texts = session.texts();
        let ui_scale = gamecraft_render::Theme::new(settings.palette, settings.ui_scale).ui_scale;
        let frame = self.gm.gm.overlay(shown, size, ui_scale, &texts);
        (!frame.is_empty()).then_some(frame)
    }
}
