//! The window's side of a held item's view of its own (`docs/design/held-weapon.md`, *Held
//! view*): which item the player carries declares one, how far it is raised on the window's
//! clock, how its compass card follows the character's heading, and what the renderer is told
//! to draw. Hooks of [`Game`]; the maths is `gamecraft_render::held_view`.
//!
//! **Which item.** The first model mounted on the player's own model as the pictures hold it,
//! the item the held-weapon system draws relative to the eye ([`gamecraft_render::held::carried`]):
//! the item in its hands (a weapon slot's, with its own `item.held_view`) or the first mount
//! on its own model, when it declares a `held_view`
//! ([`gamecraft_render::held_item::view_of`], the one resolution a picture uses too).
//!
//! **When it is raised.** While the `raise_held` action is on (held by default, toggled where
//! a controls file binds it so) and nothing else takes the view: the window looks through the
//! player's eyes (the first person, not the game master's camera), the player's hands are free
//! (not on a vault) and the character is not down. The stance does not matter: lying is how
//! binoculars are used in the field. Another item in the hands (a swap) lowers it. The
//! simulation is not told: like the aim against a wall, the window is the player's hands, and
//! while raised it sends no fire, no aiming and no run ([`Game::send_input`]): the character
//! walks at its pace, and a script that sends `fire` itself still fires.

use super::Game;
use gamecraft_render::held;
use gamecraft_render::held_view::{Needle, Raise, Values};
use gamecraft_render::{HeldViewFrame, Transform, held_view_fov_deg};
use gamecraft_world::held_view::HeldView;
use gamecraft_world::{Entity, EntityId, Health, World};
use std::sync::Arc;

/// The window's state for a raised view.
#[derive(Debug, Default)]
pub(super) struct Raised {
    /// What the player's item declares, when it does (a shared copy of the document's).
    view: Option<Arc<HeldView>>,
    /// How far the view is raised, 0 to 1, over the item's time, and what the key asked at
    /// the frame before.
    raise: Raise,
    raising_asked: Option<bool>,
    /// The card's follow of the heading.
    needle: Needle,
    /// The character's heading and place the readouts show.
    heading_deg: f64,
    position: [f64; 3],
}

impl Raised {
    /// What the item `player` carries declares, in the world shown ([`Game::display_world`]):
    /// the view of the first model mounted on its own model, the item in the hands with its
    /// own `item.held_view` or the first mount ([`gamecraft_render::held_item::view_of`]);
    /// `None` without one.
    pub(super) fn view_of(world: &World, player: Option<EntityId>) -> Option<Arc<HeldView>> {
        gamecraft_render::held_item::view_of(world, world.entity(player?)?)
            .cloned()
            .map(Arc::new)
    }

    /// Brings the raise to this frame: `view` is what the player's item declares now, `asked`
    /// whether the key is on and nothing takes the view ([`Game::held_view_asked`]), and the
    /// character faces `heading_deg` at `position` at `now_s` (the window's clock).
    pub(super) fn motion(
        &mut self,
        view: Option<Arc<HeldView>>,
        asked: bool,
        heading_deg: f64,
        position: [f64; 3],
        now_s: f64,
    ) {
        let changed = match (&self.view, &view) {
            (None, None) => false,
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            _ => true,
        };
        if changed {
            // Another item in the hands: a move under way goes on in its time.
            let raise_s = view
                .as_ref()
                .map_or(gamecraft_world::DEFAULT_RAISE_S, |v| v.raise_s);
            self.raise = self.raise.in_time(raise_s);
            self.view = view;
        }
        if self.raising_asked != Some(asked) {
            self.raise.hold(asked, now_s);
            self.raising_asked = Some(asked);
        }
        self.raise.advance(now_s);
        self.heading_deg = heading_deg;
        self.position = position;
        let card = self.view.as_ref().and_then(|v| v.needle.as_ref());
        match card {
            // Raised (from the press on): the card follows the heading.
            Some(card) if self.raising_asked == Some(true) => {
                self.needle.follow(heading_deg, now_s, card.settle_s);
            }
            // Lowered: the card is let go, and takes the heading at once when raised again.
            Some(_) => self.needle = Needle::STILL,
            None => self.needle.reset(),
        }
    }

    /// Whether the view is raised for the rules' sake: the key is on and the item has a view,
    /// from the instant of the press to that of the release, whatever the easing still does.
    pub(super) fn asked(&self) -> bool {
        self.raising_asked == Some(true) && self.view.is_some()
    }

    /// How far the view is raised, 0 to 1.
    pub(super) fn amount(&self) -> f64 {
        self.raise.amount()
    }

    /// The card's turn, degrees clockwise on the picture ([`Needle::card_deg`]).
    pub(super) fn card_deg(&self) -> f64 {
        self.needle.card_deg()
    }

    /// The vertical field of view of a first-person view: `base_deg`, narrowed towards the
    /// item's own as the view is raised ([`gamecraft_render::held_view::fov_deg`]).
    pub(super) fn fov_deg(&self, base_deg: f64) -> f64 {
        match &self.view {
            Some(view) => held_view_fov_deg(base_deg, view, self.raise.amount()),
            None => base_deg,
        }
    }

    /// Whether the item's own field of view, over a base of `base_deg`, is narrower than the
    /// plain aimed view: what a sight that magnifies is measured from too.
    pub(super) fn magnifies(&self, base_deg: f64) -> bool {
        self.view.as_ref().is_some_and(|view| {
            held_view_fov_deg(base_deg, view, 1.0) < held::fov_deg(base_deg, 1.0)
        })
    }

