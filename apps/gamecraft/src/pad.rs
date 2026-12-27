//! A gamepad turned into the same input records as the keyboard.
//!
//! Pure mapping, no device: [`PadState`] is a snapshot of one pad (what a backend such as
//! `gilrs` reads), [`PadMapper`] hands every button and stick of a snapshot to the
//! [`Controls`] by its input, and the controls' map says what each does (by default: the left
//! stick walks, with a radial dead zone; the right stick looks at a speed in degrees per
//! second, whatever the frame rate; the left stick's click runs, the south button jumps, west
//! interacts, the right trigger fires, the left trigger aims down the sights, start pauses and
//! select switches the view).

use crate::input::{Action, Controls};
use gamecraft_engine::controls::Input;

/// Stick deflection below this is ignored (a stick never rests at exactly zero).
pub const DEAD_ZONE: f64 = 0.2;
/// How fast a fully deflected right stick turns the view, degrees per second.
pub const LOOK_DEG_PER_S: f64 = 150.0;
/// How far a trigger must be pulled to count as held.
pub const TRIGGER_THRESHOLD: f64 = 0.5;
/// The longest frame the look speed is integrated over, seconds: a stall must not spin the view.
pub const MAX_LOOK_STEP_S: f64 = 0.1;

/// How a pad is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadConfig {
    /// Stick deflection below this is ignored, 0 to 0.95.
    pub dead_zone: f64,
    /// The turn speed of a fully deflected right stick, degrees per second.
    pub look_deg_per_s: f64,
    /// Pushing the right stick up looks down.
    pub invert_look: bool,
    /// How far a trigger must be pulled to count as held, 0 to 1.
    pub trigger_threshold: f64,
}

impl Default for PadConfig {
    fn default() -> PadConfig {
        PadConfig {
            dead_zone: DEAD_ZONE,
            look_deg_per_s: LOOK_DEG_PER_S,
            invert_look: false,
            trigger_threshold: TRIGGER_THRESHOLD,
        }
    }
}

/// One snapshot of a pad. Sticks are -1 to 1 with right and up positive; triggers 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    /// Left stick, right positive.
    pub left_x: f64,
    /// Left stick, up positive.
    pub left_y: f64,
    /// Right stick, right positive.
    pub right_x: f64,
    /// Right stick, up positive.
    pub right_y: f64,
    /// Left trigger, 0 to 1.
    pub left_trigger: f64,
    /// Right trigger, 0 to 1.
    pub right_trigger: f64,
    /// The left stick is clicked.
    pub left_thumb: bool,
    /// South button (A, cross).
    pub south: bool,
    /// West button (X, square).
    pub west: bool,
    /// Start (menu, options).
    pub start: bool,
    /// Select (back, view, share).
    pub select: bool,
    /// Mode (guide, home, PS).
    pub mode: bool,
    /// East button (B, circle).
    pub east: bool,
    /// North button (Y, triangle).
    pub north: bool,
    /// The right stick, clicked (R3).
    pub right_thumb: bool,
    /// The left bumper (L1, LB).
    pub left_bumper: bool,
    /// The right bumper (R1, RB).
    pub right_bumper: bool,
    /// The direction pad, up.
    pub dpad_up: bool,
    /// The direction pad, down.
    pub dpad_down: bool,
    /// The direction pad, left.
    pub dpad_left: bool,
    /// The direction pad, right.
    pub dpad_right: bool,
}

/// A stick with the radial dead zone taken out: inside it nothing, outside it rescaled so the
/// edge of the zone is 0 and full deflection is 1, direction kept. Not finite counts as 0.
pub fn dead_zone(x: f64, y: f64, zone: f64) -> (f64, f64) {
    if !(x.is_finite() && y.is_finite()) {
        return (0.0, 0.0);
    }
    let zone = if zone.is_finite() {
        zone.clamp(0.0, 0.95)
    } else {
        DEAD_ZONE
    };
    let magnitude = (x * x + y * y).sqrt();
    if magnitude <= zone || magnitude <= 0.0 {
        return (0.0, 0.0);
    }
    let scaled = ((magnitude - zone) / (1.0 - zone)).min(1.0);
    (x / magnitude * scaled, y / magnitude * scaled)
}

