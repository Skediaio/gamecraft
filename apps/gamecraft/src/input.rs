//! Keys, the mouse and a gamepad turned into an input record (`sim.input`) and the window's
//! own actions, through the controls' action map (`gamecraft_engine::controls`).
//!
//! The map says which input does what: the engine's defaults (W and S walk, A and D strafe,
//! Shift runs, Space jumps, E interacts, the mouse turns the character and tilts the camera,
//! its left button fires, F1 switches the view, F5 restarts, P pauses and Esc releases the
//! pointer), then a pack's `controls.json`, then the user's own overrides (`input.bind`).
//! [`Controls`] feeds device events into a [`Resolver`] and reads the actions back: the ones
//! that feed `sim.input` as an [`InputRecord`], the window's own (pause, restart, the view, the
//! pointer) as [`Action`]s. A window hands it the host's map whenever that moves
//! ([`Controls::set_map`]) and the time that passes ([`Controls::advance_ms`]); the triggers
//! (hold, toggle, double tap, long press) need nothing else.

use gamecraft_engine::Session;
use gamecraft_engine::controls::{ACTIONS, ActionMap, Input, Kind, Output, Resolver};
use gamecraft_math::wrap_deg;
use gamecraft_world::EntityId;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

pub use gamecraft_engine::controls::{LOOK_DEG_PER_PIXEL, MAX_LOOK_PIXELS, PITCH_LIMIT_DEG};

/// The actions the record holds in fields of its own (`forward` is `move_forward`, the look
/// turns `yaw_deg` and `pitch_deg`); every other action that feeds `sim.input` is in
/// [`InputRecord::extra`].
const OWN_FIELDS: [&str; 8] = [
    "move_forward",
    "move_right",
    "look_x",
    "look_y",
    "run",
    "jump",
    "interact",
    "fire",
];

/// A key of the default map, named by what it does there: [`Key::input`] is the physical key.
/// The window feeds every key as an [`Input`] ([`Game::input`]); these are for a test or a
/// script that presses the usual keys by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// W: walk forward.
    Forward,
    /// S: walk back.
    Back,
    /// A: strafe left.
    Left,
    /// D: strafe right.
    Right,
    /// Shift: run.
    Run,
    /// Space: jump.
    Jump,
    /// E: interact.
    Interact,
    /// F1: first or third person.
    ToggleView,
    /// F5: restart the simulation.
    Restart,
    /// P: pause.
    Pause,
    /// Esc: release the pointer.
    Release,
}

impl Key {
    /// The physical key, as the controls name it.
    pub const fn input(self) -> Input {
        match self {
            Key::Forward => Input::KeyW,
            Key::Back => Input::KeyS,
            Key::Left => Input::KeyA,
            Key::Right => Input::KeyD,
            Key::Run => Input::ShiftLeft,
            Key::Jump => Input::Space,
            Key::Interact => Input::KeyE,
            Key::ToggleView => Input::F1,
            Key::Restart => Input::F5,
            Key::Pause => Input::KeyP,
            Key::Release => Input::Escape,
        }
    }
}

/// What a window action asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Switch between first and third person.
    ToggleView,
    /// Stop and start the simulation again.
    Restart,
    /// Pause or resume the simulation.
    Pause,
    /// Release the pointer lock.
    Release,
}

impl Action {
    /// The window action of an action's id (`pause`); `None` for any other action.
    pub fn of(id: &str) -> Option<Action> {
        Some(match id {
            "toggle_view" => Action::ToggleView,
            "restart" => Action::Restart,
            "pause" => Action::Pause,
            "release" => Action::Release,
            _ => return None,
        })
    }
}

/// What a character is asked to do: the fields of `sim.input`.
#[derive(Clone, Debug, PartialEq)]
pub struct InputRecord {
    /// -1 (back) to 1 (forward).
    pub forward: f64,
    /// -1 (left) to 1 (right).
    pub right: f64,
    /// The facing, degrees counter-clockwise from north seen from above.
    pub yaw_deg: f64,
    /// Run instead of walk.
    pub run: bool,
    /// Jump whenever on the ground.
    pub jump: bool,
    /// Interact once when it turns true.
    pub interact: bool,
    /// The aim's tilt, degrees up from level (the camera's pitch), for a launcher.
    pub pitch_deg: f64,
    /// Fire the launcher while held.
    pub fire: bool,
    /// The other actions of the map that feed `sim.input` (reload, crouch, stance_adjust,
    /// lean, free look, ...), by name: a button is true or false, an axis its value. They are
    /// stored only when the engine's `sim.input` lists the field ([`InputRecord::send`]):
    /// until it does, the engine does not know them.
    pub extra: BTreeMap<&'static str, Value>,
}

