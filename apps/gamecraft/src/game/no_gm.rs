//! The window without the game master's mode (the cargo feature `game-master` off): the same
//! hooks as `gm.rs`, doing nothing, so `game.rs` reads the same either way. A world's
//! `view.game_master` is then ignored: nothing of the mode is compiled in.

use super::Game;
use crate::input::InputRecord;
use gamecraft_automation::Host;
use gamecraft_engine::controls::{Input, Seen};
use gamecraft_math::DVec3;
use gamecraft_render::menu::EguiMeasure;
use gamecraft_render::{Camera, Tracer};
use gamecraft_world::{CameraLook, EntityId, World};

/// The mode the game does not have.
pub struct Mode;

impl Mode {
    /// Nothing.
    pub(super) fn new(_host: &Host) -> Mode {
        Mode
    }

    /// No pictures: no catalog to give tiles.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn pictures(&self) -> Option<Box<dyn gamecraft_automation::Pictures>> {
        None
    }
}

impl Game {
    /// Nothing is bound.
    pub(super) fn gm_install(&mut self) {}

    /// Nothing.
    pub(super) fn gm_restart(&mut self) {}

    /// Nothing.
    pub(super) fn gm_begin(&mut self, _frame_s: f64) {}

    /// Nothing fired.
    pub(super) fn gm_fired(&mut self) {}

    /// Nothing.
    pub(super) fn gm_happened(&mut self, _seen: Seen) {}

    pub(super) fn gm_input(&mut self, _input: Input, _pressed: bool) {}

    /// Nothing.
    pub(super) fn gm_wheel(&mut self, _up: bool) {}

    /// Nothing looks: the player's view turns.
    pub(super) fn gm_look(&mut self, _dx: f64, _dy: f64) -> bool {
        false
    }

    /// Nothing.
    pub(super) fn gm_cancel(&mut self) {}

    /// Nothing.
    pub(super) fn gm_release_mouse(&mut self) {}

    /// No free camera.
    pub(super) fn gm_camera(&self) -> Option<Camera> {
        None
    }

    /// No title.
    pub(super) fn gm_title(&self) -> Option<&str> {
        None
    }

    /// Nobody is taken over.
    pub(super) fn gm_driven(&self) -> Option<EntityId> {
        None
    }

    /// The controls' record stands.
    pub(super) fn gm_record(&self) -> Option<InputRecord> {
        None
    }

    /// Nothing is typed into a search.
    pub(super) fn gm_typing(&self) -> bool {
        false
    }

    /// No mode.
    pub fn game_master(&self) -> Option<&std::convert::Infallible> {
        None
    }

    /// No mode.
    pub fn game_master_mut(&mut self) -> Option<&mut std::convert::Infallible> {
        None
    }

    /// Nothing moves.
    pub fn place_free_camera(&mut self, _position: DVec3, _target: DVec3) {}

    /// Nothing of the mode's: the map screen has the cursor while it is open.
    pub fn cursor(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if self.behind_the_screen() {
            return;
        }
        self.inventory_cursor(x, y, width, height);
        self.menu_cursor(x, y, width, height);
        self.map_cursor(x, y, width, height);
    }

    /// Nothing of the mode's: a marker's text typed on the map is the map's, and a text
    /// field of the menu's the menu's.
    pub fn text(&mut self, text: &str) {
        if self.behind_the_screen() {
            return;
        }
        if !self.menu_text(text) {
            self.map_text(text);
        }
    }

    /// The pointer is the map screen's while it is open, or nobody's to turn a view with: a
    /// camera that takes no look leaves it free ([`Game::camera_look`]).
    pub fn pointer_is_free(&self) -> bool {
        self.map_open()
            || self.inventory_open()
            || self.menu_open()
            || self.camera_look() == CameraLook::None
    }

    /// While the map screen drags something; never the mode's.
    pub fn pointer_confined(&self) -> bool {
        self.map_dragging()
    }

    /// No text.
    pub fn hud_text(&self) -> String {
        String::new()
    }

    /// Nothing measures without the mode.
    pub(crate) fn set_gm_measure(&mut self, _measure: EguiMeasure) {}

    /// The engine's own fonts: no mode hands over the renderer's.
    pub fn gm_measure(&self) -> EguiMeasure {
        EguiMeasure::default()
    }

    /// Never: no mode, no screen.
    pub fn gm_directing(&self) -> bool {
        false
    }

    /// The mode's panels: none without the mode.
    pub fn gm_panels(
        &self,
        _width: u32,
        _height: u32,
    ) -> Option<gamecraft_render::panel::PanelFrame> {
        None
    }

    /// Nothing is drawn.
    pub fn gm_markers(&self, _shown: &World) -> Vec<Tracer> {
        Vec::new()
    }

    /// No badges without the mode.
    pub fn gm_overlay(
        &self,
        _shown: &World,
        _width: u32,
        _height: u32,
    ) -> Option<gamecraft_render::overlay::OverlayFrame> {
        None
    }

    /// No tile to draw.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_to_draw(&mut self) -> Option<gamecraft_engine::PrefabShot> {
        None
    }

    /// Nothing kept.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_drawn(
        &mut self,
        _shot: &gamecraft_engine::PrefabShot,
        _rgba: gamecraft_render::model::Rgba,
    ) -> Option<std::rc::Rc<super::tiles::Tile>> {
        None
    }

    /// Nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_failed(&mut self, _shot: &gamecraft_engine::PrefabShot) {}

    /// No tile, so no pixels of one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn gm_tile_pixels(&self, _path: &str) -> Option<gamecraft_render::model::Rgba> {
        None
    }

    /// None.
    pub fn gm_tiles_drawn(&self) -> usize {
        0
    }
}
