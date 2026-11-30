//! The window without the game master's mode (the cargo feature `game-master` off): the same
//! hooks as `gm.rs`, doing nothing, so `game.rs` reads the same either way. A world's
//! `view.game_master` is then ignored: nothing of the mode is compiled in.

use super::Game;
use crate::input::InputRecord;
use gamecraft_automation::Host;
use gamecraft_engine::controls::Input;
use gamecraft_math::DVec3;
use gamecraft_render::{Camera, Tracer};
use gamecraft_world::{EntityId, World};

/// The mode the game does not have.
pub struct Mode;

impl Mode {
    /// Nothing.
    pub(super) fn new(_host: &Host) -> Mode {
        Mode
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

    /// Nothing moves.
    pub fn place_free_camera(&mut self, _position: DVec3, _target: DVec3) {}

    /// Nothing.
    pub fn cursor(&mut self, _x: f64, _y: f64, _width: f64, _height: f64) {}

    /// Nothing.
    pub fn text(&mut self, _text: &str) {}

    /// The pointer is never the mode's.
    pub fn pointer_is_free(&self) -> bool {
        false
    }

    /// Never.
    pub fn pointer_confined(&self) -> bool {
        false
    }

    /// No text.
    pub fn hud_text(&self) -> String {
        String::new()
    }

    /// Nothing is drawn.
    pub fn gm_markers(&self, _shown: &World) -> Vec<Tracer> {
        Vec::new()
    }
}