/// The left stick as `(forward, right)`, each -1 to 1.
pub fn move_axes(x: f64, y: f64, config: &PadConfig) -> (f64, f64) {
    let (right, forward) = dead_zone(x, y, config.dead_zone);
    (forward, right)
}

/// The turn of the right stick over `dt_s` seconds as `(yaw_delta_deg, pitch_delta_deg)`: right
/// turns right (yaw down), up looks up (unless inverted). A gentle curve gives fine aim near
/// the dead zone; full deflection turns `look_deg_per_s`.
pub fn look_step(x: f64, y: f64, dt_s: f64, config: &PadConfig) -> (f64, f64) {
    if !dt_s.is_finite() || dt_s <= 0.0 {
        return (0.0, 0.0);
    }
    let (x, y) = dead_zone(x, y, config.dead_zone);
    // Scaling by the deflection once more (direction kept) gives fine aim for small pushes.
    let curve = (x * x + y * y).sqrt();
    let step = config.look_deg_per_s * dt_s.min(MAX_LOOK_STEP_S) * curve;
    let pitch = if config.invert_look { -y } else { y };
    (-x * step, pitch * step)
}

/// A snapshot of a pad and how long ago it was taken, in milliseconds: `None` where the
/// platform does not date the pad's events (the browser's pad is read once a frame).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadStep {
    /// The pad as it was.
    pub state: PadState,
    /// How long before now, milliseconds.
    pub age_ms: Option<f64>,
}

/// Most snapshots a frame keeps: a pad that says more of its buttons than that in one frame
/// has the oldest of them merged into the next.
pub const MAX_PAD_STEPS: usize = 256;

/// Adds `step` to what the pad did since the last frame.
pub fn push_step(steps: &mut Vec<PadStep>, step: PadStep) {
    if steps.len() >= MAX_PAD_STEPS {
        steps.remove(0);
    }
    steps.push(step);
}

/// Turns pad snapshots into controls changes and window actions.
#[derive(Clone, Debug, Default)]
pub struct PadMapper {
    /// How the pad is read.
    pub config: PadConfig,
    /// The buttons of the last snapshot read, to tell a new press from a button that stays
    /// down (a pad read every frame says "held" again).
    before: PadState,
    /// The buttons that were down when the pad was let go ([`PadMapper::release`]) and are
    /// owed their release: still down in a later snapshot, they are not a press until they
    /// were seen up once. The triggers are owed as the buttons they are.
    owed: PadState,
    /// Whether a screen (a menu, the map, the inventory) was over the game at the last
    /// snapshot: a button that goes down under it is that layer's, and owed its release to
    /// the game when the screen is gone ([`PadMapper::update`]).
    over: bool,
}

impl PadMapper {
    /// A mapper reading pads with `config`.
    pub fn new(config: PadConfig) -> PadMapper {
        PadMapper {
            config,
            before: PadState::default(),
            owed: PadState::default(),
            over: false,
        }
    }

    /// The pad's Back button: the east button, as in a menu (`Game::menu_nav_key`).
    pub const BACK: Input = Input::PadEast;

    /// The pad is let go: every button that is down now is owed its release, as a key held
    /// when a screen came is (`Game::hold_input`). A press counts for the layer that was on
    /// top when it went down; what is held over a change of layer or a lost focus is nothing
    /// until it is let go once. Said from one place, beside the controls' own `release_all`
    /// (`Game::release_keys`). The sticks are not owed: a held axis is a value, read as ever,
    /// for rest noise would keep it owed for ever. The triggers are buttons made of an axis,
    /// and are owed until they are below the threshold once.
    pub fn release(&mut self) {
        let before = self.before;
        self.merge_owed(self.owed_buttons(&before));
    }

