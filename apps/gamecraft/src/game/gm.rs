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
#[cfg(not(target_arch = "wasm32"))]
use super::tiles::{Handle, TILE_PX, Tile, TilePictures};
use crate::input::InputRecord;
use gamecraft_automation::Host;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_automation::Pictures;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_engine::PrefabShot;
use gamecraft_engine::controls::{Input, Seen};
use gamecraft_gm::{
    Command, Ctx, Effect, Event, Flight, Gm, KeyCaps, MODE, State, actions, install,
};
use gamecraft_math::DVec3;
use gamecraft_render::menu::EguiMeasure;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_render::model::Rgba;
use gamecraft_render::overlay::OverlayFrame;
use gamecraft_render::panel::PanelFrame;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_render::panel::PanelRowKind;
use gamecraft_render::{Camera, Tracer};
use gamecraft_world::{CameraLook, EntityId, World};
#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::rc::Rc;

/// A camera the mode reads nothing of: where a context is needed and the window's view is not
/// (a frame, a mouse button). The mode puts its own camera up from the window's view only on
/// a command ([`Game::gm_fired`]).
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
    /// The revision of the controls the key caps were handed over at ([`KeyCaps`]): the chips
    /// show the keys as they are bound now.
    keys_at: Option<u64>,
    /// The pictures of the catalog's tiles ([`super::tiles`]): asked for by the game, drawn
    /// by the view, one a frame, kept by what the prefab is. A page draws no still: its tiles
    /// keep their glyphs.
    #[cfg(not(target_arch = "wasm32"))]
    tiles: Rc<RefCell<TilePictures>>,
}

impl Mode {
    /// The mode as the world's rule leaves it: playing, or off.
    pub(super) fn new(host: &Host) -> Mode {
        Mode {
            gm: Gm::new(host.session().current_world().view.game_master),
            driven: None,
            own_facing: None,
            cursor: None,
            keys_at: None,
            #[cfg(not(target_arch = "wasm32"))]
            tiles: Rc::new(RefCell::new(TilePictures::default())),
        }
    }

    /// The window's pictures for its host, on a native window: the tiles' cache
    /// ([`Handle`]), which draws a prefab alone and no world on request. `None` on the page:
    /// a page draws no still (the catalog there keeps the glyphs of its tiles).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn pictures(&self) -> Option<Box<dyn Pictures>> {
        Some(Box::new(Handle(Rc::clone(&self.tiles))))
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
        // What the screen shows of the host: the keys as they are bound now (the chips and
        // the keys panel), the player's text size, and whether the window is paused.
        let revision = self.host.controls().revision();
        if self.gm.keys_at != Some(revision) {
            self.gm.gm.set_key_labels(KeyCaps::of(self.host.controls()));
            // The order bar springs at the controls' hold, as the layers give it.
            self.gm
                .gm
                .set_hold_s(self.host.controls().hold_ms() / 1000.0);
            self.gm.keys_at = Some(revision);
        }
        let settings = self.host.session().settings();
        self.gm.gm.set_text_scale(settings.ui_scale);
        self.gm.gm.set_paused(self.paused);
        // The badges draw the side of the character the window plays as the player's, and
        // the sides panel lists that side first.
        let player = self.gm_driven().or_else(|| self.player());
        self.gm.gm.set_player(player);
        self.gm.gm.set_players_side(player);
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