impl InputRecord {
    /// The parameters of `sim.input` for `entity`: the record's own fields. The extra
    /// actions go with them only when the engine lists the field
    /// ([`InputRecord::params_for`], [`InputRecord::send`]).
    pub fn params(&self, entity: EntityId) -> Value {
        json!({
            "entity": entity.0,
            "forward": self.forward,
            "right": self.right,
            "yaw_deg": self.yaw_deg,
            "run": self.run,
            "jump": self.jump,
            "interact": self.interact,
            "pitch_deg": self.pitch_deg,
            "fire": self.fire,
        })
    }

    /// The parameters of `sim.input` for `entity` with the extra actions `listed` says the
    /// engine knows, and no other.
    pub fn params_for(&self, entity: EntityId, listed: impl Fn(&str) -> bool) -> Value {
        let mut params = self.params(entity);
        if let Some(object) = params.as_object_mut() {
            for (name, value) in &self.extra {
                if listed(name) {
                    object.insert((*name).to_string(), value.clone());
                }
            }
        }
        params
    }

    /// Stores this record for `entity` through the session (`sim.input`), with the actions
    /// its spec lists and no other.
    pub fn send(&self, session: &mut Session, entity: EntityId) -> Result<Value, String> {
        let spec = session.spec("sim.input");
        let params = self.params_for(entity, |name| spec.is_some_and(|s| s.param(name).is_some()));
        session.run("sim.input", &params).map_err(|e| e.to_string())
    }
}

/// The controls of a window: device events go in by their [`Input`], the actions come out.
/// The map is the host's (the defaults, a pack's, the user's overrides), read again whenever
/// it moves; the time is the window's, in milliseconds since it started.
#[derive(Clone, Debug)]
pub struct Controls {
    map: Arc<ActionMap>,
    resolver: Resolver,
    now_ms: f64,
    yaw_deg: f64,
    pitch_deg: f64,
    /// The window actions that fired and were not taken yet.
    actions: VecDeque<Action>,
}

impl Default for Controls {
    fn default() -> Controls {
        Controls::new(0.0)
    }
}

impl Controls {
    /// No key held, facing `yaw_deg`, looking level, with the engine's default map.
    pub fn new(yaw_deg: f64) -> Controls {
        Controls::with_map(yaw_deg, Arc::new(ActionMap::defaults()))
    }

    /// As [`Controls::new`], with the map of a host (what its layers say).
    pub fn with_map(yaw_deg: f64, map: Arc<ActionMap>) -> Controls {
        Controls {
            resolver: Resolver::new(&map),
            map,
            now_ms: 0.0,
            yaw_deg: if yaw_deg.is_finite() {
                wrap_deg(yaw_deg)
            } else {
                0.0
            },
            pitch_deg: 0.0,
            actions: VecDeque::new(),
        }
    }

    /// The revision of the map held: it differs from the host's when that moved
    /// ([`Controls::set_map`]).
    pub fn revision(&self) -> u64 {
        self.map.revision()
    }

    /// Holds `map` from now on: a key held stays held, and nothing fires.
    pub fn set_map(&mut self, map: Arc<ActionMap>) {
        self.resolver.rebind(map.as_ref());
        self.map = map;
    }

    /// `ms` milliseconds passed: the holds and the long presses that are due turn on, and
    /// the window actions that fired are queued ([`Controls::take_actions`]).
    pub fn advance_ms(&mut self, ms: f64) {
        if ms.is_finite() && ms > 0.0 {
            self.now_ms += ms;
        }
        self.resolver.advance(self.now_ms);
        self.collect();
    }

    /// A button went down or up: a key, a mouse button or a pad button. The actions that
    /// fired are taken by [`Controls::take_actions`].
    pub fn input(&mut self, input: Input, pressed: bool) {
        self.resolver.button(input, pressed, self.now_ms);
        self.collect();
    }

    /// One notch of the wheel, up or down: with Ctrl held it adjusts the stance where
    /// something binds that, and is free for another action otherwise.
    pub fn wheel(&mut self, up: bool) {
        self.resolver.wheel(
            if up { Input::WheelUp } else { Input::WheelDown },
            self.now_ms,
        );
        self.collect();
    }

    /// A pad stick's deflection, -1 to 1 (its dead zone taken out; at rest 0).
    pub fn stick(&mut self, input: Input, value: f64) {
        self.resolver.stick(input, value, self.now_ms);
    }

    /// A key of the default map went down or up; returns the first window action that fired
    /// (the rest stay queued for [`Controls::take_actions`]).
    pub fn key(&mut self, key: Key, pressed: bool) -> Option<Action> {
        self.input(key.input(), pressed);
        self.take_actions().into_iter().next()
    }