    /// The buttons of `state` that are down, a trigger as the button it is (1 when pulled, 0
    /// when not): what [`PadMapper::release`] and a screen's closing owe. The rest of the
    /// snapshot's fields are not owed, so rest noise of a trigger never owes its pull.
    fn owed_buttons(&self, state: &PadState) -> PadState {
        let threshold = self.config.trigger_threshold;
        let pulled = |value: f64| value.is_finite() && value >= threshold;
        PadState {
            left_thumb: state.left_thumb,
            right_thumb: state.right_thumb,
            left_bumper: state.left_bumper,
            right_bumper: state.right_bumper,
            south: state.south,
            east: state.east,
            north: state.north,
            west: state.west,
            start: state.start,
            select: state.select,
            mode: state.mode,
            dpad_up: state.dpad_up,
            dpad_down: state.dpad_down,
            dpad_left: state.dpad_left,
            dpad_right: state.dpad_right,
            // A trigger is owed as a button: 1 when it was pulled, 0 when it was not.
            left_trigger: f64::from(u8::from(pulled(state.left_trigger))),
            right_trigger: f64::from(u8::from(pulled(state.right_trigger))),
            ..PadState::default()
        }
    }

    /// Whether `button` went down between the last snapshot and `state`: a new press, not a
    /// button that stays down.
    fn went_down(&self, button: fn(&PadState) -> bool, state: &PadState) -> bool {
        button(state) && !button(&self.before)
    }

    /// Reads `state` only for what the window does behind a screen that hides the world
    /// nobody saw yet (`Game::behind_the_screen`): whether the pad's Back button was pressed
    /// anew. Nothing goes to the controls there; the snapshot is kept as the last, so the
    /// press is not seen again, and a button held over the screen is owed as by `release`.
    pub fn behind_screen(&mut self, state: &PadState) -> bool {
        let back = self.went_down(|s| s.east, state);
        // Down behind a screen: nobody's, and owed to the game once the screen is gone.
        self.owed_at(state);
        self.paid(state);
        self.before = *state;
        back
    }

    /// Says whether a screen is over the game for the snapshot about to be read (a menu, the
    /// map, the inventory; `Game::screen_over`), once a frame before [`PadMapper::update`].
    /// A press counts for the layer that was on top when it went down: a button that goes
    /// down under a screen is that layer's, and when the screen is gone it is owed its release
    /// to the game, as a button held over a lost focus is.
    pub fn layer(&mut self, state: &PadState, over: bool) {
        if over {
            // Down under a screen: that layer's press, owed to the game.
            self.owed_at(state);
        } else if self.over {
            // The screen is gone: what was pressed under it is owed; the rest is the game's.
            self.owed_now();
        }
        self.over = over;
    }

    /// Whether a screen is over the game at this snapshot ([`PadMapper::layer`]): under it the
    /// game's controls get no button of the pad, only its sticks and its look, for the screen
    /// takes the presses (a menu's rows, the map, the inventory). Until 2026-12-27 the press
    /// reached the game's controls too, and a jump pressed under the pause menu jumped.
    pub fn over(&self) -> bool {
        self.over
    }

    /// Applies `state` for a frame of `dt_s` seconds to `controls`: both sticks, and every
    /// button by its input (the triggers count as pressed past the threshold), so the map
    /// says what each does. A button owed its release is read as up until it is seen up once.
    /// Returns the window actions that fired since the last snapshot.
    pub fn update(&mut self, state: &PadState, dt_s: f64, controls: &mut Controls) -> Vec<Action> {
        let c = self.config;
        let buttons = self.buttons(state);
        self.paid(state);
        self.before = *state;
        let (forward, right) = move_axes(state.left_x, state.left_y, &c);
        controls.stick(Input::PadLeftStickY, forward);
        controls.stick(Input::PadLeftStickX, right);
        for (input, held) in buttons {
            controls.input(input, held);
        }
        let (yaw, pitch) = look_step(state.right_x, state.right_y, dt_s, &c);
        controls.pad_look(yaw, pitch);
        controls.take_actions()
    }

