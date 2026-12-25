//! Reads the connected gamepad with `gilrs` (natively and, through the browser's Gamepad API,
//! on the web) into [`PadStep`]s. The mapping from there on is the pure [`crate::pad`].

use crate::pad::PadStep;
#[cfg(any(target_arch = "wasm32", feature = "native-gamepad"))]
use crate::pad::{PadState, push_step};
#[cfg(any(target_arch = "wasm32", feature = "native-gamepad"))]
use gilrs::{Axis, Button, EventType, Gamepad, GamepadId, Gilrs};

/// The gamepads of the machine: the one that was touched last is the one that plays.
pub struct Pads {
    #[cfg(any(target_arch = "wasm32", feature = "native-gamepad"))]
    gilrs: Option<Gilrs>,
    #[cfg(any(target_arch = "wasm32", feature = "native-gamepad"))]
    active: Option<GamepadId>,
}

/// Natively without the `native-gamepad` feature there is no backend: no pad ever reports.
#[cfg(not(any(target_arch = "wasm32", feature = "native-gamepad")))]
impl Pads {
    /// No backend.
    pub fn new() -> Pads {
        Pads {}
    }

    /// Always the neutral state.
    pub fn poll(&mut self) -> Vec<PadStep> {
        vec![PadStep::default()]
    }
}

#[cfg(any(target_arch = "wasm32", feature = "native-gamepad"))]
impl Pads {
    /// Opens the gamepad backend; without one (an unsupported platform) no pad ever reports.
    pub fn new() -> Pads {
        let gilrs = Gilrs::new().ok();
        let active = gilrs.as_ref().and_then(|g| {
            g.gamepads()
                .find(|(_, pad)| pad.is_connected())
                .map(|(id, _)| id)
        });
        Pads { gilrs, active }
    }

    /// Takes in the events since the last call: the active pad after each of its buttons'
    /// events, in order and with its age, and as it is now last; the neutral state when no pad
    /// is connected.
    pub fn poll(&mut self) -> Vec<PadStep> {
        let mut steps = Vec::new();
        let Some(gilrs) = &mut self.gilrs else {
            return vec![PadStep::default()];
        };
        while let Some(event) = gilrs.next_event() {
            match event.event {
                EventType::Disconnected if self.active == Some(event.id) => self.active = None,
                EventType::Disconnected | EventType::Dropped => {}
                _ => self.active = Some(event.id),
            }
            if matches!(
                event.event,
                EventType::ButtonPressed(..)
                    | EventType::ButtonReleased(..)
                    | EventType::ButtonChanged(..)
            ) {
                let step = PadStep {
                    state: state_of(&gilrs.gamepad(event.id)),
                    age_ms: age_ms(event.time),
                };
                push_step(&mut steps, step);
            }
        }
        if self.active.is_none() {
            self.active = gilrs
                .gamepads()
                .find(|(_, pad)| pad.is_connected())
                .map(|(id, _)| id);
        }
        let now = self
            .active
            .map(|id| state_of(&gilrs.gamepad(id)))
            .unwrap_or_default();
        push_step(
            &mut steps,
            PadStep {
                state: now,
                age_ms: None,
            },
        );
        steps
    }
}

/// How long ago a pad's event was, milliseconds, by the time the system gave it; `None` for
/// one from the future (the clock was set back).
#[cfg(all(not(target_arch = "wasm32"), feature = "native-gamepad"))]
fn age_ms(time: std::time::SystemTime) -> Option<f64> {
    Some(time.elapsed().ok()?.as_secs_f64() * 1000.0)
}

/// The browser's pad has no events: it is read once a frame, and what changed since is given
/// that moment's time.
#[cfg(target_arch = "wasm32")]
fn age_ms(_: std::time::SystemTime) -> Option<f64> {
    None
}

/// A pad as it is; the neutral state when it is not connected.
#[cfg(any(target_arch = "wasm32", feature = "native-gamepad"))]
fn state_of(pad: &Gamepad<'_>) -> PadState {
    if !pad.is_connected() {
        return PadState::default();
    }
    let axis = |a: Axis| f64::from(pad.value(a));
    let trigger = |b: Button| {
        pad.button_data(b).map_or_else(
            || f64::from(u8::from(pad.is_pressed(b))),
            |d| f64::from(d.value()),
        )
    };
    PadState {
        left_x: axis(Axis::LeftStickX),
        left_y: axis(Axis::LeftStickY),
        right_x: axis(Axis::RightStickX),
        right_y: axis(Axis::RightStickY),
        left_trigger: trigger(Button::LeftTrigger2),
        right_trigger: trigger(Button::RightTrigger2),
        left_thumb: pad.is_pressed(Button::LeftThumb),
        right_thumb: pad.is_pressed(Button::RightThumb),
        left_bumper: pad.is_pressed(Button::LeftTrigger),
        right_bumper: pad.is_pressed(Button::RightTrigger),
        south: pad.is_pressed(Button::South),
        east: pad.is_pressed(Button::East),
        north: pad.is_pressed(Button::North),
        west: pad.is_pressed(Button::West),
        start: pad.is_pressed(Button::Start),
        select: pad.is_pressed(Button::Select),
        mode: pad.is_pressed(Button::Mode),
        dpad_up: pad.is_pressed(Button::DPadUp),
        dpad_down: pad.is_pressed(Button::DPadDown),
        dpad_left: pad.is_pressed(Button::DPadLeft),
        dpad_right: pad.is_pressed(Button::DPadRight),
    }
}

impl Default for Pads {
    fn default() -> Pads {
        Pads::new()
    }
}