    /// The mouse moved by `dx`, `dy` pixels (right and down positive): right turns right
    /// (clockwise seen from above), up looks up, as far as the `look_x` and `look_y` bindings
    /// count it. The pitch stays within 85 degrees, and one event turns at most
    /// [`MAX_LOOK_PIXELS`]' worth.
    pub fn look(&mut self, dx: f64, dy: f64) {
        let clean = |v: f64| {
            if v.is_finite() {
                v.clamp(-MAX_LOOK_PIXELS, MAX_LOOK_PIXELS)
            } else {
                0.0
            }
        };
        self.resolver.motion(Input::MouseX, clean(dx));
        self.resolver.motion(Input::MouseY, clean(dy));
        self.turn_view();
    }

    /// A pad's right stick turned the view by `dyaw_deg` (counter-clockwise positive) and
    /// tilted it by `dpitch_deg` (up positive), as the look bindings count it.
    pub fn pad_look(&mut self, dyaw_deg: f64, dpitch_deg: f64) {
        if dyaw_deg.is_finite() {
            self.resolver
                .motion(Input::PadRightStickX, -dyaw_deg / LOOK_DEG_PER_PIXEL);
        }
        if dpitch_deg.is_finite() {
            self.resolver
                .motion(Input::PadRightStickY, -dpitch_deg / LOOK_DEG_PER_PIXEL);
        }
        self.turn_view();
    }

    /// Applies what the look actions gathered since the last call.
    fn turn_view(&mut self) {
        let dx = self.resolver.take_relative("look_x");
        let dy = self.resolver.take_relative("look_y");
        self.yaw_deg = wrap_deg(self.yaw_deg - dx * LOOK_DEG_PER_PIXEL);
        self.pitch_deg =
            (self.pitch_deg - dy * LOOK_DEG_PER_PIXEL).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
    }

    /// The left mouse button went down or up (fire, unless the map says otherwise).
    pub fn set_fire(&mut self, held: bool) {
        self.input(Input::MouseLeft, held);
    }

    /// The pointer was released: the mouse's buttons are let go, the keys stay.
    pub fn release_mouse(&mut self) {
        self.resolver.release_mouse();
    }

    /// Turns the view by `dyaw_deg` (counter-clockwise positive) and tilts it by `dpitch_deg`
    /// (up positive); the pitch stays within 85 degrees.
    pub fn turn(&mut self, dyaw_deg: f64, dpitch_deg: f64) {
        if dyaw_deg.is_finite() {
            self.yaw_deg = wrap_deg(self.yaw_deg + dyaw_deg);
        }
        if dpitch_deg.is_finite() {
            self.pitch_deg = (self.pitch_deg + dpitch_deg).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
        }
    }

    /// Faces `yaw_deg` (a restart puts the character back as it stood).
    pub fn face(&mut self, yaw_deg: f64) {
        if yaw_deg.is_finite() {
            self.yaw_deg = wrap_deg(yaw_deg);
        }
    }

    /// The facing, degrees, 0 to 360.
    pub fn yaw_deg(&self) -> f64 {
        self.yaw_deg
    }

    /// The camera's tilt, degrees, up positive.
    pub fn pitch_deg(&self) -> f64 {
        self.pitch_deg
    }

    /// The window actions that fired since the last take, in order.
    pub fn take_actions(&mut self) -> Vec<Action> {
        self.actions.drain(..).collect()
    }

    /// Moves the window actions the resolver fired into the queue.
    fn collect(&mut self) {
        for id in self.resolver.take_fired() {
            if let Some(action) = Action::of(id) {
                self.actions.push_back(action);
            }
        }
    }

    /// The input record of the actions on now (a tap that ended counts until the tick), the
    /// look, and the relative axes' change since the last tick.
    pub fn record(&self) -> InputRecord {
        let extra = ACTIONS
            .iter()
            .filter(|a| a.output == Output::Input && !OWN_FIELDS.contains(&a.id))
            .map(|a| {
                let value = match a.kind {
                    Kind::Button => Value::Bool(self.resolver.level(a.id)),
                    Kind::Axis => json!(self.resolver.axis(a.id)),
                    Kind::Relative => json!(self.resolver.relative(a.id)),
                };
                (a.id, value)
            })
            .collect();
        InputRecord {
            forward: self.resolver.axis("move_forward"),
            right: self.resolver.axis("move_right"),
            yaw_deg: self.yaw_deg,
            run: self.resolver.level("run"),
            jump: self.resolver.level("jump"),
            interact: self.resolver.level("interact"),
            pitch_deg: self.pitch_deg,
            fire: self.resolver.level("fire"),
            extra,
        }
    }

    /// A tick ran with the current record: the taps have been seen and the relative axes
    /// start over (their change is the next tick's). A hold or a long press that is due
    /// fires its window action here too.
    pub fn ticked(&mut self) {
        self.resolver.ticked();
        self.collect();
    }

    /// Lets go of every input (the window lost the focus and will not hear them come up).
    pub fn release_all(&mut self) {
        self.resolver.release_all();
        self.actions.clear();
    }
}