    /// Into `kept`: the buttons that went down between `self.before` and `state` (with
    /// `new_only`), or all that are down in `state` (without). A trigger counts as its button.
    fn owed_release(&self, state: &PadState, kept: &mut PadState, new_only: bool) {
        let threshold = self.config.trigger_threshold;
        let pulled = |value: f64| value.is_finite() && value >= threshold;
        let went = |was: bool, is: bool| is && (!new_only || !was);
        *kept = PadState::default();
        kept.left_thumb = went(self.before.left_thumb, state.left_thumb);
        kept.right_thumb = went(self.before.right_thumb, state.right_thumb);
        kept.left_bumper = went(self.before.left_bumper, state.left_bumper);
        kept.right_bumper = went(self.before.right_bumper, state.right_bumper);
        kept.south = went(self.before.south, state.south);
        kept.east = went(self.before.east, state.east);
        kept.north = went(self.before.north, state.north);
        kept.west = went(self.before.west, state.west);
        kept.start = went(self.before.start, state.start);
        kept.select = went(self.before.select, state.select);
        kept.mode = went(self.before.mode, state.mode);
        kept.dpad_up = went(self.before.dpad_up, state.dpad_up);
        kept.dpad_down = went(self.before.dpad_down, state.dpad_down);
        kept.dpad_left = went(self.before.dpad_left, state.dpad_left);
        kept.dpad_right = went(self.before.dpad_right, state.dpad_right);
        kept.left_trigger = f64::from(u8::from(went(
            pulled(self.before.left_trigger),
            pulled(state.left_trigger),
        )));
        kept.right_trigger = f64::from(u8::from(went(
            pulled(self.before.right_trigger),
            pulled(state.right_trigger),
        )));
    }

    /// The pad's buttons as the controls see them, with what is owed its release up. A button
    /// seen up is owed no more.
    fn buttons(&self, state: &PadState) -> [(Input, bool); 17] {
        if self.over {
            // Under a screen the buttons are the screen's, read by the game elsewhere
            // (`Game::menu_nav_key`, the map, the inventory): the controls get none.
            return self.no_buttons();
        }
        let threshold = self.config.trigger_threshold;
        let pulled = |value: f64| value.is_finite() && value >= threshold;
        // A trigger owed: not pressed until it was below the threshold once.
        let owed = self.owed;
        let trigger = |owed: bool, value: f64| !owed && pulled(value);
        [
            (Input::PadLeftThumb, !owed.left_thumb && state.left_thumb),
            (Input::PadRightThumb, !owed.right_thumb && state.right_thumb),
            (
                Input::PadLeftTrigger,
                !owed.left_bumper && state.left_bumper,
            ),
            (
                Input::PadRightTrigger,
                !owed.right_bumper && state.right_bumper,
            ),
            (
                Input::PadLeftTrigger2,
                trigger(owed.left_trigger > 0.0, state.left_trigger),
            ),
            (
                Input::PadRightTrigger2,
                trigger(owed.right_trigger > 0.0, state.right_trigger),
            ),
            (Input::PadSouth, !owed.south && state.south),
            (Input::PadEast, !owed.east && state.east),
            (Input::PadNorth, !owed.north && state.north),
            (Input::PadWest, !owed.west && state.west),
            (Input::PadStart, !owed.start && state.start),
            (Input::PadSelect, !owed.select && state.select),
            (Input::PadMode, !owed.mode && state.mode),
            (Input::PadDpadUp, !owed.dpad_up && state.dpad_up),
            (Input::PadDpadDown, !owed.dpad_down && state.dpad_down),
            (Input::PadDpadLeft, !owed.dpad_left && state.dpad_left),
            (Input::PadDpadRight, !owed.dpad_right && state.dpad_right),
        ]
    }

    /// A button that went down under a screen is owed, from now on.
    fn owed_at(&mut self, state: &PadState) {
        let mut kept = PadState::default();
        self.owed_release(state, &mut kept, true);
        self.merge_owed(kept);
    }

    /// The screen is gone: every button still down is owed, as if the pad had been let go
    /// (for its press was the screen's, not the game's), a trigger as the button it is
    /// ([`PadMapper::owed_buttons`]). Until 2026-12-27 the last snapshot was merged raw, and a
    /// trigger's rest noise (0.02) owed it: its pull in the very next snapshot was swallowed.
    fn owed_now(&mut self) {
        let before = self.before;
        let kept = self.owed_buttons(&before);
        self.merge_owed(kept);
    }