    /// What the renderer draws of the view on a picture of `width` x `height` pixels: `None`
    /// when nothing is raised.
    pub(super) fn frame(&self, width: u32, height: u32) -> Option<HeldViewFrame> {
        let view = self.view.as_ref()?;
        let raise = self.raise.amount();
        if !raise.is_finite() || raise <= 0.0 {
            return None;
        }
        Some(HeldViewFrame {
            view: Arc::clone(view),
            raise,
            card_deg: self.needle.card_deg(),
            values: Values {
                heading_deg: self.heading_deg,
                position: self.position,
            },
            place: Transform::window(f64::from(width.max(1)), f64::from(height.max(1))),
            overlay: true,
        })
    }

    /// Everything lowered and let go (a restart).
    pub(super) fn reset(&mut self) {
        *self = Raised::default();
    }
}

impl Game {
    /// Whether the player looks through the eyes of its own character, free to raise what it
    /// carries: the first person, not the game master's camera, the character standing or
    /// lying on its own (not down) and its hands free (not on a vault).
    pub(super) fn hands_free(&self) -> bool {
        self.first_person_view()
            && self.gm_camera().is_none()
            && self.player().is_some()
            && !self.player_vaulting()
            && !self.player_down()
    }

    /// Whether the player's character is down (its health is: it cannot act; the map closes
    /// when its reader is, `game/map.rs`).
    pub(super) fn player_down(&self) -> bool {
        self.player()
            .and_then(|id| self.session().current_world().entity(id))
            .and_then(Entity::health)
            .is_some_and(Health::is_down)
    }

    /// What asks for the view this frame: the `raise_held` action on (held, or toggled on by a
    /// controls file) while the hands are free and the item declares a view. The map screen
    /// takes the view while it is open (`game/map.rs`).
    fn held_view_asked(&self, has_view: bool) -> bool {
        has_view && self.controls.held("raise_held") && self.hands_free() && !self.map_open()
    }

    /// Brings the raised view to this frame ([`Game::frame`]): the item the player carries,
    /// the raise on the window's clock, and the card following the character's heading (the
    /// body's, not the head's free look and not the camera's).
    pub(super) fn held_view_motion(&mut self) {
        let (world, player) = (self.session().current_world(), self.player());
        let view = Raised::view_of(world, player);
        let asked = self.held_view_asked(view.is_some());
        let position = player
            .and_then(|id| world.entity(id))
            .map_or([0.0; 3], |e| e.position);
        let heading_deg = gamecraft_math::wrap_deg(-self.controls.yaw_deg()) + 0.0;
        self.raised
            .motion(view, asked, heading_deg, position, self.clock_s);
    }

    /// The `raise_held` key was pressed with no weapon in the player's hands: when what the
    /// player carries declares no view either, it is said once per press, so the key is not a
    /// silent nothing. (With a weapon in the hands the key lowers it on a toggle, the
    /// simulation's: [`Game::raise_held_pressed`].)
    pub(super) fn held_view_pressed(&mut self) {
        let world = self.session().current_world();
        if Raised::view_of(world, self.player()).is_none() {
            self.told.push(
                "Nothing in the hands has a view of its own to raise, and there is no weapon \
                 to lower (binoculars, a compass: an item's or an attachment's `held_view`)."
                    .to_string(),
            );
        }
    }

    /// How far the held view is raised, 0 to 1 (for a test or a tool).
    pub fn held_view_raised(&self) -> f64 {
        self.raised.amount()
    }

    /// Where the held view's compass card points, degrees clockwise on the picture
    /// ([`gamecraft_render::held_view::card_deg_of`]): 0 with north up.
    pub fn held_view_card_deg(&self) -> f64 {
        self.raised.card_deg()
    }

    /// Whether the view is raised for the rules' sake ([`Raised::asked`]): while so the window
    /// sends no fire, no aiming and no run.
    pub fn held_view_asked_now(&self) -> bool {
        self.raised.asked()
    }

    /// What the HUD shows over this frame for the player, in the window's view: the chosen
    /// profile evaluated by the engine, the same as `hud.state` reports and a picture draws.
    /// `None` when nothing could be worked out.
    pub fn hud_frame(&mut self) -> Option<gamecraft_render::hud::HudFrame> {
        let view = if self.first_person_view() {
            gamecraft_project::hud::ViewKind::First
        } else {
            gamecraft_project::hud::ViewKind::Third
        };
        let who = self.player;
        self.host.sync_hud_keys();
        let frame = self
            .host
            .session()
            .hud_shown(None, who, view)
            .ok()
            .map(|shown| gamecraft_render::hud::HudFrame {
                profile: shown.profile,
                shown: shown.shown,
            });
        if let Some(notice) = self.quick_save_notice() {
            return Some(super::quick_save::with_notice(frame, notice));
        }
        frame
    }

    /// What the renderer draws of the raised view on a picture of `width` x `height` pixels
    /// ([`gamecraft_render::HeldViewFrame`]); `None` when nothing is raised.
    pub fn held_view_frame(&self, width: u32, height: u32) -> Option<HeldViewFrame> {
        self.raised.frame(width, height)
    }

    /// The vertical field of view of the first-person view through `camera`'s own, narrowed
    /// towards the item's as its view is raised.
    pub(super) fn held_view_fov_deg(&self, base_deg: f64) -> f64 {
        self.raised.fov_deg(base_deg)
    }
}