    /// When the events that come next happened, since the last frame ([`Game::happened`]).
    pub(super) fn gm_happened(&mut self, seen: Seen) {
        self.gm.gm.happened(seen);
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
        if self.behind_the_screen() {
            return;
        }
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

    /// Characters typed: into the text field of the menu that is focused, else a marker's
    /// text on the map, else the search of the list of prefabs, while it is open.
    pub fn text(&mut self, text: &str) {
        if self.behind_the_screen() {
            return;
        }
        if self.menu_text(text) || self.map_text(text) {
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

    /// The text of the mode's screen for the page's corner, empty when the mode shows
    /// nothing: the title, the strips, the panels' lines and the journal line. A native
    /// window carries the title in its title bar and tells the rest on its console when it
    /// changes; the picture has the screen itself ([`Game::gm_panels`]).
    pub fn hud_text(&self) -> String {
        self.gm.gm.hud().text()
    }

    /// The fonts the game master's screen measures its words with: the renderer's context,
    /// as [`Game::apply_fonts`] hands it over with the menu's.
    pub(crate) fn set_gm_measure(&mut self, measure: EguiMeasure) {
        self.gm.gm.set_measure(measure);
    }

    /// The fonts the game master's screen measures its words with ([`Game::apply_fonts`]):
    /// what a host needs to lay the panels' parts out as the screen does.
    pub fn gm_measure(&self) -> EguiMeasure {
        self.gm.gm.measure()
    }

    /// The mode's screen on a picture of `width` x `height` pixels, with the cursor in the
    /// picture's pixels ([`gamecraft_gm::Gm::panels`]): the top strip, the chips, the journal
    /// line, the take-back chips, the left panel and, while it is shown, the catalog, every
    /// word in the language in use. `None` while the free camera is not up: then the picture
    /// has no panel and the player's own HUD stands in the screen's place.
    pub fn gm_panels(&self, width: u32, height: u32) -> Option<PanelFrame> {
        let size = [f64::from(width.max(1)), f64::from(height.max(1))];
        let pointer = self.gm.cursor.and_then(|([x, y], [w, h])| {
            (w > 0.0 && h > 0.0).then(|| [x / w * size[0], y / h * size[1]])
        });
        let session = self.host.session();
        let frame = self
            .gm
            .gm
            .panels(session.current_world(), size, pointer, &session.texts());
        // A tile whose picture is drawn names it; the rest keep their glyph.
        #[cfg(not(target_arch = "wasm32"))]
        let frame = self.gm_tile_images(frame);
        frame
    }

    /// The panels with every tile naming the picture the window drew of its prefab, when it
    /// did: by prefab id and content hash ([`super::tiles`]).
    #[cfg(not(target_arch = "wasm32"))]
    fn gm_tile_images(&self, mut frame: Option<PanelFrame>) -> Option<PanelFrame> {
        let session = self.host.session();
        let world = session.current_world();
        let tiles = self.gm.tiles.borrow();
        if let Some(frame) = frame.as_mut() {
            for row in frame.panels.iter_mut().flat_map(|p| p.rows.iter_mut()) {
                if let PanelRowKind::Tile { image, .. } = &mut row.kind
                    && image.is_empty()
                    && let Some(id) = row.id.strip_prefix("prefab:")
                {
                    let content = gamecraft_engine::prefab_content(world, id);
                    if let Some(tile) = tiles.tile(id, content, TILE_PX) {
                        *image = tile.path.clone();
                    }
                }
            }
        }
        frame
    }

    /// The next tile the view draws this frame ([`super::tiles`]): the catalog's tiles that
    /// have no picture yet are asked for, and the oldest ask is given. `None` when every tile
    /// shown is drawn (or the catalog is closed).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_to_draw(&mut self) -> Option<PrefabShot> {
        if !self.gm.gm.state().is_camera() {
            return None;
        }
        let mut missing: Vec<(String, u64)> = Vec::new();
        {
            let session = self.host.session();
            let world = session.current_world();
            let tiles = self.gm.tiles.borrow();
            if let Some(frame) = self.gm.gm.catalog_panel(
                self.gm_screen_size(),
                self.gm_pointer(self.gm_screen_size()),
                &session.texts(),
            ) {
                for row in frame.panels.iter().flat_map(|p| p.rows.iter()) {
                    if let PanelRowKind::Tile { .. } = &row.kind
                        && let Some(id) = row.id.strip_prefix("prefab:")
                    {
                        let content = gamecraft_engine::prefab_content(world, id);
                        if tiles.tile(id, content, TILE_PX).is_none() {
                            missing.push((id.to_string(), content));
                        }
                    }
                }
            }
        }
        let session = self.host.session();
        let mut tiles = self.gm.tiles.borrow_mut();
        for (id, _content) in missing {
            if let Ok(shot) = session.prefab_shot(&id, TILE_PX, 0.0) {
                tiles.ask(shot);
            }
        }
        tiles.take_asked()
    }

    /// The size of the picture as last told to the mode, pixels.
    #[cfg(not(target_arch = "wasm32"))]
    fn gm_screen_size(&self) -> [f64; 2] {
        self.gm.cursor.map_or([960.0, 540.0], |(_, [w, h])| {
            [
                if w > 0.0 { w } else { 960.0 },
                if h > 0.0 { h } else { 540.0 },
            ]
        })
    }

    /// The cursor in the picture's pixels, as the panels are laid out with.
    #[cfg(not(target_arch = "wasm32"))]
    fn gm_pointer(&self, size: [f64; 2]) -> Option<[f64; 2]> {
        self.gm.cursor.and_then(|([x, y], [w, h])| {
            (w > 0.0 && h > 0.0).then(|| [x / w * size[0], y / h * size[1]])
        })
    }

    /// What the view drew of a tile's shot: kept by what the prefab is.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_drawn(&mut self, shot: &PrefabShot, rgba: Rgba) -> Option<Rc<Tile>> {
        if !self.gm.gm.state().is_camera() {
            return None;
        }
        Some(self.gm.tiles.borrow_mut().keep(shot, rgba))
    }

    /// A tile the view could not draw.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_failed(&mut self, shot: &PrefabShot) {
        self.gm.tiles.borrow_mut().failed(shot);
    }

    /// How many pictures of the catalog's tiles are drawn, for a test or a tool.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn gm_tiles_drawn(&self) -> usize {
        self.gm.tiles.borrow().drawn_count()
    }

    /// None: a page draws no still.
    #[cfg(target_arch = "wasm32")]
    pub fn gm_tiles_drawn(&self) -> usize {
        0
    }

    /// The pixels of the tile whose picture is known as `path` ([`super::tiles::tile_path`]),
    /// when it is drawn.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_pixels(&self, path: &str) -> Option<Rgba> {
        let tiles = self.gm.tiles.borrow();
        tiles
            .drawn()
            .find_map(|(_, tile)| (tile.path == path).then(|| tile.rgba.clone()))
    }

    /// Whether the game master directs now, the free camera up: the screen's panels then
    /// stand in the player's HUD's place in the picture.
    pub fn gm_directing(&self) -> bool {
        self.gm.gm.state().is_camera()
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