    /// Adds `kept` to what is owed: a button is owed if it is in either.
    fn merge_owed(&mut self, kept: PadState) {
        let owed = &mut self.owed;
        owed.left_thumb |= kept.left_thumb;
        owed.right_thumb |= kept.right_thumb;
        owed.left_bumper |= kept.left_bumper;
        owed.right_bumper |= kept.right_bumper;
        owed.south |= kept.south;
        owed.east |= kept.east;
        owed.north |= kept.north;
        owed.west |= kept.west;
        owed.start |= kept.start;
        owed.select |= kept.select;
        owed.mode |= kept.mode;
        owed.dpad_up |= kept.dpad_up;
        owed.dpad_down |= kept.dpad_down;
        owed.dpad_left |= kept.dpad_left;
        owed.dpad_right |= kept.dpad_right;
        owed.left_trigger = owed.left_trigger.max(kept.left_trigger);
        owed.right_trigger = owed.right_trigger.max(kept.right_trigger);
    }

    /// The pad's seventeen buttons, none pressed.
    fn no_buttons(&self) -> [(Input, bool); 17] {
        [
            (Input::PadLeftThumb, false),
            (Input::PadRightThumb, false),
            (Input::PadLeftTrigger, false),
            (Input::PadRightTrigger, false),
            (Input::PadLeftTrigger2, false),
            (Input::PadRightTrigger2, false),
            (Input::PadSouth, false),
            (Input::PadEast, false),
            (Input::PadNorth, false),
            (Input::PadWest, false),
            (Input::PadStart, false),
            (Input::PadSelect, false),
            (Input::PadMode, false),
            (Input::PadDpadUp, false),
            (Input::PadDpadDown, false),
            (Input::PadDpadLeft, false),
            (Input::PadDpadRight, false),
        ]
    }

    /// Forgets what is owed its release for every button seen up and every trigger below its
    /// threshold in `state` ([`PadMapper::buttons`]); called once the snapshot was read.
    fn paid(&mut self, state: &PadState) {
        let threshold = self.config.trigger_threshold;
        let rest = |value: f64| !value.is_finite() || value < threshold;
        let owed = &mut self.owed;
        let clear = |owed: bool, down: bool| owed && down;
        owed.left_thumb = clear(owed.left_thumb, state.left_thumb);
        owed.right_thumb = clear(owed.right_thumb, state.right_thumb);
        owed.left_bumper = clear(owed.left_bumper, state.left_bumper);
        owed.right_bumper = clear(owed.right_bumper, state.right_bumper);
        owed.south = clear(owed.south, state.south);
        owed.east = clear(owed.east, state.east);
        owed.north = clear(owed.north, state.north);
        owed.west = clear(owed.west, state.west);
        owed.start = clear(owed.start, state.start);
        owed.select = clear(owed.select, state.select);
        owed.mode = clear(owed.mode, state.mode);
        owed.dpad_up = clear(owed.dpad_up, state.dpad_up);
        owed.dpad_down = clear(owed.dpad_down, state.dpad_down);
        owed.dpad_left = clear(owed.dpad_left, state.dpad_left);
        owed.dpad_right = clear(owed.dpad_right, state.dpad_right);
        // The triggers: owed (as 1.0) until below the threshold once.
        owed.left_trigger = if rest(state.left_trigger) {
            0.0
        } else {
            owed.left_trigger
        };
        owed.right_trigger = if rest(state.right_trigger) {
            0.0
        } else {
            owed.right_trigger
        };
    }
}

/// How a join's screen can be left, for its own document (`loading.leave`): the name of the
/// Escape key, and of the pad's Back button too when a pad is in use, as the language `name`
/// gives them (`key.Escape`, `key.PadEast`).
pub fn leave_names(pad_in_use: bool, name: &dyn Fn(&str) -> String) -> String {
    let escape = name("key.Escape");
    if !pad_in_use {
        return escape;
    }
    format!("{escape} / {}", name("key.PadEast"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_dead_zone_swallows_small_deflections_and_rescales_the_rest() {
        assert_eq!(dead_zone(0.1, 0.1, 0.2), (0.0, 0.0));
        assert_eq!(dead_zone(0.0, 0.0, 0.2), (0.0, 0.0));
        let (x, y) = dead_zone(1.0, 0.0, 0.2);
        assert!(close(x, 1.0) && close(y, 0.0));
        let (x, _) = dead_zone(0.6, 0.0, 0.2);
        assert!(close(x, 0.5), "{x}");
        let (x, y) = dead_zone(-0.6, 0.0, 0.2);
        assert!(close(x, -0.5) && close(y, 0.0));
        // The corner of a square stick is clamped to the circle's edge.
        let (x, y) = dead_zone(1.0, 1.0, 0.2);
        assert!(close((x * x + y * y).sqrt(), 1.0));
        assert_eq!(dead_zone(f64::NAN, 1.0, 0.2), (0.0, 0.0));
    }

    #[test]
    fn the_left_stick_gives_forward_and_right() {
        let c = PadConfig::default();
        assert_eq!(move_axes(0.0, 1.0, &c), (1.0, 0.0));
        assert_eq!(move_axes(0.0, -1.0, &c), (-1.0, 0.0));
        assert_eq!(move_axes(1.0, 0.0, &c), (0.0, 1.0));
        assert_eq!(move_axes(-1.0, 0.0, &c), (0.0, -1.0));
        assert_eq!(move_axes(0.1, 0.15, &c), (0.0, 0.0));
    }

    #[test]
    fn the_look_speed_is_per_second_not_per_frame() {
        let c = PadConfig::default();
        let (yaw, pitch) = look_step(0.0, 1.0, 1.0 / 60.0, &c);
        assert!(close(yaw, 0.0) && close(pitch, c.look_deg_per_s / 60.0));
        // One second of frames at 30 and at 120 per second turns the same.
        let turn = |fps: u32| {
            (0..fps)
                .map(|_| look_step(-1.0, 0.0, 1.0 / f64::from(fps), &c).0)
                .sum::<f64>()
        };
        assert!(close(turn(30), c.look_deg_per_s));
        assert!(close(turn(120), c.look_deg_per_s));
        // Right turns right: the yaw goes down.
        assert!(look_step(1.0, 0.0, 0.1, &c).0 < 0.0);
    }

    #[test]
    fn the_look_can_be_inverted_and_a_stall_does_not_spin_the_view() {
        let inverted = PadConfig {
            invert_look: true,
            ..PadConfig::default()
        };
        assert!(look_step(0.0, 1.0, 0.01, &inverted).1 < 0.0);
        let c = PadConfig::default();
        let (_, long) = look_step(0.0, 1.0, 5.0, &c);
        assert!(close(long, c.look_deg_per_s * MAX_LOOK_STEP_S));
        assert_eq!(look_step(0.0, 1.0, f64::NAN, &c), (0.0, 0.0));
        assert_eq!(look_step(0.0, 1.0, -1.0, &c), (0.0, 0.0));
    }

    #[test]
    fn the_buttons_map_to_the_input_record() {
        let mut mapper = PadMapper::default();
        let mut controls = Controls::new(0.0);
        let state = PadState {
            left_y: 1.0,
            left_thumb: true,
            south: true,
            west: true,
            right_trigger: 0.9,
            ..PadState::default()
        };
        mapper.update(&state, 0.016, &mut controls);
        let r = controls.record();
        assert!(close(r.forward, 1.0) && close(r.right, 0.0));
        assert!(r.run && r.jump && r.interact && r.fire);
        assert!(!r.aiming);
        // A held left trigger aims down the sights, as the right mouse button does; letting go
        // of everything stops it all.
        mapper.update(
            &PadState {
                left_trigger: 1.0,
                ..PadState::default()
            },
            0.016,
            &mut controls,
        );
        let r = controls.record();
        assert!(r.aiming && !r.run && !r.fire && r.forward == 0.0);
        mapper.update(&PadState::default(), 0.016, &mut controls);
        controls.ticked();
        let r = controls.record();
        assert!(!r.run && !r.jump && !r.interact && !r.fire && !r.aiming);
        // The east button opens the map (a window action): nothing reaches the record.
        let east = PadState {
            east: true,
            ..PadState::default()
        };
        assert_eq!(mapper.update(&east, 0.016, &mut controls), [Action::Map]);
        let r = controls.record();
        assert!(!r.jump && !r.fire && !r.run && !r.interact && !r.aiming);
        mapper.update(&PadState::default(), 0.016, &mut controls);
        // A button the map binds to nothing (the mode button, by default) does nothing.
        let mode = PadState {
            mode: true,
            ..PadState::default()
        };
        assert!(mapper.update(&mode, 0.016, &mut controls).is_empty());
        let r = controls.record();
        assert!(!r.jump && !r.fire && !r.run && !r.interact && !r.aiming);
        mapper.update(&PadState::default(), 0.016, &mut controls);
    }

    #[test]
    fn the_right_stick_turns_the_controls() {
        let mut mapper = PadMapper::default();
        let mut controls = Controls::new(0.0);
        let left = PadState {
            right_x: -1.0,
            ..PadState::default()
        };
        for _ in 0..60 {
            mapper.update(&left, 1.0 / 60.0, &mut controls);
        }
        assert!(close(controls.yaw_deg(), LOOK_DEG_PER_S));
        assert!(close(controls.pitch_deg(), 0.0));
        let up = PadState {
            right_y: 1.0,
            ..PadState::default()
        };
        for _ in 0..60 {
            mapper.update(&up, 1.0 / 60.0, &mut controls);
        }
        assert!(close(controls.pitch_deg(), 85.0));
    }

    #[test]
    fn start_and_select_act_on_their_press_only() {
        let mut mapper = PadMapper::default();
        let mut controls = Controls::new(0.0);
        let start = PadState {
            start: true,
            ..PadState::default()
        };
        assert_eq!(mapper.update(&start, 0.016, &mut controls), [Action::Pause]);
        assert!(mapper.update(&start, 0.016, &mut controls).is_empty());
        mapper.update(&PadState::default(), 0.016, &mut controls);
        let select = PadState {
            select: true,
            ..PadState::default()
        };
        assert_eq!(
            mapper.update(&select, 0.016, &mut controls),
            [Action::ToggleView]
        );
    }

    #[test]
    fn the_keyboard_and_the_pad_share_an_axis_and_the_last_used_wins() {
        use crate::input::Key;
        let mut mapper = PadMapper::default();
        let mut controls = Controls::new(0.0);
        let stick = PadState {
            left_x: 1.0,
            ..PadState::default()
        };
        controls.key(Key::Forward, true);
        assert_eq!(controls.record().forward, 1.0);
        mapper.update(&stick, 0.016, &mut controls);
        // The stick moved last: it owns both axes, so forward is the stick's 0 and right is 1.
        let r = controls.record();
        assert!(close(r.right, 1.0) && close(r.forward, 0.0));
        // A key pressed now takes over again.
        controls.key(Key::Back, true);
        assert_eq!(controls.record().forward, 0.0);
        controls.key(Key::Back, false);
        controls.key(Key::Forward, false);
        controls.key(Key::Forward, true);
        let r = controls.record();
        assert!(close(r.forward, 1.0) && close(r.right, 0.0));
        // Letting the stick rest does not cancel a held key.
        mapper.update(&PadState::default(), 0.016, &mut controls);
        assert_eq!(controls.record().forward, 1.0);
    }

    /// Every button of the pad, as a snapshot with it alone down, and its input. The table is
    /// walked by the tests below, so that no button is forgotten (found in review,
    /// 2026-12-27: the thumbs and the bumpers were not masked by what is owed, and only
    /// south and the triggers were tested).
    fn every_button() -> Vec<(&'static str, PadState, Input)> {
        let down = |press: fn(&mut PadState)| {
            let mut state = PadState::default();
            press(&mut state);
            state
        };
        vec![
            (
                "left thumb",
                down(|s| s.left_thumb = true),
                Input::PadLeftThumb,
            ),
            (
                "right thumb",
                down(|s| s.right_thumb = true),
                Input::PadRightThumb,
            ),
            (
                "left bumper",
                down(|s| s.left_bumper = true),
                Input::PadLeftTrigger,
            ),
            (
                "right bumper",
                down(|s| s.right_bumper = true),
                Input::PadRightTrigger,
            ),
            (
                "left trigger",
                down(|s| s.left_trigger = 1.0),
                Input::PadLeftTrigger2,
            ),
            (
                "right trigger",
                down(|s| s.right_trigger = 1.0),
                Input::PadRightTrigger2,
            ),
            ("south", down(|s| s.south = true), Input::PadSouth),
            ("east", down(|s| s.east = true), Input::PadEast),
            ("north", down(|s| s.north = true), Input::PadNorth),
            ("west", down(|s| s.west = true), Input::PadWest),
            ("start", down(|s| s.start = true), Input::PadStart),
            ("select", down(|s| s.select = true), Input::PadSelect),
            ("mode", down(|s| s.mode = true), Input::PadMode),
            ("d-pad up", down(|s| s.dpad_up = true), Input::PadDpadUp),
            (
                "d-pad down",
                down(|s| s.dpad_down = true),
                Input::PadDpadDown,
            ),
            (
                "d-pad left",
                down(|s| s.dpad_left = true),
                Input::PadDpadLeft,
            ),
            (
                "d-pad right",
                down(|s| s.dpad_right = true),
                Input::PadDpadRight,
            ),
        ]
    }

    #[test]
    fn every_button_held_over_a_lost_focus_is_owed_its_release() {
        for (name, held, input) in every_button() {
            let mut mapper = PadMapper::default();
            let mut controls = Controls::new(0.0);
            mapper.update(&held, 0.016, &mut controls);
            assert!(controls.is_held(input), "{name}: down is held");
            // The window loses the focus and the pad is let go, the button still down.
            // As `Game::release_keys` does: the controls let go, and the pad is owed.
            controls.release_all();
            mapper.release();
            assert!(!controls.is_held(input), "{name}: let go");
            for _ in 0..3 {
                mapper.update(&held, 0.016, &mut controls);
                assert!(
                    !controls.is_held(input),
                    "{name}: held over a lost focus is not a new press"
                );
            }
            // Seen up once: a new press counts.
            mapper.update(&PadState::default(), 0.016, &mut controls);
            mapper.update(&held, 0.016, &mut controls);
            assert!(
                controls.is_held(input),
                "{name}: a new press after it was let go"
            );
        }
    }

    #[test]
    fn every_button_held_over_a_closed_screen_is_owed_its_release() {
        for (name, held, input) in every_button() {
            let mut mapper = PadMapper::default();
            let mut controls = Controls::new(0.0);
            // The button goes down under a screen, which closes with it still down.
            mapper.layer(&PadState::default(), true);
            mapper.update(&held, 0.016, &mut controls);
            assert!(
                !controls.is_held(input),
                "{name}: under a screen the game gets none"
            );
            mapper.layer(&held, false);
            for _ in 0..3 {
                mapper.update(&held, 0.016, &mut controls);
                assert!(
                    !controls.is_held(input),
                    "{name}: held over a closed screen is not a new press"
                );
            }
            mapper.update(&PadState::default(), 0.016, &mut controls);
            mapper.update(&held, 0.016, &mut controls);
            assert!(
                controls.is_held(input),
                "{name}: a new press after it was let go"
            );
        }
    }

    #[test]
    fn a_trigger_s_rest_noise_under_a_screen_does_not_swallow_its_pull() {
        // The trigger rests with noise while a screen is over the game, and is pulled in the
        // very snapshot after the screen is gone: the pull counts (found in review,
        // 2026-12-27: the noise was taken as owed, and the pull was swallowed).
        let mut mapper = PadMapper::default();
        let mut controls = Controls::new(0.0);
        let noise = PadState {
            left_trigger: 0.02,
            ..PadState::default()
        };
        mapper.layer(&PadState::default(), true);
        mapper.update(&noise, 0.016, &mut controls);
        mapper.layer(&noise, false);
        mapper.update(
            &PadState {
                left_trigger: 1.0,
                ..PadState::default()
            },
            0.016,
            &mut controls,
        );
        assert!(
            controls.is_held(Input::PadLeftTrigger2),
            "a pull right after the screen is gone is a press"
        );
    }
}
