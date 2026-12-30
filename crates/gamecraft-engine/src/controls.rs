//! Controls as data: actions, bindings, the layered map and the resolver.
//!
//! The window's keys were hard-coded. They are an *action map* now: named actions (buttons
//! such as `fire` and `jump`, held axes such as `move_forward`, relative axes such as
//! `look_x` and `stance_adjust`), each with a list of *bindings*: a device input ([`Input`]),
//! optional modifiers ([`Modifiers`]), a trigger ([`Trigger`]) and, for an axis, a scale.
//! Where a binding comes from is layered: the built-in defaults, then a pack's
//! `controls.json`, then the user's own overrides ([`Source`]); for each action the top layer
//! that has it wins. The [`Resolver`] turns device events and a time into the actions' levels,
//! edges and values: a tap shorter than a tick still reaches one, a hold, a toggle, a double
//! tap and a long press are told apart, and a binding with modifiers wins over the same input
//! without them (Ctrl and the wheel adjust the stance; the plain wheel stays free).
//!
//! One button can do two things: a `click` trigger flips its action on a short press's
//! release, a `hold` trigger turns another (or the same) action on from the hold's time
//! ([`HOLD_MS`], or the controls file's `hold_ms`) until the button is let go; the two are
//! never both a conflict.
//!
//! The host commands `input.actions`, `input.bind`, `input.unbind`, `input.reset` and
//! `input.conflicts` (`gamecraft-automation`) read and change the map of a host; the file
//! format is in `docs/design/controls.md`.
//!
//! The engine's actions are not all a game needs (a radio, an inventory, a weapon inspected).
//! A controls file declares its own actions too ([`Decl`], `docs/design/controls.md`, *A
//! pack's own actions*): a name, a kind, a label and a group, with bindings like any other.
//! A declared action never shadows an engine action (its name is refused), feeds `sim.input`
//! as one of the record's `actions`, and is known to the simulation by name and value alone.
//!
//! Pure data and logic (layer L3): no device, no window, no file and no clock. A key is named
//! as winit names the physical key (`KeyW`, `F1`, `ShiftLeft`), whatever the layout, and the
//! window maps its device library's codes onto [`Input`]. Time is handed in milliseconds by
//! the caller, which makes every trigger testable with a fake clock.

use crate::spec::nearest;
use gamecraft_sim::actions::{is_action_name, is_group_name};
use gamecraft_world::format::Format;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// The name of the file a pack or a user keeps a layer in.
pub const CONTROLS_FILE: &str = "controls.json";
/// What a controls file says it is: `{"gamecraft_controls": 1, "bindings": {...}}`.
pub const FILE_KEY: &str = "gamecraft_controls";
/// The version of the controls file this reads and writes (`gamecraft_controls`).
pub const FILE_VERSION: u32 = 1;
/// The controls file format: its version key ([`FILE_KEY`]), the version this engine writes
/// ([`FILE_VERSION`]) and the steps from older versions. Every file ever written is version 1,
/// so there are no steps; a file without the key is version 1 too (`docs/design/formats.md`).
pub const FILE_FORMAT: Format = Format {
    kind: "a controls file",
    key: FILE_KEY,
    current: FILE_VERSION,
    steps: &[],
};
/// The key of the bindings in a controls file.
pub const BINDINGS_KEY: &str = "bindings";
/// The key of the actions a controls file declares.
pub const ACTIONS_KEY: &str = "actions";
/// The key of the rules a controls file declares (*A rule: an action that means another*).
pub const RULES_KEY: &str = "rules";
/// Most rules one controls file declares.
pub const MAX_RULES: usize = 16;
/// The largest controls file read, bytes: a safety net, not a limit of the design.
pub const MAX_CONTROLS_BYTES: usize = 1024 * 1024;
/// Most bindings one action may have.
pub const MAX_BINDINGS: usize = 16;
/// Most actions one controls file declares.
pub const MAX_DECLARED: usize = 64;
/// Most characters of a declared action's label.
pub const MAX_LABEL_CHARS: usize = 64;
/// The group a declared action is shown under when its file names none.
pub const DEFAULT_GROUP: &str = "other";

/// How long a `hold` binding must be held before it turns on, milliseconds, unless a
/// controls file says otherwise ([`ActionMap::hold_ms`]).
pub const HOLD_MS: f64 = 200.0;
/// The largest `hold_ms` a controls file may give, milliseconds.
pub const HOLD_MS_MAX: f64 = 5000.0;
/// The key of the hold's time in a controls file.
pub const HOLD_MS_KEY: &str = "hold_ms";
/// The window of a `double_tap`: two presses this close together count, milliseconds.
pub const DOUBLE_TAP_MS: f64 = 300.0;
/// How long a `long_press` must be held before it fires once, milliseconds.
pub const LONG_PRESS_MS: f64 = 500.0;
/// How far the view turns per pixel of mouse movement, degrees: the unit the look actions
/// convert a pad's stick into (the stick gives degrees, the mouse gives pixels).
pub const LOOK_DEG_PER_PIXEL: f64 = 0.12;
/// How far the camera tilts up or down at most, degrees.
pub const PITCH_LIMIT_DEG: f64 = 85.0;
/// The largest mouse movement taken from one event, pixels: a browser can report a wild jump
/// when the pointer locks, which must not spin the view.
pub const MAX_LOOK_PIXELS: f64 = 400.0;

/// The device inputs, named as a file names them. The keys are winit's names of the physical
/// keys (`KeyW`, `Digit1`, `F1`, `ShiftLeft`, `NumpadAdd`), the mouse has its buttons, its
/// motion (`MouseX`, `MouseY`, pixels right and down), and the wheel's notches; a pad has its
/// buttons (gilrs's names), its triggers as buttons and its sticks as axes.
macro_rules! inputs {
    ($($name:ident),* $(,)?) => {
        /// A device input, named as a file names it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Input {
            $(
                #[doc = concat!("`", stringify!($name), "`.")]
                $name,
            )*
        }

        impl Input {
            /// Every input, in the order of the file format's list.
            pub const ALL: &'static [Input] = &[$(Input::$name),*];

            /// Its name in files and commands.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Input::$name => stringify!($name),)*
                }
            }

            /// The input as a person reads it on a prompt: a letter or a digit alone (`F`,
            /// `3`), the arrows as arrows, else its name (`Space`, `MouseLeft`).
            pub fn label(self) -> String {
                let name = self.name();
                if let Some(letter) = name.strip_prefix("Key").filter(|l| l.len() == 1) {
                    return letter.to_string();
                }
                if let Some(digit) = name.strip_prefix("Digit").filter(|d| d.len() == 1) {
                    return digit.to_string();
                }
                name.to_string()
            }

            /// The input of a name (the same case as [`Input::name`]).
            pub fn parse(name: &str) -> Option<Input> {
                match name {
                    $(stringify!($name) => Some(Input::$name),)*
                    _ => None,
                }
            }
        }
    };
}

inputs! {
    Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1, Digit2,
    Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Equal,
    IntlBackslash, IntlRo, IntlYen, KeyA, KeyB, KeyC, KeyD, KeyE,
    KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM,
    KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU,
    KeyV, KeyW, KeyX, KeyY, KeyZ, Minus, Period, Quote,
    Semicolon, Slash, AltLeft, AltRight, Backspace, CapsLock, ContextMenu, ControlLeft,
    ControlRight, Enter, SuperLeft, SuperRight, ShiftLeft, ShiftRight, Space, Tab,
    Convert, KanaMode, Lang1, Lang2, Lang3, Lang4, Lang5, NonConvert,
    Delete, End, Help, Home, Insert, PageDown, PageUp, ArrowDown,
    ArrowLeft, ArrowRight, ArrowUp, NumLock, Numpad0, Numpad1, Numpad2, Numpad3,
    Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9, NumpadAdd, NumpadBackspace,
    NumpadClear, NumpadClearEntry, NumpadComma, NumpadDecimal, NumpadDivide, NumpadEnter, NumpadEqual, NumpadHash,
    NumpadMemoryAdd, NumpadMemoryClear, NumpadMemoryRecall, NumpadMemoryStore, NumpadMemorySubtract, NumpadMultiply, NumpadParenLeft, NumpadParenRight,
    NumpadStar, NumpadSubtract, Escape, Fn, FnLock, PrintScreen, ScrollLock, Pause,
    BrowserBack, BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop, Eject,
    LaunchApp1, LaunchApp2, LaunchMail, MediaPlayPause, MediaSelect, MediaStop, MediaTrackNext, MediaTrackPrevious,
    Power, Sleep, AudioVolumeDown, AudioVolumeMute, AudioVolumeUp, WakeUp, Meta, Hyper,
    Turbo, Abort, Resume, Suspend, Again, Copy, Cut, Find,
    Open, Paste, Props, Select, Undo, Hiragana, Katakana, F1,
    F2, F3, F4, F5, F6, F7, F8, F9,
    F10, F11, F12, F13, F14, F15, F16, F17,
    F18, F19, F20, F21, F22, F23, F24, F25,
    F26, F27, F28, F29, F30, F31, F32, F33,
    F34, F35,
    MouseLeft,
    MouseRight,
    MouseMiddle,
    MouseBack,
    MouseForward,
    MouseX,
    MouseY,
    WheelUp,
    WheelDown,
    PadSouth,
    PadEast,
    PadNorth,
    PadWest,
    PadSelect,
    PadStart,
    PadMode,
    PadLeftThumb,
    PadRightThumb,
    PadDpadUp,
    PadDpadDown,
    PadDpadLeft,
    PadDpadRight,
    PadLeftTrigger,
    PadRightTrigger,
    PadLeftTrigger2,
    PadRightTrigger2,
    PadLeftStickX,
    PadLeftStickY,
    PadRightStickX,
    PadRightStickY,
}

/// Where an input comes from. The last device used owns the held axes of a group
/// ([`Resolver::stick`]): a stick moved off centre takes them from the keys, and a key
/// pressed takes them back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    /// The keys.
    Keyboard,
    /// The mouse: its buttons, the wheel and its motion.
    Mouse,
    /// A gamepad.
    Pad,
}

impl Device {
    /// Its name, as the listing gives it.
    pub const fn name(self) -> &'static str {
        match self {
            Device::Keyboard => "keyboard",
            Device::Mouse => "mouse",
            Device::Pad => "pad",
        }
    }
}

/// What an input measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    /// Down or up: a key, a mouse button, a pad button.
    Button,
    /// A stick's deflection, -1 to 1.
    Stick,
    /// A movement since the last event (the mouse), with no down and no up.
    Motion,
    /// One notch at a time: the wheel, which acts as a button that is down for one instant.
    Wheel,
}

impl InputKind {
    /// Its name, as an error gives it.
    pub const fn name(self) -> &'static str {
        match self {
            InputKind::Button => "a button",
            InputKind::Stick => "a stick",
            InputKind::Motion => "the mouse's motion",
            InputKind::Wheel => "the wheel",
        }
    }
}

/// A key that modifies another: held while that other is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    /// Either Control key.
    Ctrl,
    /// Either Shift key.
    Shift,
    /// Either Alt key.
    Alt,
}

impl Modifier {
    /// Its name in files and commands.
    pub const fn name(self) -> &'static str {
        match self {
            Modifier::Ctrl => "ctrl",
            Modifier::Shift => "shift",
            Modifier::Alt => "alt",
        }
    }

    /// The modifier of a name, in any case.
    pub fn parse(name: &str) -> Option<Modifier> {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Some(Modifier::Ctrl),
            "shift" => Some(Modifier::Shift),
            "alt" | "option" => Some(Modifier::Alt),
            _ => None,
        }
    }
}

/// Which modifiers a binding wants, or which are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Modifiers {
    /// Either Control key.
    pub ctrl: bool,
    /// Either Shift key.
    pub shift: bool,
    /// Either Alt key.
    pub alt: bool,
}

impl Modifiers {
    /// None.
    pub const NONE: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: false,
    };

    /// Only `modifier`.
    pub const fn only(modifier: Modifier) -> Modifiers {
        match modifier {
            Modifier::Ctrl => Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            },
            Modifier::Shift => Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
            Modifier::Alt => Modifiers {
                alt: true,
                ..Modifiers::NONE
            },
        }
    }

    /// The modifiers of the keys in `held`.
    pub fn of(held: &BTreeSet<Input>) -> Modifiers {
        held.iter().fold(Modifiers::NONE, |mods, input| {
            input.modifier().map_or(mods, |m| mods.with(m))
        })
    }

    /// The same with `modifier` as well.
    pub const fn with(self, modifier: Modifier) -> Modifiers {
        match modifier {
            Modifier::Ctrl => Modifiers { ctrl: true, ..self },
            Modifier::Shift => Modifiers {
                shift: true,
                ..self
            },
            Modifier::Alt => Modifiers { alt: true, ..self },
        }
    }

    /// Whether every modifier `wanted` is among these.
    pub const fn contains(self, wanted: Modifiers) -> bool {
        (!wanted.ctrl || self.ctrl) && (!wanted.shift || self.shift) && (!wanted.alt || self.alt)
    }

    /// How many modifiers.
    pub const fn count(self) -> usize {
        self.ctrl as usize + self.shift as usize + self.alt as usize
    }

    /// Their names, in a fixed order.
    pub fn names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.ctrl {
            names.push(Modifier::Ctrl.name());
        }
        if self.shift {
            names.push(Modifier::Shift.name());
        }
        if self.alt {
            names.push(Modifier::Alt.name());
        }
        names
    }

    /// `ctrl+shift`, or the empty string for none.
    pub fn describe(self) -> String {
        self.names().join("+")
    }
}

/// When a button binding acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// On while held; fires when pressed. The default.
    Press,
    /// Fires when let go; nothing while it is held.
    Release,
    /// On from [`HOLD_MS`] after the press until it is let go; a shorter press does nothing.
    Hold,
    /// A press let go within the hold's time flips it on or off, on its release; a longer
    /// press is no click (it is a [`Trigger::Hold`]'s, on another action or this one's
    /// binding). The hold's time is [`HOLD_MS`] or what a controls file says
    /// ([`ActionMap::hold_ms`]).
    Click,
    /// Each press flips it on or off; fires when it turns on.
    Toggle,
    /// Two presses within [`DOUBLE_TAP_MS`] flip it on or off, as a toggle by a double tap.
    DoubleTap,
    /// Fires once after [`LONG_PRESS_MS`], for one tick, held on or not.
    LongPress,
    /// A press let go within the hold's time fires once, for one tick, on its release; a
    /// longer press is no tap (it is a [`Trigger::Hold`]'s or a [`Trigger::LongPress`]'s, on
    /// another action or this one's binding), and nothing is on while it is held. Beside a
    /// `hold` or a `long_press` of another action on one input it is no conflict: a press is
    /// one or the other (`docs/design/controls.md`, *A tap beside a hold*).
    Tap,
}

impl Trigger {
    /// Every trigger, in the order the file format lists them.
    pub const ALL: &'static [Trigger] = &[
        Trigger::Press,
        Trigger::Release,
        Trigger::Hold,
        Trigger::Click,
        Trigger::Toggle,
        Trigger::DoubleTap,
        Trigger::LongPress,
        Trigger::Tap,
    ];

    /// Its name in files and commands.
    pub const fn name(self) -> &'static str {
        match self {
            Trigger::Press => "press",
            Trigger::Release => "release",
            Trigger::Hold => "hold",
            Trigger::Click => "click",
            Trigger::Toggle => "toggle",
            Trigger::DoubleTap => "double_tap",
            Trigger::LongPress => "long_press",
            Trigger::Tap => "tap",
        }
    }

    /// The trigger of a name; `None` and the nearest one for any other.
    pub fn parse(name: &str) -> Result<Trigger, Option<&'static str>> {
        for trigger in Trigger::ALL {
            if trigger.name() == name {
                return Ok(*trigger);
            }
        }
        Err(nearest(name, Trigger::ALL.iter().map(|t| t.name())))
    }
}

impl Input {
    /// What the input measures.
    pub const fn kind(self) -> InputKind {
        match self {
            Input::MouseX | Input::MouseY => InputKind::Motion,
            Input::WheelUp | Input::WheelDown => InputKind::Wheel,
            Input::PadLeftStickX
            | Input::PadLeftStickY
            | Input::PadRightStickX
            | Input::PadRightStickY => InputKind::Stick,
            _ => InputKind::Button,
        }
    }

    /// Whether the two are worked by the same hands: the keyboard, the mouse and its wheel
    /// are one pair (a player has both on the desk, so `fire` on MouseLeft picked to a key must
    /// not stay on the mouse too), the pad is the other. What a pick replaces
    /// ([`ActionMap::pick`]).
    pub const fn same_hands(self, other: Input) -> bool {
        match (self.device(), other.device()) {
            (Device::Pad, Device::Pad) => true,
            (Device::Pad, _) | (_, Device::Pad) => false,
            _ => true,
        }
    }

    /// Where it comes from.
    pub const fn device(self) -> Device {
        match self {
            Input::MouseLeft
            | Input::MouseRight
            | Input::MouseMiddle
            | Input::MouseBack
            | Input::MouseForward
            | Input::MouseX
            | Input::MouseY
            | Input::WheelUp
            | Input::WheelDown => Device::Mouse,
            Input::PadSouth
            | Input::PadEast
            | Input::PadNorth
            | Input::PadWest
            | Input::PadSelect
            | Input::PadStart
            | Input::PadMode
            | Input::PadLeftThumb
            | Input::PadRightThumb
            | Input::PadDpadUp
            | Input::PadDpadDown
            | Input::PadDpadLeft
            | Input::PadDpadRight
            | Input::PadLeftTrigger
            | Input::PadRightTrigger
            | Input::PadLeftTrigger2
            | Input::PadRightTrigger2
            | Input::PadLeftStickX
            | Input::PadLeftStickY
            | Input::PadRightStickX
            | Input::PadRightStickY => Device::Pad,
            _ => Device::Keyboard,
        }
    }

    /// The modifier this key is, if it is one.
    pub const fn modifier(self) -> Option<Modifier> {
        match self {
            Input::ControlLeft | Input::ControlRight => Some(Modifier::Ctrl),
            Input::ShiftLeft | Input::ShiftRight => Some(Modifier::Shift),
            Input::AltLeft | Input::AltRight => Some(Modifier::Alt),
            _ => None,
        }
    }

    /// The input name nearest to an unknown one, for the error that refuses it.
    pub fn nearest(name: &str) -> Option<&'static str> {
        nearest(name, Input::ALL.iter().map(|i| i.name()))
    }

    /// `Space`, or `ctrl+WheelUp`: the binding's short form.
    fn written(self, modifiers: Modifiers) -> String {
        let mut text = modifiers.describe();
        if !text.is_empty() {
            text.push('+');
        }
        text.push_str(self.name());
        text
    }
}

/// The state a [`Rule`] names: what the character is doing, as the input record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleState {
    /// The character aims down its sights: the record's `aiming` is on.
    Aiming,
}

impl RuleState {
    /// Every state, as in JSON.
    pub const NAMES: [&'static str; 1] = ["aiming"];

    /// The name as in JSON.
    pub const fn name(self) -> &'static str {
        match self {
            RuleState::Aiming => "aiming",
        }
    }

    /// The state of a name, `None` for any other.
    pub fn parse(name: &str) -> Option<RuleState> {
        (name == "aiming").then_some(RuleState::Aiming)
    }
}

/// A rule of a controls file (`docs/design/controls.md`, *A rule: an action that means
/// another*): while the character is in the state `while`, the button `action` means `means`
/// instead: it turns the one off and the other on, as if `means` were pressed. `means` left
/// out (`null` in a file) takes the rule of the layers below away for that state and action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The state the rule holds in.
    pub while_: RuleState,
    /// The action that is pressed.
    pub action: String,
    /// The action it means instead; `None` takes the rule away.
    pub means: Option<String>,
}

impl Rule {
    /// The rule as a controls file writes it.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "while": self.while_.name(),
            "action": self.action,
            "means": self.means,
        })
    }
}

/// One binding of an action: an input, the modifiers it wants, when it acts and how much it
/// counts for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Binding {
    /// The device input.
    pub input: Input,
    /// The keys that must be held with it.
    pub modifiers: Modifiers,
    /// When a button binding acts ([`Trigger::Press`] for an axis).
    pub trigger: Trigger,
    /// What an axis binding adds: +1 or -1 for a key, a factor for a stick, a step or a
    /// sensitivity for a relative axis (1 for a button).
    pub scale: f64,
    /// The player's word that the key stays another action's too ("keep both"): the pack's or
    /// the engine's binding of it does not give way ([`ActionMap::listed`]). It says something
    /// in the user's layer alone.
    pub shared: bool,
}

impl Binding {
    /// A plain press of `input`, counting for 1.
    pub const fn press(input: Input) -> Binding {
        Binding {
            input,
            modifiers: Modifiers::NONE,
            trigger: Trigger::Press,
            scale: 1.0,
            shared: false,
        }
    }

    /// The same binding, its key shared with the other actions that have it.
    pub const fn sharing(self) -> Binding {
        Binding {
            shared: true,
            ..self
        }
    }

    /// A binding of `input` with `trigger`.
    pub const fn trigger(input: Input, trigger: Trigger) -> Binding {
        Binding {
            trigger,
            ..Binding::press(input)
        }
    }

    /// A binding of `input` with `modifiers`.
    pub const fn with(input: Input, modifiers: Modifiers) -> Binding {
        Binding {
            modifiers,
            ..Binding::press(input)
        }
    }

    /// An axis binding of `input` counting for `scale`.
    pub const fn scaled(input: Input, scale: f64) -> Binding {
        Binding {
            scale,
            ..Binding::press(input)
        }
    }

    /// Whether the two bind the same input with the same modifiers, whatever their trigger
    /// and scale: what `input.unbind` looks for.
    pub fn same_key(&self, other: &Binding) -> bool {
        self.input == other.input && self.modifiers == other.modifiers
    }

    /// Whether a binding as written (the short form or the object) names `field` of its own:
    /// `trigger` or `scale`. The short form, and an object without the field, name nothing, so
    /// a pick may keep what the action had there ([`ActionMap::pick`]); one that names a
    /// trigger or a scale gets it, a `press` and a `-1` included.
    pub fn names(value: &Value, field: &str) -> bool {
        matches!(value.get(field), Some(named) if !named.is_null())
    }

    /// The binding as a file writes it: the short form when it is a plain press (`KeyW`,
    /// `ctrl+WheelUp`), else an object with what differs from a plain press.
    pub fn to_json(&self) -> Value {
        if self.trigger == Trigger::Press && self.scale == 1.0 && !self.shared {
            return Value::String(self.input.written(self.modifiers));
        }
        self.describe(Source::Default, false)
    }

    /// The binding as an object: `input`, `modifiers` (their names), `trigger` or `scale`
    /// when the action makes something of them, and `shared` when it is. With `source`, where
    /// it came from.
    pub fn describe(&self, source: Source, with_source: bool) -> Value {
        let mut object = Map::new();
        object.insert("input".into(), Value::String(self.input.name().into()));
        let modifiers: Vec<Value> = self
            .modifiers
            .names()
            .into_iter()
            .map(|n| Value::String(n.into()))
            .collect();
        object.insert("modifiers".into(), Value::Array(modifiers));
        if self.trigger != Trigger::Press || with_source {
            object.insert("trigger".into(), Value::String(self.trigger.name().into()));
        }
        if self.scale != 1.0 || with_source {
            object.insert("scale".into(), Value::from(self.scale));
        }
        if self.shared {
            object.insert("shared".into(), Value::Bool(true));
        }
        if with_source {
            object.insert("source".into(), Value::String(source.name().into()));
        }
        Value::Object(object)
    }

    /// The binding of a file's entry or a command's parameter (the short form or the
    /// object) for the action `id` of `kind`. The error says what is wrong, not where: the
    /// caller puts the entry's path in front.
    pub fn parse(id: &str, action_kind: Kind, value: &Value) -> Result<Binding, String> {
        let (input_name, modifiers, trigger, scale, shared) = match value {
            Value::String(text) => (text.as_str(), None, None, None, None),
            Value::Object(object) => {
                for key in object.keys() {
                    let names = ["input", "modifiers", "trigger", "scale", "shared"];
                    if !names.contains(&key.as_str()) {
                        return Err(match nearest(key, names.into_iter()) {
                            Some(near) => format!(
                                "unknown key `{key}`; did you mean `{near}`? A binding has \
                                 input, modifiers, trigger, scale and shared"
                            ),
                            None => format!(
                                "unknown key `{key}`; a binding has input, modifiers, trigger, \
                                 scale and shared"
                            ),
                        });
                    }
                }
                let input = object.get("input").and_then(Value::as_str).ok_or(
                    "a binding is a string (\"KeyW\", \"ctrl+WheelUp\") or an object \
                            with an `input`",
                )?;
                (
                    input,
                    object.get("modifiers"),
                    object.get("trigger"),
                    object.get("scale"),
                    object.get("shared"),
                )
            }
            other => {
                return Err(format!(
                    "a binding is a string (\"KeyW\", \"ctrl+WheelUp\") or an object, got {}",
                    value_kind(other)
                ));
            }
        };
        let mut binding = parse_written(id, action_kind, input_name)?;
        if let Some(modifiers) = modifiers {
            let list = modifiers.as_array().ok_or_else(|| {
                format!(
                    "`modifiers` is a list of names (ctrl, shift, alt), which has {}",
                    value_kind(modifiers)
                )
            })?;
            binding.modifiers = Modifiers::NONE;
            let mut names = Vec::new();
            for item in list {
                let name = item.as_str().ok_or_else(|| {
                    format!(
                        "`modifiers` is a list of names (ctrl, shift, alt), which has {}",
                        value_kind(item)
                    )
                })?;
                match Modifier::parse(name) {
                    Some(modifier) => binding.modifiers = binding.modifiers.with(modifier),
                    None => names.push(name.to_string()),
                }
            }
            if !names.is_empty() {
                return Err(format!(
                    "`modifiers` has {}; the modifiers are ctrl, shift and alt",
                    names.join(", ")
                ));
            }
        }
        if let Some(trigger) = trigger.filter(|t| !t.is_null()) {
            let name = trigger.as_str().ok_or_else(|| {
                format!(
                    "`trigger` is a name (press, release, ...), which has {}",
                    value_kind(trigger)
                )
            })?;
            let parsed = Trigger::parse(name).map_err(|near| match near {
                Some(near) => format!(
                    "`trigger` `{name}` is not known; did you mean `{near}`? The triggers are: \
                     press, release, hold, click, toggle, double_tap, long_press"
                ),
                None => format!(
                    "`trigger` `{name}` is not known; the triggers are: press, release, hold, \
                     click, toggle, double_tap, long_press"
                ),
            })?;
            binding.trigger = parsed;
        }
        if let Some(scale) = scale.filter(|s| !s.is_null()) {
            let number = scale.as_f64().filter(|s| s.is_finite()).ok_or_else(|| {
                format!(
                    "`scale` is a number (1, -1, 0.5), which has {}",
                    value_kind(scale)
                )
            })?;
            binding.scale = number;
        }
        if let Some(shared) = shared.filter(|s| !s.is_null()) {
            binding.shared = shared
                .as_bool()
                .ok_or_else(|| format!("`shared` is true or false, got {}", value_kind(shared)))?;
        }
        check_fits(id, action_kind, &binding)?;
        Ok(binding)
    }
}

/// The kind of a JSON value, as the end of the sentence "..., which has ...".
fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// The short form of a binding for the action `id` of `kind`: `KeyW`, `ctrl+WheelUp`. The
/// last item is the input, the ones before it are modifiers; each unknown one names its
/// nearest.
fn parse_written(id: &str, action_kind: Kind, text: &str) -> Result<Binding, String> {
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let (input_name, modifier_names) = match parts.split_last() {
        Some((input, modifiers)) => (*input, modifiers),
        None => return Err("a binding is not empty; name an input, like `KeyW`".to_string()),
    };
    let input = Input::parse(input_name).ok_or_else(|| unknown_input(input_name))?;
    let mut modifiers = Modifiers::NONE;
    for name in modifier_names {
        modifiers = modifiers.with(Modifier::parse(name).ok_or_else(|| {
            format!(
                "`{name}` is not a modifier; the modifiers are ctrl, shift and alt (as in \
                 ctrl+shift+KeyW)"
            )
        })?);
    }
    check_fits(id, action_kind, &Binding::with(input, modifiers))?;
    Ok(Binding::with(input, modifiers))
}

/// `unknown input `x`; did you mean `y`?`
fn unknown_input(name: &str) -> String {
    match Input::nearest(name) {
        Some(near) => format!("unknown input `{name}`; did you mean `{near}`?"),
        None => format!(
            "unknown input `{name}`; inputs are keys by their physical name (KeyW, Space, \
             F1), mouse buttons (MouseLeft), the wheel (WheelUp, WheelDown) and pad buttons \
             and sticks (PadSouth, PadLeftStickX)"
        ),
    }
}

/// Checks that `binding` fits the action `id` of `kind`; the error names the action, the input
/// and what fits.
fn check_fits(id: &str, action_kind: Kind, binding: &Binding) -> Result<(), String> {
    if id == "stance_cycle"
        && (binding.input.kind() != InputKind::Button || binding.trigger != Trigger::Press)
    {
        return Err(
            "`stance_cycle` needs a button with the `press` trigger; it handles click and hold itself"
                .to_string(),
        );
    }
    let fits = match action_kind {
        Kind::Button => matches!(binding.input.kind(), InputKind::Button | InputKind::Wheel),
        Kind::Axis => matches!(binding.input.kind(), InputKind::Button | InputKind::Stick),
        Kind::Relative => matches!(
            binding.input.kind(),
            InputKind::Button | InputKind::Stick | InputKind::Motion | InputKind::Wheel
        ),
    };
    if !fits {
        return Err(format!(
            "`{}` is {} and cannot be bound to `{}`, which is {}",
            binding.input.name(),
            binding.input.kind().name(),
            id,
            match action_kind {
                Kind::Button => {
                    "a button: bind a key, a mouse button, the wheel or a pad button"
                }
                Kind::Axis => "a held axis: bind a key (it gives -1 or 1) or a pad stick",
                Kind::Relative => {
                    "a relative axis: bind the wheel, a pad stick or the mouse's motion"
                }
            }
        ));
    }
    if action_kind != Kind::Button && binding.trigger != Trigger::Press {
        return Err(format!(
            "`trigger` goes with a button's binding; `{id}` is an axis"
        ));
    }
    if action_kind == Kind::Button && binding.scale != 1.0 {
        return Err(format!(
            "`scale` goes with an axis's binding; `{id}` is a button"
        ));
    }
    if binding.scale != 1.0 && binding.scale.abs() < 1e-9 {
        return Err(
            "`scale` is 0, which adds nothing; give -1, 1 or a factor like 0.5".to_string(),
        );
    }
    Ok(())
}

/// What an action is: a button (down or up), a held axis (-1 to 1) or a relative axis (a
/// change per event, added up between two ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// On or off.
    Button,
    /// A value from -1 to 1 while it is held.
    Axis,
    /// A change per event: the look, a notch of the wheel.
    Relative,
}

impl Kind {
    /// Its name, as the listing gives it.
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Button => "button",
            Kind::Axis => "axis",
            Kind::Relative => "relative",
        }
    }

    /// Every kind, in the order a file names them.
    pub const ALL: &'static [Kind] = &[Kind::Button, Kind::Axis, Kind::Relative];

    /// The kind of a name; `Err` with the nearest one for any other.
    pub fn parse(name: &str) -> Result<Kind, Option<&'static str>> {
        for kind in Kind::ALL {
            if kind.name() == name {
                return Ok(*kind);
            }
        }
        Err(nearest(name, Kind::ALL.iter().map(|k| k.name())))
    }
}

/// Who acts on an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// A field of `sim.input` (when the engine lists it).
    Input,
    /// The window itself (pause, restart, the view, the pointer), or a mode of the window
    /// that is on (the game master's keys, `gamecraft-gm`).
    Window,
}

impl Output {
    /// Its name, as the listing gives it.
    pub const fn name(self) -> &'static str {
        match self {
            Output::Input => "input",
            Output::Window => "window",
        }
    }
}

/// The part of the listing an action is shown under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Walking, running, jumping, the stance, leaning.
    Movement,
    /// The weapon.
    Combat,
    /// The camera and the view.
    View,
    /// The world's things and the window.
    Interface,
    /// The game master's mode of the window: bound only while the world turns the mode on
    /// (`docs/design/controls.md`, *A mode's layer*).
    GameMaster,
    /// Driving a vehicle from a driver's seat: bound only by the driving mode's layer
    /// (`docs/design/controls.md`, *Driving*).
    Vehicles,
    /// A group the engine does not have, of an action a controls file declares: every such
    /// group shares the device ownership of its held axes ([`Resolver::stick`]).
    Other,
}

impl Group {
    /// Its name, as the listing gives it.
    pub const fn name(self) -> &'static str {
        match self {
            Group::Movement => "movement",
            Group::Combat => "combat",
            Group::View => "view",
            Group::Interface => "interface",
            Group::GameMaster => "game_master",
            Group::Vehicles => "vehicles",
            Group::Other => "other",
        }
    }

    /// The engine's group of a name a controls file gives; `None` for a group of the pack's own.
    pub fn parse(name: &str) -> Option<Group> {
        match name {
            "movement" => Some(Group::Movement),
            "combat" => Some(Group::Combat),
            "view" => Some(Group::View),
            "interface" => Some(Group::Interface),
            "game_master" => Some(Group::GameMaster),
            "vehicles" => Some(Group::Vehicles),
            _ => None,
        }
    }

    /// Where the listing shows the group among the others.
    pub const fn rank(self) -> u8 {
        match self {
            Group::Movement => 0,
            Group::Combat => 1,
            Group::View => 2,
            Group::Interface => 3,
            Group::GameMaster => 4,
            Group::Vehicles => 5,
            Group::Other => 6,
        }
    }
}

/// Who declares an action: the engine, or a controls file (`docs/design/controls.md`, *A
/// pack's own actions*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// One of the engine's [`ACTIONS`].
    Engine,
    /// One a pack's or the user's `controls.json` declares ([`Decl`]).
    Pack,
}

impl Owner {
    /// Its name, as the listing gives it.
    pub const fn name(self) -> &'static str {
        match self {
            Owner::Engine => "engine",
            Owner::Pack => "pack",
        }
    }
}

/// An action a person or an agent can ask for by name: the engine's own or one a controls file
/// declares. The engine's are [`ACTIONS`], with ids and labels that live as long as the program;
/// a declared one's are the file's.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    /// Its id, as a file and a command name it.
    pub id: Cow<'static, str>,
    /// What a menu would show.
    pub label: Cow<'static, str>,
    /// The group it belongs to: where the listing shows it, and whose held axes it shares
    /// with ([`Resolver::stick`]). A declared action in a group of the pack's own is [`Group::Other`].
    pub group: Group,
    /// The part of the listing it is shown under, as the file names it: the engine's group,
    /// or the pack's own.
    pub group_name: Cow<'static, str>,
    /// Button, held axis or relative axis.
    pub kind: Kind,
    /// Who acts on it.
    pub output: Output,
    /// Whether a tap shorter than a tick still counts for one tick ([`Resolver::level`]):
    /// true of what a tap must do (`jump`, `interact`, `reload`, the stance and leaning), false
    /// of what is held (`run`, `fire` follows the key at once).
    pub tap: bool,
    /// Who declares it.
    pub owner: Owner,
    /// The built-in bindings; none for a declared action (its file gives its own).
    pub defaults: &'static [Binding],
}

const fn action(
    id: &'static str,
    label: &'static str,
    group: Group,
    kind: Kind,
    output: Output,
    tap: bool,
    defaults: &'static [Binding],
) -> Action {
    Action {
        id: Cow::Borrowed(id),
        label: Cow::Borrowed(label),
        group,
        group_name: Cow::Borrowed(group.name()),
        kind,
        output,
        tap,
        owner: Owner::Engine,
        defaults,
    }
}

/// An action a controls file declares (`docs/design/controls.md`, *A pack's own actions*):
/// what the file says of it, without its bindings (those are the layer's, like any action's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decl {
    /// Its name, as `sim.input`'s `actions` and a trigger's `action` event name it: 1 to
    /// [`gamecraft_sim::actions::MAX_NAME_CHARS`] characters, a lowercase letter, then lowercase
    /// letters, digits and `_`; never an engine action's id.
    pub name: String,
    /// What a menu would show: 1 to [`MAX_LABEL_CHARS`] characters.
    pub label: String,
    /// The part of the listing it is shown under: one of the engine's groups by name, or the
    /// pack's own ([`DEFAULT_GROUP`] when the file names none).
    pub group: String,
    /// Button, held axis or relative axis.
    pub kind: Kind,
}

impl Decl {
    /// The action as the map and the resolver hold it: it feeds `sim.input`, as every declared
    /// action does, and a tap of its button reaches one tick.
    pub fn action(&self) -> Action {
        Action {
            id: Cow::Owned(self.name.clone()),
            label: Cow::Owned(self.label.clone()),
            group: Group::parse(&self.group).unwrap_or(Group::Other),
            group_name: Cow::Owned(self.group.clone()),
            kind: self.kind,
            output: Output::Input,
            tap: true,
            owner: Owner::Pack,
            defaults: &[],
        }
    }
}

/// Every action, in the order the listing shows them: by group, then as a person uses them.
pub const ACTIONS: &[Action] = &[
    action(
        "move_forward",
        "Walk forward",
        Group::Movement,
        Kind::Axis,
        Output::Input,
        false,
        &[
            Binding::scaled(Input::KeyW, 1.0),
            Binding::scaled(Input::KeyS, -1.0),
            Binding::scaled(Input::PadLeftStickY, 1.0),
        ],
    ),
    action(
        "move_right",
        "Strafe right",
        Group::Movement,
        Kind::Axis,
        Output::Input,
        false,
        &[
            Binding::scaled(Input::KeyD, 1.0),
            Binding::scaled(Input::KeyA, -1.0),
            Binding::scaled(Input::PadLeftStickX, 1.0),
        ],
    ),
    action(
        "run",
        "Run",
        Group::Movement,
        Kind::Button,
        Output::Input,
        false,
        &[
            Binding::press(Input::ShiftLeft),
            Binding::press(Input::ShiftRight),
            Binding::press(Input::PadLeftThumb),
        ],
    ),
    action(
        "jump",
        "Jump",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[
            Binding::press(Input::Space),
            Binding::press(Input::PadSouth),
        ],
    ),
    action(
        "vault",
        "Vault over or climb onto the obstacle ahead",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::KeyV)],
    ),
    action(
        "crouch",
        "Crouch",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "prone",
        "Go prone",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "stance_cycle",
        "Cycle stance by tap or hold",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "stance_up",
        "Raise the stance one step",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "stance_down",
        "Lower the stance one step",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "stance_adjust",
        "Adjust the stance by a step (-1 down, 1 up)",
        Group::Movement,
        Kind::Relative,
        Output::Input,
        false,
        &[],
    ),
    action(
        "pace_adjust",
        "Adjust the walking pace by a step (-1 slower, 1 faster)",
        Group::Movement,
        Kind::Relative,
        Output::Input,
        false,
        &[
            Binding::scaled(Input::WheelUp, 1.0),
            Binding::scaled(Input::WheelDown, -1.0),
        ],
    ),
    action(
        "lean_left",
        "Lean left",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "lean_right",
        "Lean right",
        Group::Movement,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "lean_adjust",
        "Lean (-1 left, 1 right)",
        Group::Movement,
        Kind::Axis,
        Output::Input,
        false,
        &[],
    ),
    action(
        "fire",
        "Fire",
        Group::Combat,
        Kind::Button,
        Output::Input,
        false,
        &[
            Binding::press(Input::MouseLeft),
            Binding::press(Input::PadRightTrigger2),
        ],
    ),
    // The aim button is one input with two actions (`docs/design/controls.md`, *A click and
    // a hold on one button*): a click of the right mouse button toggles the aim (on its
    // release), holding it focuses; the pad's left trigger aims while it is held, as ever.
    action(
        "aim",
        "Aim down the sights",
        Group::Combat,
        Kind::Button,
        Output::Input,
        false,
        &[
            Binding::trigger(Input::MouseRight, Trigger::Click),
            Binding::press(Input::PadLeftTrigger2),
        ],
    ),
    action(
        "focus",
        "Focus: hold the view steady and narrow it (the aim button held)",
        Group::Combat,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::trigger(Input::MouseRight, Trigger::Hold)],
    ),
    action(
        "reload",
        "Reload",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    // The launcher's settings (`docs/design/ballistics.md`, *Fire modes and zeroes*): each
    // is a press the simulation turns into state. Nothing is bound by default: a pack or a
    // player binds them where their weapon wants them.
    action(
        "fire_mode",
        "Next fire mode of the weapon (safe, semi, burst, auto, as it declares them)",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "zero_up",
        "Zero the sights one setting further",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "zero_down",
        "Zero the sights one setting nearer",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "hold_breath",
        "Hold the breath (held): the aim steadies for a while, then sways until it recovers",
        Group::Combat,
        Kind::Button,
        Output::Input,
        false,
        &[],
    ),
    // The light a character or an item carries (`docs/design/controls.md`, *The flashlight*):
    // a press switches it.
    action(
        "flashlight",
        "Switch the light carried on or off",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::KeyL)],
    ),
    // The weapons a character carries (`docs/design/controls.md`, *Carried weapons*): each is
    // one `weapon` ask of `sim.input`, a press the simulation spends on its tick. `KeyQ` draws
    // the next weapon and the number keys the slots, by default; nothing the previous one.
    action(
        "weapon_switch",
        "Draw the next weapon carried",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::KeyQ)],
    ),
    action(
        "weapon_previous",
        "Draw the weapon carried before this one",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "weapon_slot_1",
        "Draw the weapon in slot 1",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit1)],
    ),
    action(
        "weapon_slot_2",
        "Draw the weapon in slot 2",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit2)],
    ),
    action(
        "weapon_slot_3",
        "Draw the weapon in slot 3",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit3)],
    ),
    action(
        "weapon_slot_4",
        "Draw the weapon in slot 4",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit4)],
    ),
    action(
        "weapon_slot_5",
        "Draw the weapon in slot 5",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit5)],
    ),
    action(
        "weapon_slot_6",
        "Draw the weapon in slot 6",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit6)],
    ),
    action(
        "weapon_slot_7",
        "Draw the weapon in slot 7",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit7)],
    ),
    action(
        "weapon_slot_8",
        "Draw the weapon in slot 8",
        Group::Combat,
        Kind::Button,
        Output::Input,
        true,
        &[Binding::press(Input::Digit8)],
    ),
    action(
        "raise_held",
        "Raise the held item's view (binoculars, a compass)",
        Group::Combat,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::KeyB), Binding::press(Input::PadNorth)],
    ),
    action(
        "look_x",
        "Look left and right",
        Group::View,
        Kind::Relative,
        Output::Input,
        false,
        &[
            Binding::scaled(Input::MouseX, 1.0),
            Binding::scaled(Input::PadRightStickX, 1.0),
        ],
    ),
    action(
        "look_y",
        "Look up and down",
        Group::View,
        Kind::Relative,
        Output::Input,
        false,
        &[
            Binding::scaled(Input::MouseY, 1.0),
            Binding::scaled(Input::PadRightStickY, 1.0),
        ],
    ),
    action(
        "free_look",
        "Free look: the mouse turns the head, not the body",
        Group::View,
        Kind::Button,
        Output::Input,
        false,
        &[
            Binding::trigger(Input::AltLeft, Trigger::Hold),
            Binding::trigger(Input::AltLeft, Trigger::DoubleTap),
            Binding::trigger(Input::AltRight, Trigger::Hold),
            Binding::trigger(Input::AltRight, Trigger::DoubleTap),
        ],
    ),
    action(
        "toggle_view",
        "First or third person",
        Group::View,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::F1), Binding::press(Input::PadSelect)],
    ),
    // Taking hold of a body that is down and dragging it (`docs/design/physics.md`,
    // *Dragging a body*): a press takes hold of the nearest such body in reach and in front
    // of the character, or lets go of the one it drags. A press of its own, not `interact`:
    // beside a body that is down `interact` already searches a lootable body and enters a
    // vehicle beside it. O is bound to nothing else in the engine, the game master's mode
    // and the examples; the pad's d-pad up to nothing.
    action(
        "grab",
        "Take hold of a body that is down, or let go of it",
        Group::Interface,
        Kind::Button,
        Output::Input,
        true,
        &[
            Binding::press(Input::KeyO),
            Binding::press(Input::PadDpadUp),
        ],
    ),
    // `interact` is also the way into a vehicle and out of it (`docs/design/controls.md`,
    // *Driving*): beside a vehicle with seats it takes the nearest free seat with a door,
    // and seated it leaves the seat. F is bound beside E for that, in every mode.
    action(
        "interact",
        "Interact: work a door or an interactable in reach; get into the nearest vehicle; get out of the seat",
        Group::Interface,
        Kind::Button,
        Output::Input,
        true,
        &[
            Binding::press(Input::KeyE),
            Binding::press(Input::KeyF),
            Binding::press(Input::PadWest),
        ],
    ),
    action(
        "pause",
        "Pause or resume",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::KeyP), Binding::press(Input::PadStart)],
    ),
    // Driving (`docs/design/controls.md`, *Driving*): what a character seated in a driver's
    // seat asks of its vehicle, the shares of `sim.input`. Bound by the driving mode's layer
    // alone ([`driving_layer`]), which the window installs while its character sits there, so
    // on foot the walking keys stay the walk's.
    action(
        "throttle",
        "Drive: the engine, -1 (reverse) to 1 (full force)",
        Group::Vehicles,
        Kind::Axis,
        Output::Input,
        false,
        &[],
    ),
    action(
        "steer",
        "Drive: the steering wheels, -1 (right) to 1 (left)",
        Group::Vehicles,
        Kind::Axis,
        Output::Input,
        false,
        &[],
    ),
    action(
        "brake",
        "Drive: the brakes, 0 (off) to 1 (full force)",
        Group::Vehicles,
        Kind::Axis,
        Output::Input,
        false,
        &[],
    ),
    // The rest of what a driver may ask of a car with a drivetrain (design/vehicle-dynamics.md,
    // *Step 3*): the handbrake and the clutch pedal as axes, the gearbox's and the
    // differentials' buttons, each of which acts once a press. Unbound by default, bound by
    // the driving layer as the three are; the simulation refuses them, by name, for a
    // vehicle without what they need.
    action(
        "handbrake",
        "Drive: the handbrake, 0 (off) to 1",
        Group::Vehicles,
        Kind::Axis,
        Output::Input,
        false,
        &[],
    ),
    action(
        "clutch",
        "Drive: the clutch pedal, 0 (engaged) to 1 (open)",
        Group::Vehicles,
        Kind::Axis,
        Output::Input,
        false,
        &[],
    ),
    action(
        "gear_up",
        "Drive: gear up, once a press (a manual gearbox)",
        Group::Vehicles,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "gear_down",
        "Drive: gear down, to neutral and to reverse, once a press (a manual gearbox)",
        Group::Vehicles,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "diff_lock",
        "Drive: lock or unlock the differentials marked lockable, once a press",
        Group::Vehicles,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    // Changing seats inside a vehicle, on the press (`docs/design/physics.md`, *Seats*): the
    // next seat with a place free, round the list, and the one before. They go with a record
    // while the character sits in any seat, a driver's or not.
    action(
        "seat_next",
        "Drive: the next free seat of the vehicle, once a press",
        Group::Vehicles,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    action(
        "seat_previous",
        "Drive: the free seat before this one, once a press",
        Group::Vehicles,
        Kind::Button,
        Output::Input,
        true,
        &[],
    ),
    // The HUD (`docs/design/hud.md`): feeling the weight of the magazine shows the ammunition
    // for a few seconds (`weapon.checking`, `hud.check`), and the inventory action opens and
    // closes the inventory screen (`ui.open`, `ui.close`).
    action(
        "check_magazine",
        "Check the magazine (feel its weight: the HUD shows the ammunition for a few seconds; bound by a pack or the player)",
        Group::Combat,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "inventory",
        "Open or close the inventory screen (the own container tree beside the ground within \
         reach; bound by a pack or the player)",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    // The keys of the open inventory screen (`docs/design/ui.md`): over an item of the
    // other pane, take it; take everything of the other pane; over an own item, drop it.
    action(
        "inventory_take",
        "On the inventory screen: take the item under the pointer into the own pane",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "inventory_take_all",
        "On the inventory screen: take everything of the other pane",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "inventory_drop",
        "On the inventory screen: drop the item under the pointer onto the ground",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    // A container shown inside a container starts folded on the screen, one row with a count
    // of what it holds; this key, over its row, unfolds it and folds it again (the window's
    // right button does the same; `ui.act fold`).
    action(
        "inventory_fold",
        "On the inventory screen: unfold the container under the pointer, or fold it again",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    // A stack under the pointer splits (2026-12-08): the key opens the screen's count entry
    // (half the stack), and with the entry open makes the split with its count; the window's
    // left button with Shift held opens the entry too (`ui.act split`).
    action(
        "inventory_split",
        "On the inventory screen: split the stack under the pointer, half of it by default",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    // The tabs of an open menu (`docs/design/ui.md`, *Tabs*; 2026-12-23): the tab before and
    // the next, by a key each way and by the pad's shoulders. They act on an open menu alone,
    // which takes its keys from the game, so they share a key with what the game does with it
    // and are in no conflict ([`is_menu_action`]).
    action(
        "menu_tab_prev",
        "In a menu with tabs: the tab before",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[
            Binding::press(Input::KeyQ),
            Binding::press(Input::PageUp),
            Binding::press(Input::PadLeftTrigger),
        ],
    ),
    action(
        "menu_tab_next",
        "In a menu with tabs: the next tab",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[
            Binding::press(Input::KeyE),
            Binding::press(Input::PageDown),
            Binding::press(Input::PadRightTrigger),
        ],
    ),
    // The map screen (`docs/design/map.md`): the key opens and closes it, the tool key
    // cycles the tool in the player's hand, the erase key undoes the last line or marker.
    action(
        "map",
        "Open or close the map screen (the pack's paper map)",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::KeyM), Binding::press(Input::PadEast)],
    ),
    action(
        "map_tool",
        "The map's next tool: none, the ruler, the protractor, the pencil, the marker",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[
            Binding::press(Input::Tab),
            Binding::press(Input::PadDpadRight),
        ],
    ),
    action(
        "map_erase",
        "Erase the last line drawn or marker put on the map",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[
            Binding::press(Input::Delete),
            Binding::press(Input::PadDpadLeft),
        ],
    ),
    action(
        "mute",
        "Mute or unmute the sound",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        // Ctrl+M: the plain M is the map's (`map`), and a binding with its modifier wins.
        &[Binding::with(Input::KeyM, Modifiers::only(Modifier::Ctrl))],
    ),
    action(
        "restart",
        "Restart the simulation",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::F6)],
    ),
    action(
        "quick_save",
        "Save the running game",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::F5)],
    ),
    action(
        "quick_load",
        "Load the quick save for this world",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::F9)],
    ),
    action(
        "release",
        "Release the pointer",
        Group::Interface,
        Kind::Button,
        Output::Window,
        false,
        &[Binding::press(Input::Escape)],
    ),
    // The game master's mode of the window (`gamecraft-gm`, an extension a game turns on with
    // `view.game_master`). The actions are the engine's, so a pack's `controls.json` and
    // `input.bind` can name them; their bindings come from the mode's own layer, which the
    // window installs only while the world turns the mode on, so a world without it binds
    // nothing of theirs. The camera's flight reuses `move_forward`, `move_right` and `run`.
    action(
        "game_master",
        "Game master: play or direct",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_up",
        "Game master: rise",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_down",
        "Game master: descend",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_hold",
        "Game master: hold where they stand",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_patrol",
        "Game master: patrol route (click the points, Enter ends)",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_formation",
        "Game master: next formation (none, line, wedge, column)",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_take_over",
        "Game master: play the selected character, or give it back",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_delete",
        "Game master: remove the selection",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_place",
        "Game master: the list of prefabs to place",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_rotate",
        "Game master: turn the prefab to place",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_confirm",
        "Game master: confirm (the highlighted prefab, the patrol's points)",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_list_up",
        "Game master: the line above in the list",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_list_down",
        "Game master: the line below in the list",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_duplicate",
        "Game master: place the selection again beside itself",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_undo",
        "Game master: take the last edit back",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_redo",
        "Game master: do again what was taken back",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_erase",
        "Game master: erase the last character of the search",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_panel",
        "Game master: next panel (inspector, world, none)",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_less",
        "Game master: less of the panel's chosen row",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_more",
        "Game master: more of the panel's chosen row",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_group",
        "Game master: group the selected characters, or ungroup them",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_help",
        "Game master: the keys panel, every action of the mode and its key",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_badges",
        "Game master: show or hide the badges over the characters",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_panel_inspector",
        "Game master: the inspector panel, open or closed",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_panel_world",
        "Game master: the world panel, open or closed",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
    action(
        "gm_panel_sides",
        "Game master: the sides panel, open or closed",
        Group::GameMaster,
        Kind::Button,
        Output::Window,
        false,
        &[],
    ),
];

/// The action of an id.
pub fn action_of(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// The error of an unknown action id, with the nearest one.
pub fn unknown_action(id: &str) -> String {
    match nearest(id, ACTIONS.iter().map(|a| a.id.as_ref())) {
        Some(near) => format!("unknown action `{id}`; did you mean `{near}`?"),
        None => format!(
            "unknown action `{id}`; input.actions lists them: {}",
            ACTIONS
                .iter()
                .map(|a| a.id.as_ref())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Where an action's bindings come from: the top layer that has the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The engine's built-in bindings.
    Default,
    /// A pack's `controls.json`.
    Pack,
    /// The user's own overrides.
    User,
    /// A mode's own layer, installed while the world turns that mode on.
    Mode,
}

impl Source {
    /// Its name, as the listing gives it.
    pub const fn name(self) -> &'static str {
        match self {
            Source::Default => "default",
            Source::Pack => "pack",
            Source::User => "user",
            Source::Mode => "mode",
        }
    }
}

/// One layer of the map: the actions it binds, each with its whole list of bindings (an
/// empty list unbinds the action), the time a button must be held to be a `hold`
/// (`hold_ms`, when the file gives it), and the actions its file declares ([`Decl`]), whose
/// bindings are its own. A pack's or a user's `controls.json` is one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    /// The bindings by action id.
    bindings: BTreeMap<String, Vec<Binding>>,
    /// How long a press must last to be a `hold` (and past which it is no `click`),
    /// milliseconds; `None` leaves it to the layer below.
    hold_ms: Option<f64>,
    /// The actions the layer's file declares, in the file's order.
    declared: Vec<Decl>,
    /// The rules the layer's file declares, in the file's order ([`Rule`]).
    rules: Vec<Rule>,
}

impl Layer {
    /// No bindings: the layer leaves every action to the one below.
    pub fn new() -> Layer {
        Layer::default()
    }

    /// The bindings the layer gives `action`, `None` when it does not have the action.
    pub fn get(&self, action: &str) -> Option<&[Binding]> {
        self.bindings.get(action).map(Vec::as_slice)
    }

    /// Whether the layer says nothing: no binding, no hold's time, no declared action and
    /// no rule.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
            && self.hold_ms.is_none()
            && self.declared.is_empty()
            && self.rules.is_empty()
    }

    /// How many bindings the layer holds.
    pub fn len(&self) -> usize {
        self.bindings.values().map(Vec::len).sum()
    }

    /// Gives `action` exactly these bindings: an empty list binds it to nothing (the layer
    /// has the action), which is not the same as forgetting it.
    pub fn set(&mut self, action: &str, bindings: Vec<Binding>) {
        self.bindings.insert(action.to_string(), bindings);
    }

    /// Forgets `action`: the layer below gives its bindings again.
    pub fn remove(&mut self, action: &str) -> Option<Vec<Binding>> {
        self.bindings.remove(action)
    }

    /// The actions the layer binds, each with its bindings, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[Binding])> {
        self.bindings
            .iter()
            .map(|(id, list)| (id.as_str(), list.as_slice()))
    }

    /// The hold's time the layer gives, milliseconds; `None` when it leaves it to the layer
    /// below.
    pub fn hold_ms(&self) -> Option<f64> {
        self.hold_ms
    }

    /// Gives the hold's time (`None` forgets it).
    pub fn set_hold_ms(&mut self, hold_ms: Option<f64>) {
        self.hold_ms = hold_ms;
    }

    /// The actions the layer's file declares, in the file's order.
    pub fn declares(&self) -> &[Decl] {
        &self.declared
    }

    /// The declaration of the action `name`, `None` when this layer's file does not declare it.
    pub fn declared(&self, name: &str) -> Option<&Decl> {
        self.declared.iter().find(|d| d.name == name)
    }

    /// Declares `decl` with `bindings` in this layer, in place of an earlier declaration of
    /// the same name (a later pack's declaration starts the action over).
    pub fn declare(&mut self, decl: Decl, bindings: Vec<Binding>) {
        self.declared.retain(|d| d.name != decl.name);
        self.bindings.insert(decl.name.clone(), bindings);
        self.declared.push(decl);
    }

    /// The rules the layer's file declares, in the file's order.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Gives the layer exactly these rules.
    pub fn set_rules(&mut self, rules: Vec<Rule>) {
        self.rules = rules;
    }

    /// The layer of a controls file's text (`docs/design/controls.md`). A bad entry is an
    /// error that names it: `bindings.jump[1]: unknown input ...`. Nothing is taken from a
    /// file that has an error. The file may bind the engine's actions and the ones it declares
    /// itself; for one a lower layer declares, see [`Layer::parse_knowing`].
    pub fn parse(text: &str) -> Result<Layer, String> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| format!("the controls file is not valid JSON: {e}"))?;
        Layer::from_json(&value)
    }

    /// As [`Layer::parse`], where `declared` says of a name that a layer below declares
    /// whether it is a button, a held axis or a relative axis: the file may bind those too
    /// (a user's file rebinds a pack's action).
    pub fn parse_knowing(
        text: &str,
        declared: &dyn Fn(&str) -> Option<Kind>,
    ) -> Result<Layer, String> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| format!("the controls file is not valid JSON: {e}"))?;
        Layer::from_json_knowing(&value, declared)
    }

    /// The layer of a controls file read as JSON; as [`Layer::parse`].
    pub fn from_json(value: &Value) -> Result<Layer, String> {
        Layer::from_json_knowing(value, &|_| None)
    }

    /// The layer of a controls file read as JSON, as [`Layer::parse_knowing`] reads text.
    pub fn from_json_knowing(
        value: &Value,
        declared: &dyn Fn(&str) -> Option<Kind>,
    ) -> Result<Layer, String> {
        let Value::Object(object) = value else {
            return Err(format!(
                "a controls file is an object ({{\"{FILE_KEY}\": 1, \"bindings\": {{...}}}}), \
                 got {}",
                value_kind(value)
            ));
        };
        // The format version comes first ([`FILE_FORMAT`]), so a file of another version is
        // refused as such, whatever keys it has, never as an unknown key; a file without the
        // key is version 1.
        let mut object = object.clone();
        FILE_FORMAT.read(&mut object).map_err(|e| e.to_string())?;
        for key in object.keys() {
            if !matches!(
                key.as_str(),
                FILE_KEY | BINDINGS_KEY | HOLD_MS_KEY | ACTIONS_KEY | RULES_KEY
            ) {
                return Err(
                    match nearest(
                        key,
                        [FILE_KEY, BINDINGS_KEY, ACTIONS_KEY, RULES_KEY].into_iter(),
                    ) {
                        Some(near) => format!("unknown key `{key}`; did you mean `{near}`?"),
                        None => format!(
                            "unknown key `{key}`; a controls file has {FILE_KEY}, `{HOLD_MS_KEY}`, \
                         `{ACTIONS_KEY}`, `{RULES_KEY}` and {BINDINGS_KEY}"
                        ),
                    },
                );
            }
        }
        let mut layer = Layer::new();
        // How long a press must be held to be a hold, and past which it is no click.
        if let Some(value) = object.get(HOLD_MS_KEY).filter(|v| !v.is_null()) {
            let hold_ms = value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                format!(
                    "`{HOLD_MS_KEY}` is a number of milliseconds above 0 and at most \
                     {HOLD_MS_MAX}, which has {}",
                    value_kind(value)
                )
            })?;
            if hold_ms <= 0.0 || hold_ms > HOLD_MS_MAX {
                return Err(format!(
                    "`{HOLD_MS_KEY}` is {hold_ms}, not a number of milliseconds above 0 and at \
                     most {HOLD_MS_MAX}"
                ));
            }
            layer.hold_ms = Some(hold_ms);
        }
        // The actions the file declares, each with its bindings.
        if let Some(value) = object.get(ACTIONS_KEY).filter(|v| !v.is_null()) {
            let Value::Array(list) = value else {
                return Err(format!(
                    "`{ACTIONS_KEY}` must be a list of declared actions, got {}",
                    value_kind(value)
                ));
            };
            if list.len() > MAX_DECLARED {
                return Err(format!(
                    "`{ACTIONS_KEY}` declares {} actions; at most {MAX_DECLARED}",
                    list.len()
                ));
            }
            for (index, value) in list.iter().enumerate() {
                let (decl, bindings) = decl_from_json(index, value)?;
                if layer.declared.iter().any(|d| d.name == decl.name) {
                    return Err(format!(
                        "`actions[{index}].name` is `{}`, declared twice in this file",
                        decl.name
                    ));
                }
                layer.declare(decl, bindings);
            }
        }
        // The rules: an action that means another in a named state.
        if let Some(value) = object.get(RULES_KEY).filter(|v| !v.is_null()) {
            let Value::Array(list) = value else {
                return Err(format!(
                    "`{RULES_KEY}` must be a list of rules, got {}",
                    value_kind(value)
                ));
            };
            if list.len() > MAX_RULES {
                return Err(format!(
                    "`{RULES_KEY}` declares {} rules; at most {MAX_RULES}",
                    list.len()
                ));
            }
            for (index, value) in list.iter().enumerate() {
                layer
                    .rules
                    .push(rule_from_json(index, value, &layer, declared)?);
            }
        }
        let empty = Map::new();
        let no_bindings = Vec::new();
        let bindings = match object.get(BINDINGS_KEY) {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(map)) => map,
            Some(other) => {
                return Err(format!(
                    "`{BINDINGS_KEY}` must be an object by action, got {}",
                    value_kind(other)
                ));
            }
        };
        for (id, list) in bindings {
            if layer.declared(id).is_some() {
                return Err(format!(
                    "`bindings.{id}`: `{id}` is declared in `actions` and bound there; give \
                     its bindings in one place"
                ));
            }
            let list = match list {
                Value::Array(list) => list,
                Value::Null => &no_bindings,
                other => {
                    return Err(format!(
                        "`bindings.{id}` must be a list of bindings, got {}",
                        value_kind(other)
                    ));
                }
            };
            let action = known_action(id, &layer, declared).ok_or_else(|| unknown_action(id))?;
            let path = format!("bindings.{id}");
            let parsed = parse_bindings(&path, &action, list)?;
            layer.set(id, parsed);
        }
        Ok(layer)
    }

    /// The layer as a controls file: the same JSON as [`Layer::parse`] reads, in a stable
    /// order, so two files of one layer diff clean.
    pub fn to_json(&self) -> Value {
        let mut bindings = Map::new();
        for (id, list) in &self.bindings {
            if self.declared(id).is_some() {
                continue;
            }
            let list: Vec<Value> = list.iter().map(Binding::to_json).collect();
            bindings.insert(id.clone(), Value::Array(list));
        }
        let mut file = Map::new();
        file.insert(FILE_KEY.into(), Value::from(FILE_VERSION));
        if let Some(hold_ms) = self.hold_ms {
            file.insert(HOLD_MS_KEY.into(), Value::from(hold_ms));
        }
        if !self.declared.is_empty() {
            let empty = Vec::new();
            let actions: Vec<Value> = self
                .declared
                .iter()
                .map(|d| {
                    let list: Vec<Value> = self
                        .bindings
                        .get(&d.name)
                        .unwrap_or(&empty)
                        .iter()
                        .map(Binding::to_json)
                        .collect();
                    serde_json::json!({
                        "name": d.name,
                        "kind": d.kind.name(),
                        "label": d.label,
                        "group": d.group,
                        "bindings": list,
                    })
                })
                .collect();
            file.insert(ACTIONS_KEY.into(), Value::Array(actions));
        }
        if !self.rules.is_empty() {
            file.insert(
                RULES_KEY.into(),
                Value::Array(self.rules.iter().map(Rule::to_json).collect()),
            );
        }
        file.insert(BINDINGS_KEY.into(), Value::Object(bindings));
        Value::Object(file)
    }

    /// The layer as the text of a controls file.
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(&self.to_json()).unwrap_or_default()
    }
}

/// One rule of a controls file (`rules[i]`): `{while, action, means}`, where `while` is a
/// state the engine knows, and `action` and `means` name buttons the simulation acts on.
fn rule_from_json(
    index: usize,
    value: &Value,
    layer: &Layer,
    declared: &dyn Fn(&str) -> Option<Kind>,
) -> Result<Rule, String> {
    let path = format!("{RULES_KEY}[{index}]");
    let Value::Object(object) = value else {
        return Err(format!(
            "`{path}` must be an object {{while, action, means}}, got {}",
            value_kind(value)
        ));
    };
    for key in object.keys() {
        if !matches!(key.as_str(), "while" | "action" | "means") {
            return Err(format!(
                "`{path}` has no `{key}`; a rule is {{while, action, means}}"
            ));
        }
    }
    let name_of = |key: &str| -> Result<String, String> {
        let Some(value) = object.get(key) else {
            return Err(format!("`{path}` has no `{key}`"));
        };
        let Some(name) = value.as_str() else {
            return Err(format!(
                "`{path}.{key}` must be an action's name, got {}",
                value_kind(value)
            ));
        };
        Ok(name.to_owned())
    };
    let while_ = name_of("while")?;
    let state = RuleState::parse(&while_).ok_or_else(|| {
        match nearest(&while_, RuleState::NAMES.iter().copied()) {
            Some(near) => format!("`{path}.while` `{while_}` is not known; did you mean `{near}`?"),
            None => format!(
                "`{path}.while` `{while_}` is not a state a rule knows; the states are {}",
                RuleState::NAMES.join(", ")
            ),
        }
    })?;
    let button = |key: &str, name: String| -> Result<Action, String> {
        let action = known_action(&name, layer, declared).ok_or_else(|| unknown_action(&name))?;
        if action.kind != Kind::Button {
            return Err(format!(
                "`{path}.{key}` `{name}` is a {} and not a button; a rule names buttons the \
                 simulation acts on",
                action.kind.name()
            ));
        }
        if action.output != Output::Input {
            return Err(format!(
                "`{path}.{key}` `{name}` is a button the window acts on; a rule names buttons \
                 the simulation acts on (`sim.input`)"
            ));
        }
        Ok(action)
    };
    let action = name_of("action")?;
    button("action", action.clone())?;
    let means = match object.get("means") {
        None | Some(Value::Null) => None,
        Some(_) => {
            let means = name_of("means")?;
            button("means", means.clone())?;
            Some(means)
        }
    };
    Ok(Rule {
        while_: state,
        action,
        means,
    })
}

/// The action `id` names for a file that declares the actions of `layer`, above layers whose
/// declared actions `declared` knows by kind: the engine's, the file's own, or one of those
/// as a bare id and kind (enough to check a binding against it). `None` for no known action.
fn known_action(
    id: &str,
    layer: &Layer,
    declared: &dyn Fn(&str) -> Option<Kind>,
) -> Option<Action> {
    if let Some(a) = action_of(id) {
        return Some(a.clone());
    }
    if let Some(d) = layer.declared(id) {
        return Some(d.action());
    }
    declared(id).map(|kind| Action {
        id: Cow::Owned(id.to_string()),
        label: Cow::Borrowed(""),
        group: Group::Other,
        group_name: Cow::Borrowed(""),
        kind,
        output: Output::Input,
        tap: true,
        owner: Owner::Pack,
        defaults: &[],
    })
}

/// The declared action `actions[index]` of a controls file, with its bindings. The error
/// names the field.
fn decl_from_json(index: usize, value: &Value) -> Result<(Decl, Vec<Binding>), String> {
    let path = format!("actions[{index}]");
    let Value::Object(object) = value else {
        return Err(format!(
            "`{path}` must be an object ({{name, kind, label, group, bindings}}), got {}",
            value_kind(value)
        ));
    };
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "name" | "kind" | "label" | "group" | "bindings"
        ) {
            return Err(
                match nearest(
                    key,
                    ["name", "kind", "label", "group", "bindings"].into_iter(),
                ) {
                    Some(near) => format!(
                        "`{path}`: unknown key `{key}`; did you mean `{near}`? A declared action \
                     has name, kind, label, group and bindings"
                    ),
                    None => format!(
                        "`{path}`: unknown key `{key}`; a declared action has name, kind, label, \
                     group and bindings"
                    ),
                },
            );
        }
    }
    let name = object.get("name").and_then(Value::as_str).ok_or_else(|| {
        format!(
            "`{path}.name` is missing: a declared action is named (1 to {} characters: a \
             lowercase letter, then lowercase letters, digits and `_`)",
            gamecraft_sim::actions::MAX_NAME_CHARS
        )
    })?;
    if !is_action_name(name) {
        return Err(format!(
            "`{path}.name` is `{name}`; a name is 1 to {} characters: a lowercase letter, \
             then lowercase letters, digits and `_`",
            gamecraft_sim::actions::MAX_NAME_CHARS
        ));
    }
    if action_of(name).is_some() {
        return Err(format!(
            "`{path}.name` is `{name}`: an engine action, which a file cannot declare again \
             (a pack binds the engine's actions and declares its own)"
        ));
    }
    let kind_name = object
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{path}.kind` is missing: button, axis or relative"))?;
    let kind = Kind::parse(kind_name).map_err(|near| match near {
        Some(near) => format!(
            "`{path}.kind` `{kind_name}` is not a kind; did you mean `{near}`? The kinds are: \
             button, axis, relative"
        ),
        None => format!(
            "`{path}.kind` `{kind_name}` is not a kind; the kinds are: button, axis, relative"
        ),
    })?;
    let label = object
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|l| !l.is_empty() && l.chars().count() <= MAX_LABEL_CHARS)
        .ok_or_else(|| {
            format!(
                "`{path}.label` must be a text of 1 to {MAX_LABEL_CHARS} characters, which has {}",
                object.get("label").map_or("nothing", value_kind)
            )
        })?;
    let group = match object.get("group").filter(|g| !g.is_null()) {
        None => DEFAULT_GROUP.to_string(),
        Some(Value::String(group)) => {
            if !is_group_name(group) {
                return Err(format!(
                    "`{path}.group` is `{group}`; a group is 1 to {} characters: a lowercase \
                     letter, then lowercase letters, digits and `_` (movement, combat, view, \
                     interface, game_master, or the pack's own)",
                    gamecraft_sim::actions::MAX_GROUP_CHARS
                ));
            }
            group.clone()
        }
        Some(other) => {
            return Err(format!(
                "`{path}.group` is a name (`combat`, `equipment`), which has {}",
                value_kind(other)
            ));
        }
    };
    let decl = Decl {
        name: name.to_string(),
        label: label.to_string(),
        group,
        kind,
    };
    let bindings = match object.get("bindings").filter(|b| !b.is_null()) {
        None => Vec::new(),
        Some(Value::Array(list)) => {
            parse_bindings(&format!("{path}.bindings"), &decl.action(), list)?
        }
        Some(other) => {
            return Err(format!(
                "`{path}.bindings` must be a list of bindings, got {}",
                value_kind(other)
            ));
        }
    };
    Ok((decl, bindings))
}

/// The bindings of a list for the action (checked against its kind): the short form or the
/// object, at most [`MAX_BINDINGS`], none twice. `path` names the list (`bindings.jump`,
/// `actions[0]`).
fn parse_bindings(path: &str, action: &Action, list: &[Value]) -> Result<Vec<Binding>, String> {
    if list.len() > MAX_BINDINGS {
        return Err(format!(
            "`{path}` has {} bindings; at most {MAX_BINDINGS}",
            list.len()
        ));
    }
    let mut parsed = Vec::with_capacity(list.len());
    for (index, value) in list.iter().enumerate() {
        let at = format!("{path}[{index}]");
        let binding = Binding::parse(&action.id, action.kind, value)
            .map_err(|why| format!("`{at}`: {why}"))?;
        if parsed.contains(&binding) {
            return Err(format!(
                "`{at}`: `{}` binds `{}` twice",
                action.id,
                binding.input.name()
            ));
        }
        parsed.push(binding);
    }
    Ok(parsed)
}
/// An action as `input.actions` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The action: the engine's or one a controls file declares.
    pub action: Action,
    /// Where its bindings come from.
    pub source: Source,
    /// Its bindings, each with its source (the same as the list's), without those that gave
    /// way.
    pub bindings: Vec<(Binding, Source)>,
    /// The bindings of a pack, a mode or the engine that do nothing now, because the player
    /// chose their key for another action.
    pub gave_way: Vec<GaveWay>,
}

/// A binding that gave way to the player's own choice of its key.
#[derive(Clone, Debug, PartialEq)]
pub struct GaveWay {
    /// The binding.
    pub binding: Binding,
    /// The actions the player chose the key for, by id.
    pub to: Vec<String>,
}

impl GaveWay {
    /// As `input.actions` and `input.bind` give it.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "input": self.binding.input.written(self.binding.modifiers),
            "to": self.to,
        })
    }
}

impl Listed {
    /// The listing as JSON: `{id, label, group, kind, output, owner, source, bindings: [...],
    /// gave_way: [...]}`. `owner` is `engine` or `pack`: who declares the action.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "id": self.action.id,
            "label": self.action.label,
            "group": self.action.group_name,
            "kind": self.action.kind.name(),
            "output": self.action.output.name(),
            "owner": self.action.owner.name(),
            "source": self.source.name(),
            "bindings": self.bindings.iter().map(|(b, s)| b.describe(*s, true)).collect::<Vec<_>>(),
            "gave_way": self.gave_way.iter().map(GaveWay::to_json).collect::<Vec<_>>(),
        })
    }
}

/// What one input with its modifiers is bound to, while the conflicts are found: the action,
/// where the binding comes from, and its trigger.
type Bound = Vec<(String, Source, Trigger)>;

/// Two actions bound to the same input with the same modifiers: both act when it is pressed.
/// Reported ([`ActionMap::conflicts`]): what is left once a key does what the player chose
/// ([`ActionMap::listed`]), nothing of it is resolved by picking one.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    /// The input.
    pub input: Input,
    /// The modifiers both want.
    pub modifiers: Modifiers,
    /// The actions bound to it, each with its source, in the listing's order.
    pub actions: Vec<(String, Source)>,
}

impl Conflict {
    /// As `input.conflicts` gives it.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "input": self.input.written(self.modifiers),
            "modifiers": self.modifiers.names(),
            "actions": self.actions.iter().map(|(id, source)| serde_json::json!({
                "action": id,
                "source": source.name(),
            })).collect::<Vec<_>>(),
        })
    }
}

/// What changing the map answered: the action as it is bound now, and what it conflicts with.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The action that was changed.
    pub action: Action,
    /// Where its bindings come from now.
    pub source: Source,
    /// Whether anything changed.
    pub changed: bool,
    /// Its bindings now, each with its source, without those that gave way.
    pub bindings: Vec<(Binding, Source)>,
    /// Its bindings that give way to the player's choice of their key for another action.
    pub gave_way: Vec<GaveWay>,
    /// The other actions that lose a key to one of this action's own.
    pub took_from: Vec<String>,
    /// The conflicts of its bindings now.
    pub conflicts: Vec<Conflict>,
}

impl Change {
    /// As `input.bind`, `input.unbind` and `input.reset` give it.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "action": self.action.id,
            "changed": self.changed,
            "source": self.source.name(),
            "bindings": self.bindings.iter().map(|(b, s)| b.describe(*s, true)).collect::<Vec<_>>(),
            "gave_way": self.gave_way.iter().map(GaveWay::to_json).collect::<Vec<_>>(),
            "took_from": self.took_from,
            "conflicts": self.conflicts.iter().map(Conflict::to_json).collect::<Vec<_>>(),
        })
    }
}
/// The action map of a host: every action's bindings, layered. For each action the top
/// layer that has it gives its whole list: the user's overrides, else a pack's
/// `controls.json`, else a mode's own layer (while the world turns that mode on), else the
/// built-in defaults ([`ACTIONS`]). The first change to an action in the user layer starts
/// from a copy of the list below it, so binding one key moves nothing else; `input.reset`
/// gives the action back to the layers below.
///
/// A key does what the player chose for it: a binding of a pack, a mode or the engine on a key
/// the player gave to another action gives way ([`ActionMap::listed`]).
///
/// The engine's actions are always there. The ones the files declare ([`Decl`]) are known
/// while their layer is: the user's file's and the packs' ([`ActionMap::action`],
/// [`ActionMap::declared`]); a declared action's bindings are its file's, so the pack's layer
/// gives them, or the user's where the user rebinds it.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionMap {
    pack: Layer,
    /// The layers of the modes that are on, in the order they were installed (a mode
    /// installed again keeps its place): the world's rule turns a mode on and the window
    /// installs its layer ([`ActionMap::set_mode`]). Of two modes that bind the same action,
    /// the one installed later gives its list.
    modes: Vec<(String, Layer)>,
    user: Layer,
    /// Grows with every change: a window rebuilds what it holds from the map when it moves.
    revision: u64,
}

impl Default for ActionMap {
    fn default() -> ActionMap {
        ActionMap::defaults()
    }
}

/// Whether the action is one of an open menu alone (its tabs, 2026-12-23): it never acts
/// together with one of the game, whatever key they share.
pub fn is_menu_action(id: &str) -> bool {
    matches!(id, "menu_tab_prev" | "menu_tab_next")
}

/// The id of the driving mode's layer: a window installs it while the character it plays
/// sits in a driver's seat, and takes it off when it gets out (`docs/design/controls.md`,
/// *Driving*).
pub const DRIVING_MODE: &str = "driving";

/// The driving mode's layer: the walking keys drive there, as a car's pedals and its wheel
/// (`docs/design/controls.md`, *Driving*). W the engine; S the brakes and, once the vehicle
/// is all but stopped, the engine in reverse (S is bound to both pedals, and the simulation
/// keeps the brake above [`gamecraft_sim::PEDAL_STOP_MPS`] and lets the throttle have its way
/// under it); A and D the steering, left +1 as `steer` counts, turned at the vehicle's
/// steering rate; Space the handbrake. The pad's left stick is the engine (back: the brakes,
/// then reverse) and the steering, its south button the brakes and then reverse, the right
/// stick pressed the handbrake. R the next seat and T the one before. X the clutch pedal, the
/// arrow keys up and down the gears (the pad's cross up and down), G the differential lock:
/// what a car with a drivetrain makes something of (`docs/design/vehicle-dynamics.md`,
/// *Step 3*); the clutch and the lock have no pad button by default, so a pack or a player
/// binds them where its cars need them. The layer's bindings sit under a pack's and the
/// user's, so a game and a player rebind them like any other.
pub fn driving_layer() -> Layer {
    let mut layer = Layer::new();
    layer.set(
        "throttle",
        vec![
            Binding::scaled(Input::KeyW, 1.0),
            Binding::scaled(Input::KeyS, -1.0),
            Binding::scaled(Input::PadLeftStickY, 1.0),
            Binding::scaled(Input::PadSouth, -1.0),
        ],
    );
    layer.set(
        "steer",
        vec![
            Binding::scaled(Input::KeyA, 1.0),
            Binding::scaled(Input::KeyD, -1.0),
            Binding::scaled(Input::PadLeftStickX, -1.0),
        ],
    );
    layer.set(
        "brake",
        vec![
            Binding::scaled(Input::KeyS, 1.0),
            Binding::scaled(Input::PadLeftStickY, -1.0),
            Binding::scaled(Input::PadSouth, 1.0),
        ],
    );
    layer.set(
        "handbrake",
        vec![
            Binding::scaled(Input::Space, 1.0),
            Binding::scaled(Input::PadRightThumb, 1.0),
        ],
    );
    layer.set("seat_next", vec![Binding::press(Input::KeyR)]);
    layer.set("seat_previous", vec![Binding::press(Input::KeyT)]);
    layer.set("clutch", vec![Binding::scaled(Input::KeyX, 1.0)]);
    layer.set(
        "gear_up",
        vec![
            Binding::press(Input::ArrowUp),
            Binding::press(Input::PadDpadUp),
        ],
    );
    layer.set(
        "gear_down",
        vec![
            Binding::press(Input::ArrowDown),
            Binding::press(Input::PadDpadDown),
        ],
    );
    layer.set("diff_lock", vec![Binding::press(Input::KeyG)]);
    layer
}

/// Puts the driving mode's layer into `map` when the character the window plays sits in a
/// driver's seat, and takes it off when it does not ([`ActionMap::set_mode`]).
pub fn install_driving(map: &mut ActionMap, driving: bool) {
    map.set_mode(DRIVING_MODE, driving.then(driving_layer));
}

impl ActionMap {
    /// The built-in defaults, no pack, no mode and no user.
    /// The rules that hold: the pack's, each mode's on top of them and the user's on top of
    /// all, each rule for the same state and action in place of the one below, and a rule
    /// without a `means` taking it away (`docs/design/controls.md`, *A rule: an action that
    /// means another*).
    pub fn rules(&self) -> Vec<Rule> {
        let mut rules: Vec<Rule> = Vec::new();
        for layer in std::iter::once(&self.pack)
            .chain(self.modes.iter().map(|(_, layer)| layer))
            .chain(std::iter::once(&self.user))
        {
            for rule in &layer.rules {
                rules.retain(|kept| kept.while_ != rule.while_ || kept.action != rule.action);
                if rule.means.is_some() {
                    rules.push(rule.clone());
                }
            }
        }
        rules
    }

    pub fn defaults() -> ActionMap {
        ActionMap {
            pack: Layer::new(),
            modes: Vec::new(),
            user: Layer::new(),
            revision: 0,
        }
    }

    /// Grows with every change of the map.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The pack layer: what the packs' `controls.json` files say, merged.
    pub fn pack(&self) -> &Layer {
        &self.pack
    }

    /// The user layer: the user's own overrides.
    pub fn user(&self) -> &Layer {
        &self.user
    }

    /// The pack layer becomes `pack` (what the open project's packs say).
    pub fn set_pack(&mut self, pack: Layer) {
        self.pack = pack;
        self.revision = self.revision.saturating_add(1);
    }

    /// The user layer becomes `user` (the user's file, as it was read).
    pub fn set_user(&mut self, user: Layer) {
        self.user = user;
        self.revision = self.revision.saturating_add(1);
    }

    /// The layer of the mode `id` becomes `layer` (`None` takes the mode off): the bindings
    /// the mode brings while the world turns it on, under the packs' and the user's. A mode
    /// installed again keeps its place among the others.
    pub fn set_mode(&mut self, id: &str, layer: Option<Layer>) {
        let known = self.modes.iter().position(|(known, _)| known == id);
        match (known, layer) {
            (Some(at), Some(layer)) => {
                if let Some((_, old)) = self.modes.get_mut(at) {
                    *old = layer;
                }
            }
            (Some(at), None) => {
                self.modes.remove(at);
            }
            (None, Some(layer)) => self.modes.push((id.to_string(), layer)),
            (None, None) => return,
        }
        self.revision = self.revision.saturating_add(1);
    }

    /// The layer of the mode `id`, `None` when no such mode is on.
    pub fn mode(&self, id: &str) -> Option<&Layer> {
        self.modes
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, layer)| layer)
    }

    /// The modes that are on and their layers, in the order they were installed.
    pub fn modes(&self) -> impl Iterator<Item = (&str, &Layer)> {
        self.modes.iter().map(|(id, layer)| (id.as_str(), layer))
    }

    /// The action `id` names: one of the engine's, or one a controls file declares (the
    /// user's file first, else the last mode installed that declares it, else a pack's);
    /// `None` for no known action. The engine's always win: nothing can shadow them.
    pub fn action(&self, id: &str) -> Option<Action> {
        if let Some(a) = action_of(id) {
            return Some(a.clone());
        }
        let decl = self
            .user
            .declared(id)
            .or_else(|| {
                self.modes
                    .iter()
                    .rev()
                    .find_map(|(_, layer)| layer.declared(id))
            })
            .or_else(|| self.pack.declared(id));
        decl.map(Decl::action)
    }

    /// The name of the key an action is bound to, for a prompt: the first keyboard binding,
    /// else the first mouse one, else the first pad one (`KeyF` is `F`, `Digit3` is `3`,
    /// `Space` stays `Space`); `None` for an action with no binding or no such action.
    pub fn key_label(&self, action: &str) -> Option<String> {
        let bindings = self.live_bindings(action);
        [Device::Keyboard, Device::Mouse, Device::Pad]
            .iter()
            .find_map(|device| bindings.iter().find(|b| b.input.device() == *device))
            .map(|b| b.input.label())
    }

    /// The kind of the known action `id` ([`ActionMap::action`]).
    pub fn known(&self, id: &str) -> Option<Kind> {
        self.action(id).map(|a| a.kind)
    }

    /// Whether `input` is bound to any known action, in any layer and any state: for a
    /// window that keeps a key to its own use (GameCraft's F3) and stays out of the game's
    /// way where a controls file binds that key.
    pub fn binds(&self, input: Input) -> bool {
        // A key that gave way is the action's it gave way to.
        let bound = |id: &str| self.bindings_of(id).0.iter().any(|b| b.input == input);
        ACTIONS.iter().any(|a| bound(&a.id)) || self.declared().iter().any(|a| bound(&a.id))
    }

    /// Every action the layers' files declare, each once by name: the user's declaration
    /// wins over a pack's of the same name. In the order the listing shows them: by group,
    /// then by name.
    pub fn declared(&self) -> Vec<Action> {
        let mut names: BTreeSet<&str> = self
            .pack
            .declares()
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        for (_, layer) in &self.modes {
            names.extend(layer.declares().iter().map(|d| d.name.as_str()));
        }
        names.extend(self.user.declares().iter().map(|d| d.name.as_str()));
        let mut actions: Vec<Action> = names.into_iter().map_while(|n| self.action(n)).collect();
        actions.sort_by(|a, b| {
            (a.group.rank(), a.group_name.as_ref(), a.id.as_ref()).cmp(&(
                b.group.rank(),
                b.group_name.as_ref(),
                b.id.as_ref(),
            ))
        });
        actions
    }

    /// The bindings of `action` as its layer has them and where they come from; `None` for no
    /// such action. Those that gave way are among them ([`ActionMap::live_bindings`]).
    pub fn bindings(&self, action: &str) -> Option<(&[Binding], Source)> {
        self.action(action)?;
        Some(self.bindings_of(action))
    }

    /// How long a press must be held to be a `hold`, and past which it is no `click`:
    /// milliseconds, the top layer that says it (the user's, else a pack's, else the last mode
    /// installed that says it), else [`HOLD_MS`].
    pub fn hold_ms(&self) -> f64 {
        self.user
            .hold_ms()
            .or_else(|| self.pack.hold_ms())
            .or_else(|| {
                self.modes
                    .iter()
                    .rev()
                    .find_map(|(_, layer)| layer.hold_ms())
            })
            .unwrap_or(HOLD_MS)
    }

    /// The bindings of a known action: the top layer that has it gives the whole list.
    /// The user's overrides, else a pack's, else the last mode installed that has the action,
    /// else the defaults (none, for a declared action).
    fn bindings_of(&self, id: &str) -> (&[Binding], Source) {
        if let Some(list) = self.user.get(id) {
            return (list, Source::User);
        }
        if let Some(list) = self.pack.get(id) {
            return (list, Source::Pack);
        }
        if let Some(list) = self.modes.iter().rev().find_map(|(_, layer)| layer.get(id)) {
            return (list, Source::Mode);
        }
        (action_of(id).map_or(&[], |a| a.defaults), Source::Default)
    }

    /// Whether `input`, pressed with the modifiers `held`, is bound to the action: what a
    /// window asks for the actions of an open menu ([`is_menu_action`]), whose keys the game's
    /// controls never see.
    pub fn is_press_of(&self, action: &str, input: Input, held: Modifiers) -> bool {
        self.live_bindings(action)
            .iter()
            .any(|b| b.input == input && held.contains(b.modifiers))
    }

    /// The bindings of `action` that act: its layer's without those that gave way; none for no
    /// such action.
    pub fn live_bindings(&self, action: &str) -> Vec<Binding> {
        let Some(action) = self.action(action) else {
            return Vec::new();
        };
        let listed = self.listed_action(action, &self.chosen());
        listed.bindings.into_iter().map(|(b, _)| b).collect()
    }

    /// The keys the player chose, each with the actions it was chosen for: the bindings of the
    /// user's layer the layers below do not give their action already (the first change to an
    /// action copies the list below it, and nobody chose those keys).
    fn chosen(&self) -> BTreeMap<(Input, Modifiers), Vec<(Action, Binding)>> {
        let mut out: BTreeMap<_, Vec<(Action, Binding)>> = BTreeMap::new();
        for (id, list) in self.user.iter() {
            // An action of a pack that is not open.
            let Some(action) = self.action(id) else {
                continue;
            };
            let below = self.below(id);
            for binding in list.iter().filter(|b| !below.contains(b)) {
                out.entry((binding.input, binding.modifiers))
                    .or_default()
                    .push((action.clone(), *binding));
            }
        }
        out
    }

    /// `action` as it is listed: a binding the player did not choose gives way to one they did
    /// choose for another action, where one press would act on both ([`both_act`], as the
    /// conflicts are found), in the same part of the game ([`one_context`]), unless the player
    /// shares the key ([`Binding::shared`]).
    fn listed_action(
        &self,
        action: Action,
        chosen: &BTreeMap<(Input, Modifiers), Vec<(Action, Binding)>>,
    ) -> Listed {
        let (list, source) = self.bindings_of(&action.id);
        let mut bindings = Vec::new();
        let mut gave_way = Vec::new();
        for binding in list {
            let at = chosen.get(&(binding.input, binding.modifiers));
            let at = at.map_or(&[][..], Vec::as_slice);
            let mine = (action.id.to_string(), source, binding.trigger);
            let own = at.iter().any(|(a, b)| a.id == action.id && b == binding);
            let to: Vec<String> = at
                .iter()
                .filter(|(other, theirs)| {
                    let theirs_now = (other.id.to_string(), Source::User, theirs.trigger);
                    !own && !theirs.shared
                        && one_context(action.group, other.group)
                        && both_act(&mine, &theirs_now)
                })
                .map(|(other, _)| other.id.to_string())
                .collect();
            if to.is_empty() {
                bindings.push((*binding, source));
            } else {
                gave_way.push(GaveWay {
                    binding: *binding,
                    to,
                });
            }
        }
        Listed {
            action,
            source,
            bindings,
            gave_way,
        }
    }

    /// Every action with its bindings and their source: the engine's in the listing's order,
    /// then the declared ones ([`ActionMap::declared`]). A binding whose key the player chose
    /// for another action is apart, under what gave way.
    pub fn listed(&self) -> Vec<Listed> {
        let chosen = self.chosen();
        ACTIONS
            .iter()
            .cloned()
            .chain(self.declared())
            .map(|action| self.listed_action(action, &chosen))
            .collect()
    }

    /// The conflicts of the map: every input with modifiers that two different actions are
    /// bound to, in the listing's order. A `click` and a `hold` of two actions on one input
    /// are none: a press is one or the other, never both (the click is a press shorter than
    /// the hold's time), which is how one button does two things
    /// (`docs/design/controls.md`, *A click and a hold on one button*). An action of an open
    /// menu's tabs and one of the game are none either: a press is the menu's or the game's.
    pub fn conflicts(&self) -> Vec<Conflict> {
        self.bound_by_key()
            .into_iter()
            .filter_map(|((input, modifiers), bound)| {
                // A binding is in conflict with one of another action that is not its
                // click-and-hold complement.
                let actions: Vec<(String, Source)> = bound
                    .iter()
                    .filter(|mine| bound.iter().any(|other| both_act(mine, other)))
                    .map(|(id, source, _)| (id.clone(), *source))
                    .collect();
                let first = actions
                    .first()
                    .is_some_and(|(id, _)| actions.iter().any(|(other, _)| other != id));
                first.then_some(Conflict {
                    input,
                    modifiers,
                    actions,
                })
            })
            .collect()
    }

    /// Every input with its modifiers and what is bound to it, in the listing's order.
    fn bound_by_key(&self) -> BTreeMap<(Input, Modifiers), Bound> {
        let mut by_key: BTreeMap<(Input, Modifiers), Bound> = BTreeMap::new();
        for listed in self.listed() {
            for (binding, source) in listed.bindings {
                by_key
                    .entry((binding.input, binding.modifiers))
                    .or_default()
                    .push((listed.action.id.to_string(), source, binding.trigger));
            }
        }
        by_key
    }

    /// The conflicts seen from each action: for an action and an input with its modifiers, the
    /// other actions a press of that input acts on with it, each once, in the listing's order.
    /// What a person reads beside a key of the controls list. [`ActionMap::conflicts`] lists
    /// the same pairs by input, and those a mode shares on purpose too ([`shared_by_a_mode`]).
    pub fn clashes(&self) -> BTreeMap<(String, Input, Modifiers), Vec<String>> {
        let mut out: BTreeMap<(String, Input, Modifiers), Vec<String>> = BTreeMap::new();
        for ((input, modifiers), bound) in self.bound_by_key() {
            for mine in &bound {
                let clashing = |other: &&_| both_act(mine, other) && !shared_by_a_mode(mine, other);
                for other in bound.iter().filter(clashing) {
                    let with = out.entry((mine.0.clone(), input, modifiers)).or_default();
                    if !with.contains(&other.0) {
                        with.push(other.0.clone());
                    }
                }
            }
        }
        out
    }

    /// The conflicts that touch `id`.
    pub fn conflicts_of(&self, id: &str) -> Vec<Conflict> {
        self.conflicts()
            .into_iter()
            .filter(|c| c.actions.iter().any(|(a, _)| a == id))
            .collect()
    }

    /// The user's list for a known action: their own, or a copy of the list below it.
    fn user_list(&self, id: &str) -> Vec<Binding> {
        match self.user.get(id) {
            Some(list) => list.to_vec(),
            None => self.below(id).to_vec(),
        }
    }

    /// The bindings under the user's layer: the pack's, else the last mode's that has the
    /// known action, else the defaults.
    fn below(&self, id: &str) -> &[Binding] {
        if let Some(list) = self.pack.get(id) {
            return list;
        }
        self.modes
            .iter()
            .rev()
            .find_map(|(_, layer)| layer.get(id))
            .or_else(|| action_of(id).map(|a| a.defaults))
            .unwrap_or(&[])
    }

    /// Binds `binding` to `action` in the user layer: added to its list, or with `replace`
    /// the list itself. The list starts as a copy of the one below the first time the action
    /// is touched. A binding that is already there changes nothing but whether its key is
    /// shared. The binding is taken as it is written: one that names no trigger is a plain
    /// press. The error names the action, the binding and what is wrong with it.
    pub fn bind(
        &mut self,
        action: &str,
        binding: Binding,
        replace: bool,
    ) -> Result<Change, String> {
        let a = self.action(action).ok_or_else(|| unknown_action(action))?;
        let id = a.id.to_string();
        check_fits(&id, a.kind, &binding)?;
        let before = self.bindings_of(&id).0.to_vec();
        let mut list = self.user_list(&id);
        if replace {
            list = vec![binding];
        } else if let Some(there) = list.iter_mut().find(|b| b.sharing() == binding.sharing()) {
            *there = binding;
        } else {
            if list.len() >= MAX_BINDINGS {
                return Err(format!(
                    "`{id}` already has {} bindings, the most; unbind one first (input.unbind \
                     {{action, binding}})",
                    list.len()
                ));
            }
            list.push(binding);
        }
        Ok(self.keep_user(a, list, before))
    }

    /// A key picked for `action`, as the controls list picks one (`input.bind` with `replace:
    /// "device"`): `binding` as it was parsed and `written` as it was given, so that a trigger
    /// or a scale the binding **names** wins (a `press`, a `-1` included) and one it does not
    /// name is kept from the action: **the pick changes the key, never the trigger** (the way
    /// the action had on its device, [`ActionMap::kept_trigger`]) nor the side (for an axis the
    /// "on" side, +1: [`ActionMap::kept_scale`]).
    ///
    /// **A key picked for one device leaves the other devices alone**: it replaces the
    /// bindings of its own hands ([`Input::same_hands`]: the keyboard and the mouse, or the
    /// pad) and every binding of the others stands, to the letter. The picked key takes the
    /// place of the first binding it replaced, so the row keeps its order.
    ///
    /// On an axis, held or relative, **the pick replaces what is of its own shape**: an input
    /// that gives one side (a key, a button, a wheel notch) or one that gives both (a stick,
    /// the mouse's motion). A key or button never takes the stick or the motion, which stands,
    /// and a stick picked takes the stick of its hands and leaves the keys. And for a key:
    /// - it replaces the keys of its own side on its own hands (W picked away leaves S);
    /// - **a key of the action's other side, picked, swaps the two**: S picked for walking
    ///   forward becomes +1 and W becomes -1, so no side is ever left without a key, and the
    ///   picked key keeps its place in the row.
    ///
    /// So after any pick every side an axis had still has an input on the same hands. Until
    /// 2026-12-27 the pick was a plain press and the action's only key on every device: who
    /// picked another key for Crouch lost the pad's button, and a forward key picked took
    /// backward away.
    pub fn pick(
        &mut self,
        action: &str,
        mut binding: Binding,
        written: &Value,
    ) -> Result<Change, String> {
        let a = self.action(action).ok_or_else(|| unknown_action(action))?;
        let id = a.id.to_string();
        check_fits(&a.id, a.kind, &binding)?;
        if !Binding::names(written, "trigger") {
            binding.trigger = self.kept_trigger(&a.id, binding.input);
        }
        if !Binding::names(written, "scale") {
            binding.scale = self.kept_scale(&id, binding.input);
        }
        let before = self.bindings_of(&id).0.to_vec();
        let mut list = self.user_list(&id);
        let has_sides = matches!(a.kind, Kind::Axis | Kind::Relative);
        let same_hands = |input: Input| binding.input.same_hands(input);
        // An input that gives both sides of an axis at once (a stick, the mouse's motion) and
        // one that gives a side (a key, a button, a wheel notch) do not replace each other: a
        // pad button picked for walking is added beside the left stick, and the stick stands;
        // a stick picked for an axis replaces the stick of its hands and leaves the keys. What
        // the pick replaces is of its own shape, on its own hands, and of its side.
        let pick_gives_both =
            has_sides && matches!(binding.input.kind(), InputKind::Stick | InputKind::Motion);
        let gives_both = |b: &Binding| {
            has_sides && matches!(b.input.kind(), InputKind::Stick | InputKind::Motion)
        };
        let same_shape = |b: &Binding| gives_both(b) == pick_gives_both;
        // A key of the axis's other side, picked: the two swap, so no side is left without a
        // key. S picked for walking forward (it was -1) takes W's side, +1, and W takes S's,
        // -1: every key of that side on the pick's hands is turned to the pick's old side, and
        // stands. The pick's own old binding is replaced, whatever its side was, and the pick
        // takes its place.
        let swap = before
            .iter()
            .position(|b| b.same_key(&binding))
            .filter(|_| has_sides)
            .filter(|&at| {
                before
                    .get(at)
                    .is_some_and(|b| b.scale * binding.scale < 0.0)
            });
        if let Some(at) = swap {
            let was = before.get(at).map_or(-binding.scale, |b| b.scale);
            for b in list
                .iter_mut()
                .filter(|b| same_hands(b.input) && !b.same_key(&binding) && !gives_both(b))
            {
                if b.scale * binding.scale > 0.0 {
                    b.scale = was;
                }
            }
        }
        // What the picked key replaces: the bindings of its own shape on its own hands, and
        // for an axis those of its own side (a key picked for walking forward takes W's place
        // and leaves S, the backward key, and the left stick, which gives both). In a swap it
        // is the pick's own old binding, and its place.
        let replaced = |b: &Binding| {
            same_hands(b.input)
                && same_shape(b)
                && (b.same_key(&binding) || !has_sides || b.scale * binding.scale > 0.0)
        };
        let at = swap.or_else(|| before.iter().position(&replaced));
        list.retain(|b| !replaced(b));
        let at = at.unwrap_or(list.len()).min(list.len());
        list.insert(at, binding);
        Ok(self.keep_user(a, list, before))
    }

    /// The side a key picked for an axis `action` takes, held or relative, when the binding
    /// names none: **+1, the "on" side** (forward, right, up), whatever the row's first key
    /// is, so that it is the same before and after a swap (W picked after S was is forward
    /// again). Only an action that has no +1 on its hands but a -1 takes that. On a button
    /// the scale is 1 always. A binding that names a scale gets it.
    pub fn kept_scale(&self, action: &str, input: Input) -> f64 {
        let (list, _) = self.bindings_of(action);
        list.iter()
            .find(|b| input.same_hands(b.input))
            .filter(|_| {
                list.iter()
                    .all(|o| !input.same_hands(o.input) || o.scale < 0.0)
            })
            .map_or(1.0, |b| b.scale)
    }

    /// The way `action` acts on the device of `input`, for a key picked there: the trigger of
    /// its first binding on that device in the list the layers give now (the user's if they
    /// changed the action, else what is below), else of its first binding, else a press: an
    /// action that is bound to nothing keeps nothing. So a pad's button picked for an action
    /// keeps the pad's way and a mouse button the mouse's, where the two differ (`aim`: a click
    /// on the mouse, a press on the pad), and a key picked for an action that has none on the
    /// keyboard keeps the first way it had.
    ///
    /// **The wheel has no length**: a notch is a press and a release at one instant, and a
    /// `hold` or a `long_press` never comes of it. Picked on the wheel, such a way becomes what
    /// a notch can do: a `toggle` where the action has a way that stays on (a `click`, a
    /// `toggle` or a `double_tap` among its bindings, as `free_look` has), else a `press`. A
    /// `click`, a `toggle`, a `double_tap`, a `tap` and a `release` act on a notch as they are,
    /// and stay.
    pub fn kept_trigger(&self, action: &str, input: Input) -> Trigger {
        let (list, _) = self.bindings_of(action);
        let kept = list
            .iter()
            .find(|b| b.input.device() == input.device())
            .or_else(|| list.first())
            .map_or(Trigger::Press, |b| b.trigger);
        if input.kind() == InputKind::Wheel && matches!(kept, Trigger::Hold | Trigger::LongPress) {
            let stays_on = list.iter().any(|b| {
                matches!(
                    b.trigger,
                    Trigger::Click | Trigger::Toggle | Trigger::DoubleTap
                )
            });
            return if stays_on {
                Trigger::Toggle
            } else {
                Trigger::Press
            };
        }
        kept
    }

    /// Takes bindings off `action` in the user layer: those of the same input and modifiers
    /// ([`Binding::same_key`]), or every binding when `binding` is `None`. A binding it does
    /// not have is an error that names the ones it has.
    pub fn unbind(&mut self, action: &str, binding: Option<&Binding>) -> Result<Change, String> {
        let a = self.action(action).ok_or_else(|| unknown_action(action))?;
        let id = a.id.to_string();
        let before = self.bindings_of(&id).0.to_vec();
        let mut list = self.user_list(&id);
        match binding {
            Some(wanted) => {
                let was = list.len();
                list.retain(|b| !b.same_key(wanted));
                if list.len() == was {
                    return Err(format!(
                        "`{id}` has no binding of `{}`; {}",
                        wanted.input.written(wanted.modifiers),
                        describe_bindings(&before)
                    ));
                }
            }
            None => list.clear(),
        }
        Ok(self.keep_user(a, list, before))
    }

    /// Forgets the user layer's `action`, or the whole layer when `action` is `None`: the
    /// layers below give their bindings again. Answers the actions that were reset, in the
    /// listing's order. An unknown action is an error.
    pub fn reset(&mut self, action: Option<&str>) -> Result<Vec<Change>, String> {
        let ids: Vec<Action> = match action {
            Some(id) => vec![self.action(id).ok_or_else(|| unknown_action(id))?],
            None => self
                .listed()
                .into_iter()
                .map(|l| l.action)
                .filter(|a| self.user.get(a.id.as_ref()).is_some())
                .collect(),
        };
        let reset: Vec<Action> = ids
            .into_iter()
            .filter(|a| self.user.remove(a.id.as_ref()).is_some())
            .collect();
        let mut changed = !reset.is_empty();
        if action.is_none() && self.user.hold_ms().is_some() {
            // The whole layer is forgotten: the hold's time with it.
            self.user.set_hold_ms(None);
            changed = true;
        }
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(reset.into_iter().map(|a| self.change(a, true)).collect())
    }

    /// Puts `list` in the user layer when it differs from what the layers below give (else
    /// the action is left to them), and answers the action as it is bound now.
    fn keep_user(&mut self, a: Action, list: Vec<Binding>, before: Vec<Binding>) -> Change {
        let changed = list != before;
        if changed {
            if list == self.below(a.id.as_ref()) {
                self.user.remove(a.id.as_ref());
            } else {
                self.user.set(a.id.as_ref(), list);
            }
            self.revision = self.revision.saturating_add(1);
        }
        self.change(a, changed)
    }

    /// The answer for `a` as it is bound now.
    fn change(&self, a: Action, changed: bool) -> Change {
        let id = a.id.to_string();
        let mut listed = self.listed();
        let took_from = listed
            .iter()
            .filter(|l| l.gave_way.iter().any(|g| g.to.contains(&id)))
            .map(|l| l.action.id.to_string())
            .collect();
        listed.retain(|l| l.action.id == a.id);
        let (source, bindings, gave_way) = listed.pop().map_or_else(
            || (Source::Default, Vec::new(), Vec::new()),
            |l| (l.source, l.bindings, l.gave_way),
        );
        Change {
            action: a,
            source,
            changed,
            bindings,
            gave_way,
            took_from,
            conflicts: self.conflicts_of(&id),
        }
    }
}

/// Whether one press acts on both `a` and `b`, two bindings of one input with the same
/// modifiers: they are two actions', both the game's or both an open menu's, and no press is
/// the one's or the other's by its time alone ([`shares_a_press`]).
fn both_act(a: &(String, Source, Trigger), b: &(String, Source, Trigger)) -> bool {
    a.0 != b.0 && is_menu_action(&a.0) == is_menu_action(&b.0) && !shares_a_press(a.2, b.2)
}

/// Whether actions of the two groups act in one part of the game, so that a key the player gives
/// one of them is taken from the other. Driving and the game master's mode are parts of their own:
/// a key chosen for walking about does not take the handbrake off it, nor one chosen for the
/// pedals the hand that opens a door. Such a pair stays a conflict, and is named.
fn one_context(a: Group, b: Group) -> bool {
    let apart = |group| matches!(group, Group::Vehicles | Group::GameMaster);
    a == b || !(apart(a) || apart(b))
}

/// Whether `a` and `b` share their key because a mode of the engine means them to: its own
/// layer puts its keys over the defaults (in a driver's seat the walking keys are the pedals)
/// and may give one key two uses (the back pedal brakes and reverses). Nobody chose that key,
/// so it is no clash to a person; a pack's or the player's own key on one of a mode's is.
fn shared_by_a_mode(a: &(String, Source, Trigger), b: &(String, Source, Trigger)) -> bool {
    let shipped = |source| matches!(source, Source::Default | Source::Mode);
    (a.1 == Source::Mode || b.1 == Source::Mode) && shipped(a.1) && shipped(b.1)
}

/// Whether a press of one input can act on both `a` and `b`: it cannot for a `click` and a
/// `hold` (the click is over before the hold begins, and a press that lasts is no click), nor
/// for a `tap` beside a `hold` or a `long_press` (the tap is over before either begins, and a
/// press that lasts is no tap).
fn shares_a_press(a: Trigger, b: Trigger) -> bool {
    let short = |t: Trigger| matches!(t, Trigger::Click | Trigger::Tap);
    let long = |t: Trigger| matches!(t, Trigger::Hold | Trigger::LongPress);
    (a == Trigger::Click && b == Trigger::Hold)
        || (b == Trigger::Click && a == Trigger::Hold)
        || (short(a) && long(b))
        || (short(b) && long(a))
}

/// The bindings an error names: `` `Space`, `PadSouth` ``, or `none`.
fn describe_bindings(bindings: &[Binding]) -> String {
    if bindings.is_empty() {
        return "it has no binding".to_string();
    }
    let written: Vec<String> = bindings
        .iter()
        .map(|b| format!("`{}`", b.input.written(b.modifiers)))
        .collect();
    format!("its bindings are {}", written.join(", "))
}

/// When a device's event happened, in milliseconds since a moment the caller names (the
/// window's last frame): no earlier than `from_ms`, no later than `to_ms`. A device that
/// dates its events knows the moment, and the two are one ([`Seen::at`]). Where the platform
/// hands them over undated, all that came during a frame at once, the event happened somewhere
/// between the last time the window looked and now ([`Seen::between`]), and what is measured
/// from it is the shortest it can have been: a slow frame never makes a hold of a tap.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    /// The earliest moment it can have happened.
    pub from_ms: f64,
    /// The latest.
    pub to_ms: f64,
}

impl Seen {
    /// It happened at `ms`.
    pub fn at(ms: f64) -> Seen {
        Seen::between(ms, ms)
    }

    /// It happened between `from_ms` and `to_ms`. Not a number, or a moment before the
    /// caller's, is the caller's moment itself, and the end is never before the start.
    pub fn between(from_ms: f64, to_ms: f64) -> Seen {
        let clean = |ms: f64| if ms.is_finite() { ms.max(0.0) } else { 0.0 };
        let from_ms = clean(from_ms);
        Seen {
            from_ms,
            to_ms: clean(to_ms).max(from_ms),
        }
    }

    /// An event handed over `elapsed_ms` after the caller's moment, which happened `age_ms`
    /// before that: `None`, or an age that is no time, where the platform does not say.
    pub fn handed_over(elapsed_ms: f64, age_ms: Option<f64>) -> Seen {
        match age_ms {
            Some(age) if age.is_finite() && age >= 0.0 => Seen::at(elapsed_ms - age),
            _ => Seen::between(0.0, elapsed_ms),
        }
    }
}

/// Turns device events and a time into actions: the levels and edges of the buttons, the
/// values of the held axes and the pending changes of the relative ones. Held by a window
/// next to its map ([`ActionMap`]); rebuilt when the map changes ([`Resolver::rebind`]).
///
/// A press of an input goes to the bindings of that input whose modifiers are all held, the
/// ones with the most modifiers winning (so Ctrl and the wheel do one thing and the plain
/// wheel another); when two actions tie, both act, and `input.conflicts` reports it. The
/// release goes to the bindings that won the press, whatever is held by then. A button that
/// turns on is *tapped* until the next tick ([`Resolver::ticked`]), so a tap shorter than a
/// tick still reaches one. The time is the caller's, in milliseconds.
#[derive(Clone, Debug)]
pub struct Resolver {
    /// The revision of the map this holds.
    revision: u64,
    /// Every effective binding, in the listing's order, with its action.
    effective: Vec<(Action, Binding)>,
    /// For each input, the bindings that take it, and for each action those it has.
    by_input: BTreeMap<Input, Vec<usize>>,
    by_action: BTreeMap<String, Vec<usize>>,
    /// The state of each binding, by the same index as `effective`.
    state: Vec<BindingState>,
    /// The inputs held now.
    held: BTreeSet<Input>,
    /// For each input held, the bindings that won its press and take its release.
    won: BTreeMap<Input, Vec<usize>>,
    /// The last value of each stick.
    sticks: BTreeMap<Input, f64>,
    /// For each group, the device that owns its held axes: the last one that pressed a key
    /// or moved a stick off centre there.
    owner: BTreeMap<Group, Device>,
    /// The change of each relative axis since it was last read.
    pending: BTreeMap<String, f64>,
    /// The window actions that turned on since the last take, in order, by id.
    fired: Vec<String>,
    /// The last time the caller mentioned.
    now_ms: f64,
    /// How long a press must be held to be a `hold`, and past which it is no `click`:
    /// the map's ([`ActionMap::hold_ms`]).
    hold_ms: f64,
}

/// What became of one binding.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BindingState {
    /// Whether the input is held.
    held: bool,
    /// When it was pressed.
    since_ms: f64,
    /// Whether it is on now.
    on: bool,
    /// On for one tick only (a release, a long press).
    pulse: bool,
    /// Turned on since the last tick: a tap shorter than a tick still counts.
    tapped: bool,
    /// A toggle's or a double tap's state.
    latched: bool,
    /// When the press before this one was, for a double tap.
    last_tap_ms: Option<f64>,
    /// Whether a long press fired for this hold.
    long_fired: bool,
}

/// What a press or a release does to a binding.
#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    /// Nothing.
    Nothing,
    /// Turns on until further notice.
    On,
    /// Turns off.
    Off,
    /// Turns on for one tick.
    Pulse,
}

/// A time as the resolver takes it: not a number counts as the last one it heard of.
fn clean_time(now_ms: f64, last_ms: f64) -> f64 {
    if now_ms.is_finite() { now_ms } else { last_ms }
}

/// A deflection as the resolver takes it: -1 to 1, and not a number is rest.
fn clean_axis(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

impl Resolver {
    /// The resolver of `map`.
    pub fn new(map: &ActionMap) -> Resolver {
        let mut resolver = Resolver {
            revision: map.revision(),
            effective: Vec::new(),
            by_input: BTreeMap::new(),
            by_action: BTreeMap::new(),
            state: Vec::new(),
            held: BTreeSet::new(),
            won: BTreeMap::new(),
            sticks: BTreeMap::new(),
            owner: BTreeMap::new(),
            pending: BTreeMap::new(),
            fired: Vec::new(),
            now_ms: 0.0,
            hold_ms: map.hold_ms(),
        };
        for listed in map.listed() {
            // The tabs' keys are an open menu's, which asks the map itself
            // ([`ActionMap::is_press_of`]): in the game they are nobody's.
            if is_menu_action(&listed.action.id) {
                continue;
            }
            for (binding, _) in listed.bindings {
                let mut bindings = vec![(listed.action.clone(), binding)];
                if listed.action.id == "stance_cycle" {
                    if let Some((_, click)) = bindings.first_mut() {
                        click.trigger = Trigger::Click;
                    }
                    let mut hold_action = listed.action.clone();
                    hold_action.id = Cow::Borrowed("$stance_cycle_hold");
                    bindings.push((
                        hold_action,
                        Binding {
                            trigger: Trigger::Hold,
                            ..binding
                        },
                    ));
                }
                for (action, binding) in bindings {
                    let index = resolver.effective.len();
                    resolver
                        .by_input
                        .entry(binding.input)
                        .or_default()
                        .push(index);
                    resolver
                        .by_action
                        .entry(action.id.to_string())
                        .or_default()
                        .push(index);
                    resolver.effective.push((action, binding));
                    resolver.state.push(BindingState::default());
                }
            }
        }
        resolver
    }

    /// The revision of the map this holds.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Holds `map` from now on. The inputs held now count as bound to the new map, without
    /// firing anything: a key held while its action is rebound stays held, and a toggle
    /// starts over.
    pub fn rebind(&mut self, map: &ActionMap) {
        let held = std::mem::take(&mut self.held);
        let sticks = std::mem::take(&mut self.sticks);
        let owner = std::mem::take(&mut self.owner);
        let now_ms = self.now_ms;
        *self = Resolver::new(map);
        self.sticks = sticks;
        self.owner = owner;
        self.now_ms = now_ms;
        for input in &held {
            let winners = self.winners(*input, Modifiers::of(&held));
            self.won.insert(*input, winners.clone());
            for index in winners {
                self.press(index, Seen::at(now_ms), true);
            }
        }
        self.held = held;
    }

    /// The bindings of `input` whose modifiers are all held, the ones with the most
    /// modifiers only.
    fn winners(&self, input: Input, held: Modifiers) -> Vec<usize> {
        let empty = Vec::new();
        let mut best: Vec<usize> = Vec::new();
        let mut most = 0;
        for &index in self.by_input.get(&input).unwrap_or(&empty) {
            let wanted = match self.effective.get(index) {
                Some((_, binding)) => binding.modifiers,
                None => continue,
            };
            if !held.contains(wanted) {
                continue;
            }
            match wanted.count().cmp(&most) {
                std::cmp::Ordering::Greater => {
                    most = wanted.count();
                    best = vec![index];
                }
                std::cmp::Ordering::Equal => best.push(index),
                std::cmp::Ordering::Less => {}
            }
        }
        best
    }

    /// A button (a key, a mouse button, a pad button) went down or up at `now_ms`.
    pub fn button(&mut self, input: Input, pressed: bool, now_ms: f64) {
        self.button_seen(input, pressed, Seen::at(now_ms));
    }

    /// As [`Resolver::button`], for a button that went down or up at the moment `seen` tells,
    /// on the resolver's own clock. A press is measured from the last moment it can have
    /// begun to the first it can have ended; the holds and the long presses that are due by
    /// then come first, so one that began and ended between two calls of
    /// [`Resolver::advance`] is not lost.
    pub fn button_seen(&mut self, input: Input, pressed: bool, seen: Seen) {
        if !matches!(input.kind(), InputKind::Button | InputKind::Wheel) {
            return;
        }
        let from_ms = clean_time(seen.from_ms, self.now_ms);
        let to_ms = clean_time(seen.to_ms, from_ms).max(from_ms);
        // What the other inputs, or this one, held long enough by then.
        self.advance(from_ms);
        self.now_ms = self.now_ms.max(to_ms);
        if pressed {
            // A pad is read every frame and says "held" again: not a new press.
            if !self.held.insert(input) {
                return;
            }
            let winners = self.winners(input, Modifiers::of(&self.held));
            for &index in &winners {
                self.press(index, Seen { from_ms, to_ms }, false);
            }
            self.won.insert(input, winners);
        } else {
            self.held.remove(&input);
            if let Some(winners) = self.won.remove(&input) {
                for index in winners {
                    self.release(index, from_ms, false);
                }
            }
        }
    }

    /// One notch of the wheel at `now_ms`: a press and a release at the same instant, which
    /// is one step for a relative axis and one tap for a button.
    pub fn wheel(&mut self, input: Input, now_ms: f64) {
        self.button(input, true, now_ms);
        self.button(input, false, now_ms);
    }

    /// A stick's deflection, -1 to 1, at `now_ms` (the device's dead zone already taken out:
    /// at rest it is 0; not a number is rest). A stick moved off centre takes the held axes
    /// of its group for its device until a key bound to them is pressed.
    pub fn stick(&mut self, input: Input, value: f64, now_ms: f64) {
        if input.kind() != InputKind::Stick {
            return;
        }
        self.now_ms = self.now_ms.max(clean_time(now_ms, self.now_ms));
        let value = clean_axis(value);
        self.sticks.insert(input, value);
        if value != 0.0 {
            self.take_axes(input, input.device());
        }
    }

    /// Gives the held axes of every group that `input` is bound to a held axis of, to
    /// `device`: the last device used owns them.
    fn take_axes(&mut self, input: Input, device: Device) {
        let empty = Vec::new();
        let groups: Vec<Group> = self
            .by_input
            .get(&input)
            .unwrap_or(&empty)
            .iter()
            .filter_map(|index| self.effective.get(*index))
            .filter(|(action, _)| action.kind == Kind::Axis)
            .map(|(action, _)| action.group)
            .collect();
        for group in groups {
            self.owner.insert(group, device);
        }
    }

    /// A relative input's change since the last call: the mouse's motion in pixels, or a
    /// stick's look in pixels for this frame. Each binding of the input whose modifiers are
    /// held adds `change` times its scale to its action.
    pub fn motion(&mut self, input: Input, change: f64) {
        if !change.is_finite() {
            return;
        }
        for index in self.winners(input, Modifiers::of(&self.held)) {
            let Some((action, binding)) = self.effective.get(index).cloned() else {
                continue;
            };
            if action.kind == Kind::Relative {
                *self.pending.entry(action.id.to_string()).or_insert(0.0) += change * binding.scale;
            }
        }
    }

    /// Time passed: the holds and the long presses that are due turn on or fire.
    pub fn advance(&mut self, now_ms: f64) {
        self.now_ms = self.now_ms.max(clean_time(now_ms, self.now_ms));
        for index in 0..self.state.len() {
            let Some(state) = self.state.get(index).copied() else {
                continue;
            };
            if !state.held {
                continue;
            }
            let Some(binding) = self.effective.get(index).map(|(_, b)| *b) else {
                continue;
            };
            match binding.trigger {
                Trigger::Hold if !state.on && self.now_ms - state.since_ms >= self.hold_ms => {
                    self.turn_on(index, false)
                }
                Trigger::LongPress
                    if !state.long_fired && self.now_ms - state.since_ms >= LONG_PRESS_MS =>
                {
                    if let Some(state) = self.state.get_mut(index) {
                        state.long_fired = true;
                    }
                    self.pulse(index);
                }
                _ => {}
            }
        }
    }

    /// What a press at the moment `seen` tells does to the binding `index`.
    fn press(&mut self, index: usize, seen: Seen, quiet: bool) {
        let now_ms = seen.to_ms;
        let Some(binding) = self.effective.get(index).map(|(_, b)| *b) else {
            return;
        };
        let mut state = self.state.get(index).copied().unwrap_or_default();
        state.held = true;
        state.since_ms = now_ms;
        let outcome = match binding.trigger {
            Trigger::Press => Outcome::On,
            Trigger::LongPress => {
                state.long_fired = false;
                Outcome::Nothing
            }
            Trigger::Release | Trigger::Hold => Outcome::Nothing,
            // Pressed before the map moved: its release is no click and no tap (the latch
            // starts over).
            Trigger::Click | Trigger::Tap if quiet => {
                state.since_ms = now_ms - self.hold_ms;
                Outcome::Nothing
            }
            Trigger::Click | Trigger::Tap => Outcome::Nothing,
            Trigger::Toggle if quiet => Outcome::Nothing,
            Trigger::Toggle => {
                state.latched = !state.latched;
                if state.latched {
                    Outcome::On
                } else {
                    Outcome::Off
                }
            }
            Trigger::DoubleTap if quiet => Outcome::Nothing,
            Trigger::DoubleTap => match state
                .last_tap_ms
                .filter(|t| seen.from_ms - t <= DOUBLE_TAP_MS)
            {
                Some(_) => {
                    state.last_tap_ms = None;
                    state.latched = !state.latched;
                    if state.latched {
                        Outcome::On
                    } else {
                        Outcome::Off
                    }
                }
                None => {
                    state.last_tap_ms = Some(now_ms);
                    Outcome::Nothing
                }
            },
        };
        if let Some(held) = self.state.get_mut(index) {
            *held = state;
        }
        if !quiet && binding.input.kind() == InputKind::Button {
            self.take_axes(binding.input, binding.input.device());
        }
        self.apply(index, outcome, quiet);
    }

    /// What a release at `now_ms`, the first moment it can have happened, does to the binding
    /// `index`: never before the press it ends; `forced` when the window let
    /// the button go itself (the pointer was released), which is nobody's click.
    fn release(&mut self, index: usize, now_ms: f64, forced: bool) {
        let Some((action, binding)) = self.effective.get(index) else {
            return;
        };
        let cycle = action.id == "stance_cycle";
        let binding = *binding;
        let mut state = self.state.get(index).copied().unwrap_or_default();
        let now_ms = now_ms.max(state.since_ms);
        state.held = false;
        let outcome = match binding.trigger {
            Trigger::Press | Trigger::Hold => Outcome::Off,
            Trigger::Release => Outcome::Pulse,
            Trigger::LongPress => {
                state.long_fired = false;
                Outcome::Nothing
            }
            Trigger::Toggle | Trigger::DoubleTap => Outcome::Nothing,
            // A click or a tap: let go before the hold's time. A press that lasted is none: it
            // was the hold's, on this binding's action or another's. A tap fires once, for
            // one tick; a click flips its latch.
            Trigger::Click | Trigger::Tap
                if !forced
                    && now_ms >= state.since_ms
                    && now_ms - state.since_ms < self.hold_ms =>
            {
                if binding.trigger == Trigger::Tap || cycle {
                    Outcome::Pulse
                } else {
                    state.latched = !state.latched;
                    if state.latched {
                        Outcome::On
                    } else {
                        Outcome::Off
                    }
                }
            }
            Trigger::Click | Trigger::Tap => Outcome::Nothing,
        };
        if let Some(held) = self.state.get_mut(index) {
            *held = state;
        }
        self.apply(index, outcome, false);
    }

    /// Does `outcome` to the binding `index`; `quiet` fires nothing and taps nothing.
    fn apply(&mut self, index: usize, outcome: Outcome, quiet: bool) {
        match outcome {
            Outcome::Nothing => {}
            Outcome::On => self.turn_on(index, quiet),
            Outcome::Off => self.turn_off(index),
            Outcome::Pulse => {
                self.turn_on(index, quiet);
                if let Some(state) = self.state.get_mut(index) {
                    state.pulse = true;
                }
            }
        }
    }

    /// The binding turns on: tapped until the next tick, fired for the window, a step for
    /// a relative axis.
    fn turn_on(&mut self, index: usize, quiet: bool) {
        let Some((action, binding)) = self.effective.get(index) else {
            return;
        };
        // Read before anything of `self` is written: the id, who acts on it, its kind.
        let id = action.id.to_string();
        let window = action.output == Output::Window;
        let relative = action.kind == Kind::Relative;
        if let Some(state) = self.state.get_mut(index) {
            state.on = true;
            state.tapped = state.tapped || !quiet;
        }
        if quiet {
            return;
        }
        if window {
            self.fired.push(id);
            return;
        }
        if relative {
            *self.pending.entry(id).or_insert(0.0) += binding.scale;
        }
    }

    /// The binding turns off.
    fn turn_off(&mut self, index: usize) {
        if let Some(state) = self.state.get_mut(index) {
            state.on = false;
        }
    }

    /// The binding turns on for one tick.
    fn pulse(&mut self, index: usize) {
        self.turn_on(index, false);
        if let Some(state) = self.state.get_mut(index) {
            state.pulse = true;
        }
    }

    /// Whether button `action` is on now; and, for an action whose [`Action::tap`] is set,
    /// whether it was tapped since the last tick (a tap shorter than a tick still reaches one).
    pub fn level(&self, action: &str) -> bool {
        let Some(indices) = self.by_action.get(action) else {
            return false;
        };
        let taps = indices
            .first()
            .and_then(|index| self.effective.get(*index))
            .is_some_and(|(action, _)| action.tap);
        indices
            .iter()
            .filter_map(|index| self.state.get(*index))
            .any(|state| state.on || (taps && state.tapped))
    }

    /// The value of held axis `action`, -1 to 1: what the device that owns its group's axes
    /// holds, every device's together until one takes them. A key counts while it is on, a
    /// stick by its deflection; a tap shorter than a tick moves nothing (a button's does).
    pub fn axis(&self, action: &str) -> f64 {
        let Some(indices) = self.by_action.get(action) else {
            return 0.0;
        };
        let group = indices
            .first()
            .and_then(|index| self.effective.get(*index))
            .map_or(Group::Movement, |(a, _)| a.group);
        let owner = self.owner.get(&group).copied();
        let mut sum = 0.0;
        for index in indices {
            let Some((_, binding)) = self.effective.get(*index) else {
                continue;
            };
            if owner.is_some_and(|device| binding.input.device() != device) {
                continue;
            }
            let value = match binding.input.kind() {
                // A held axis is what is held: a tap shorter than a tick moves nothing.
                InputKind::Button => self
                    .state
                    .get(*index)
                    .map_or(0.0, |state| f64::from(u8::from(state.on))),
                InputKind::Stick => self.sticks.get(&binding.input).copied().unwrap_or(0.0),
                _ => 0.0,
            };
            sum += value * binding.scale;
        }
        clean_axis(sum)
    }

    /// Whether `input` is held now (a key, a mouse button or a pad button the window said
    /// went down and did not say went up): what a window asks to tell a modifier the
    /// platform announces from one it already has.
    pub fn is_held(&self, input: Input) -> bool {
        self.held.contains(&input)
    }

    /// Whether button `action` was pressed since the last tick ([`Resolver::ticked`]), whatever
    /// is on now: so a press let go and made again within a tick is told from one held on
    /// (its level is the same). For a window whose record of a press the simulation spends
    /// (a vault, the fire mode, the lamp) is sent again only when it changed.
    pub fn pressed_since_tick(&self, action: &str) -> bool {
        let Some(indices) = self.by_action.get(action) else {
            return false;
        };
        indices
            .iter()
            .filter_map(|index| self.state.get(*index))
            .any(|state| state.tapped)
    }

    /// Forgets that button `action` was pressed since the last tick: what a screen over the
    /// game took is no press of the game's. What is held stays held.
    pub fn forget_press(&mut self, action: &str) {
        for index in self.by_action.get(action).into_iter().flatten() {
            if let Some(state) = self.state.get_mut(*index) {
                state.tapped = false;
            }
        }
    }

    /// The change of relative axis `action` since the last tick (the wheel's steps), read
    /// without starting it over: [`Resolver::ticked`] does.
    pub fn relative(&self, action: &str) -> f64 {
        self.pending.get(action).copied().unwrap_or(0.0)
    }

    /// The change of relative axis `action` since the last call (the look in pixels, the
    /// wheel's steps), which starts over.
    pub fn take_relative(&mut self, action: &str) -> f64 {
        self.pending.remove(action).unwrap_or(0.0)
    }

    /// The window actions that turned on since the last call, in order.
    pub fn take_fired(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fired)
    }

    /// Puts button `action` off when it is latched on by a `toggle`, a `double_tap` or a
    /// `click` binding, whatever its key: the next press of such a binding turns it on
    /// again. A plain press binding follows its key and is left alone. The window's way of
    /// clearing a toggled crouch or prone when a jump stands the character up. An action
    /// without a binding changes nothing.
    pub fn unlatch(&mut self, action: &str) {
        let Some(indices) = self.by_action.get(action).cloned() else {
            return;
        };
        for index in indices {
            let latched = self.effective.get(index).is_some_and(|(_, b)| {
                matches!(
                    b.trigger,
                    Trigger::Toggle | Trigger::DoubleTap | Trigger::Click
                )
            });
            if let Some(state) = self.state.get_mut(index)
                && latched
            {
                state.latched = false;
                state.on = false;
            }
        }
    }

    /// A tick ran with what was read: the taps have been seen, the relative axes' change
    /// starts over, and a pulse is over.
    pub fn ticked(&mut self) {
        self.pending.clear();
        for state in &mut self.state {
            state.tapped = false;
            if state.pulse {
                state.pulse = false;
                state.on = false;
            }
        }
    }

    /// Lets go of every input (the window lost the focus and will not hear them come up).
    /// Nothing stays on, not a latch.
    pub fn release_all(&mut self) {
        self.state.clear();
        self.state
            .resize(self.effective.len(), BindingState::default());
        self.held.clear();
        self.won.clear();
        self.sticks.clear();
        self.owner.clear();
        self.pending.clear();
    }

    /// The pointer was released: the mouse's buttons are let go ([`Resolver::release_device`]
    /// of the mouse); the keys and the pad stay.
    pub fn release_mouse(&mut self) {
        self.release_device(Device::Mouse);
    }

    /// Lets go of the inputs of `device` alone, and puts its sticks at rest.
    pub fn release_device(&mut self, device: Device) {
        let now_ms = self.now_ms;
        let inputs: Vec<Input> = self
            .held
            .iter()
            .copied()
            .chain(self.sticks.keys().copied())
            .filter(|input| input.device() == device)
            .collect();
        for input in inputs {
            if input.kind() == InputKind::Stick {
                self.sticks.insert(input, 0.0);
            } else if let Some(winners) = self.won.remove(&input) {
                self.held.remove(&input);
                for index in winners {
                    self.release(index, now_ms, true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(text: &str) -> ActionMap {
        let mut map = ActionMap::defaults();
        map.set_user(Layer::parse(text).unwrap());
        map
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// The controls list shows an action by its words in the person's language: every built-in
    /// one has them in each language of the engine, never the name of the key.
    #[test]
    fn every_action_has_its_words_in_the_engine_s_languages() {
        use gamecraft_project::locale::{Catalog, Fallback};
        let texts = Catalog::engine();
        for lang in ["en", "nl-BE"] {
            for action in ACTIONS.iter() {
                let key = format!("action.{}", action.id);
                let from = texts.text(lang, &key, &|_| None).1;
                assert_eq!(from, Fallback::Language, "{lang}: no words for {key}");
            }
        }
    }

    /// A key a window keeps to itself is free until a layer binds it: F3 is by default (the
    /// built-ins do not use it), and a user file that binds it makes it the game's.
    #[test]
    fn binds_says_whether_any_layer_uses_a_key() {
        let map = ActionMap::defaults();
        assert!(map.binds(Input::F1));
        assert!(map.binds(Input::KeyW));
        assert!(!map.binds(Input::F3));
        let map = user(r#"{"gamecraft_controls": 1, "bindings": {"reload": ["F3"]}}"#);
        assert!(map.binds(Input::F3));
        assert!(map.binds(Input::F1), "the other defaults stay");
        assert!(!map.binds(Input::F4));
        // An action a pack's file declares and binds counts too.
        let mut map = ActionMap::defaults();
        map.set_pack(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "actions": [
                    {"name": "salute", "label": "Salute", "kind": "button",
                     "bindings": ["F4"]}]}"#,
            )
            .unwrap(),
        );
        assert!(map.binds(Input::F4));
        assert!(!map.binds(Input::F8));
        // A mode's layer, while it is on: R is the next seat only once it is.
        let mut map = ActionMap::defaults();
        assert!(!map.binds(Input::KeyR));
        map.set_mode("march", Some(driving_layer()));
        assert!(map.binds(Input::KeyR));
        map.set_mode("march", None);
        assert!(!map.binds(Input::KeyR));
    }

    #[test]
    fn ctrl_wheel_goes_to_the_stance_and_the_plain_wheel_to_the_pace() {
        let map = user(
            r#"{"gamecraft_controls": 1, "bindings": {
                "stance_adjust": ["ctrl+WheelUp", {"input": "WheelDown", "modifiers": ["ctrl"], "scale": -1}],
                "reload": [{"input": "WheelUp", "shared": true}]}}"#,
        );
        let mut r = Resolver::new(&map);
        // Ctrl held: the notch is the stance's; nothing reloads and the pace hears nothing
        // (a binding with modifiers wins over the same input without them).
        r.button(Input::ControlLeft, true, 0.0);
        r.wheel(Input::WheelUp, 10.0);
        assert!(close(r.take_relative("stance_adjust"), 1.0));
        assert!(!r.level("reload"));
        assert_eq!(r.take_relative("pace_adjust"), 0.0);
        r.button(Input::ControlLeft, false, 20.0);
        // Without Ctrl the plain wheel goes to reload (bound over the defaults) and to the
        // pace (its default, which the player keeps beside it); the stance hears nothing.
        r.wheel(Input::WheelUp, 30.0);
        assert_eq!(r.take_relative("stance_adjust"), 0.0);
        assert!(close(r.take_relative("pace_adjust"), 1.0));
        assert!(r.level("reload"), "one tap");
        r.ticked();
        assert!(!r.level("reload"));
        // Either Control key, and one notch down lowers the stance.
        r.button(Input::ControlRight, true, 40.0);
        r.wheel(Input::WheelDown, 50.0);
        assert!(close(r.take_relative("stance_adjust"), -1.0));
        assert!(!r.level("reload"));
        assert_eq!(r.take_relative("pace_adjust"), 0.0);
        // Shift is not Ctrl: the plain bindings act.
        r.button(Input::ControlRight, false, 60.0);
        r.button(Input::ShiftLeft, true, 70.0);
        r.wheel(Input::WheelUp, 80.0);
        assert!(r.level("reload"));
        assert!(close(r.take_relative("pace_adjust"), 1.0));
    }

    #[test]
    fn the_plain_wheel_steps_the_pace_by_default_and_the_conflicts_say_so() {
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        // A step faster up, slower down; two notches before a tick are two at once (the
        // window gives one a tick).
        r.wheel(Input::WheelUp, 0.0);
        r.wheel(Input::WheelUp, 1.0);
        assert!(close(r.take_relative("pace_adjust"), 2.0));
        r.wheel(Input::WheelDown, 2.0);
        assert!(close(r.take_relative("pace_adjust"), -1.0));
        // Read without taking, then started over by the tick.
        r.wheel(Input::WheelUp, 3.0);
        assert!(close(r.relative("pace_adjust"), 1.0));
        r.ticked();
        assert_eq!(r.relative("pace_adjust"), 0.0);
        // Nothing else of the defaults is on the plain wheel: no conflict.
        assert!(map.conflicts().is_empty());
        // A pack that binds the plain wheel to reload is a conflict, reported by input: both
        // act and nothing is overwritten.
        let mut pack = ActionMap::defaults();
        pack.set_pack(
            Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"reload": ["WheelUp"]}}"#)
                .unwrap(),
        );
        let conflicts = pack.conflicts();
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        assert_eq!(
            (conflicts[0].input, conflicts[0].modifiers),
            (Input::WheelUp, Modifiers::NONE)
        );
        let ids: Vec<String> = conflicts[0]
            .actions
            .iter()
            .map(|(id, _)| id.clone())
            .collect();
        assert_eq!(ids, ["pace_adjust", "reload"]);
        assert_eq!(
            pack.bindings("pace_adjust").unwrap().0.len(),
            2,
            "still bound"
        );
        // A user who wants the wheel for reload alone takes the pace off it first.
        let mut user = pack;
        user.unbind("pace_adjust", None).unwrap();
        assert!(user.conflicts().is_empty());
        assert_eq!(user.bindings("pace_adjust").unwrap().0.len(), 0);
        assert!(user.reset(Some("pace_adjust")).unwrap()[0].changed);
        assert_eq!(user.conflicts().len(), 1, "the defaults are back");
    }

    #[test]
    fn a_hold_turns_on_after_its_time_and_a_tap_does_nothing() {
        // The default map: Alt held is free look.
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::AltLeft, true, 1000.0);
        assert!(!r.level("free_look"));
        r.advance(1000.0 + HOLD_MS - 1.0);
        assert!(!r.level("free_look"));
        r.advance(1000.0 + HOLD_MS);
        assert!(r.level("free_look"));
        r.ticked();
        assert!(r.level("free_look"), "held on, it stays on");
        r.button(Input::AltLeft, false, 1400.0);
        assert!(!r.level("free_look"));
        // A tap shorter than the hold does nothing, not even for a tick.
        r.button(Input::AltLeft, true, 2000.0);
        r.button(Input::AltLeft, false, 2100.0);
        r.advance(2300.0);
        assert!(!r.level("free_look"));
    }

    #[test]
    fn a_tap_fires_once_on_a_release_before_the_hold_s_time_beside_a_hold() {
        // A tap of C reloads and a hold of C interacts (`docs/design/controls.md`,
        // *Bindings*): one press is one or the other by its time, so the two are no conflict.
        let mut map = ActionMap::defaults();
        map.set_user(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "hold_ms": 200, "bindings": {
                    "reload": [{"input": "KeyC", "trigger": "tap"}],
                    "interact": [{"input": "KeyC", "trigger": "hold"}]}}"#,
            )
            .unwrap(),
        );
        assert!(map.conflicts().is_empty(), "{:?}", map.conflicts());
        let mut r = Resolver::new(&map);
        // The press alone is nothing.
        r.button(Input::KeyC, true, 1000.0);
        assert!(!r.level("reload") && !r.level("interact"));
        assert!(r.take_fired().is_empty());
        // Let go one millisecond before the hold's time: a tap. It is on from its release,
        // for one tick, and is no hold. Both act on the simulation, so the window hears of
        // neither: it reads their levels.
        r.button(Input::KeyC, false, 1199.0);
        assert!(r.level("reload"), "a tap is on from its release");
        assert!(!r.level("interact"), "and is no hold");
        assert!(r.take_fired().is_empty());
        r.ticked();
        assert!(!r.level("reload"), "a tap is one tick long");
        // Held past the hold's time and let go exactly at it: no tap. The hold is on from
        // its time and off on the release, which is nobody's tap.
        r.button(Input::KeyC, true, 2000.0);
        r.advance(2000.0 + 199.0);
        assert!(!r.level("reload") && !r.level("interact"));
        r.advance(2000.0 + 200.0);
        assert!(r.level("interact"), "the hold turns on at its time");
        assert!(!r.level("reload"));
        r.ticked();
        assert!(r.level("interact"), "held on, it stays on");
        r.button(Input::KeyC, false, 2200.0 + 200.0);
        assert!(!r.level("interact"), "let go: the hold is off");
        assert!(!r.level("reload"), "a press that lasted is no tap");
        // A press that lasts a tick past the hold's time is no tap either, whatever the
        // window asked in between (it ticks between the two).
        r.button(Input::KeyC, true, 3000.0);
        r.advance(3000.0 + 216.0);
        assert!(r.level("interact") && !r.level("reload"));
        r.ticked();
        r.button(Input::KeyC, false, 3300.0);
        assert!(!r.level("interact") && !r.level("reload"));
    }

    #[test]
    fn a_click_flips_on_its_release_and_a_hold_is_no_click() {
        // The default map: the right mouse button aims on a click and focuses on a hold.
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        // The press alone does nothing: the aim toggles on the release, never on the press.
        r.button(Input::MouseRight, true, 1000.0);
        assert!(!r.level("aim") && !r.level("focus"));
        // Let go within the hold's time: a click. The aim is toggled, nothing focused.
        r.button(Input::MouseRight, false, 1000.0 + HOLD_MS - 50.0);
        assert!(r.level("aim"), "a click toggles the aim on");
        assert!(!r.level("focus"), "a click is no hold");
        r.ticked();
        assert!(r.level("aim"), "latched: the button is up and it stays on");
        // Another click toggles it off.
        r.button(Input::MouseRight, true, 2000.0);
        assert!(r.level("aim"), "nothing on the press");
        r.button(Input::MouseRight, false, 2000.0 + 150.0);
        assert!(!r.level("aim"), "off again");
        assert!(!r.level("focus"));
        // Held past the hold's time: focus from then until the release, and the aim is never
        // toggled by it.
        r.button(Input::MouseRight, true, 3000.0);
        r.advance(3000.0 + HOLD_MS - 1.0);
        assert!(!r.level("focus"));
        r.advance(3000.0 + HOLD_MS);
        assert!(r.level("focus"), "on from the hold's time");
        assert!(!r.level("aim"), "a hold never toggles the aim");
        r.ticked();
        assert!(r.level("focus"), "held on, it stays on");
        assert!(
            r.take_fired() == ["focus"],
            "the window hears that focus turned on"
        );
        r.button(Input::MouseRight, false, 3000.0 + HOLD_MS + 250.0);
        assert!(!r.level("focus"), "let go: off");
        assert!(!r.level("aim"), "and the release of a hold is no click");
        // Aimed by a click, then a hold: the focus narrows the sight picture and the aim
        // stands.
        r.button(Input::MouseRight, true, 5000.0);
        r.button(Input::MouseRight, false, 5000.0 + 100.0);
        assert!(r.level("aim"));
        r.button(Input::MouseRight, true, 6000.0);
        r.advance(6000.0 + HOLD_MS);
        assert!(r.level("aim") && r.level("focus"));
        r.button(Input::MouseRight, false, 7000.0);
        assert!(r.level("aim") && !r.level("focus"));
        // The pad's left trigger aims while it is held, as ever; the mouse's latch is its own.
        assert!(r.level("aim"));
        r.unlatch("aim");
        assert!(
            !r.level("aim"),
            "off by hand: the next click turns it on again"
        );
        r.button(Input::PadLeftTrigger2, true, 8000.0);
        assert!(
            r.level("aim") && !r.level("focus"),
            "held: aimed, and no focus"
        );
        r.button(Input::PadLeftTrigger2, false, 8100.0);
        assert!(
            !r.level("aim"),
            "let go: not aimed (a plain press latches nothing)"
        );
        // A click turns it on again, a second click off, and letting go of everything clears a
        // click's latch.
        r.button(Input::MouseRight, true, 9000.0);
        r.button(Input::MouseRight, false, 9050.0);
        assert!(r.level("aim"));
        r.button(Input::MouseRight, true, 9200.0);
        r.button(Input::MouseRight, false, 9250.0);
        assert!(!r.level("aim"), "a second click turns it off");
        r.button(Input::MouseRight, true, 9300.0);
        r.button(Input::MouseRight, false, 9350.0);
        assert!(r.level("aim"));
        r.release_all();
        assert!(
            !r.level("aim"),
            "letting go of everything lets go of a click's latch"
        );
        // The pointer released while the button is down: the window lets it go, and that is
        // nobody's click.
        r.button(Input::MouseRight, true, 10000.0);
        r.release_mouse();
        assert!(
            !r.level("aim") && !r.level("focus"),
            "let go by the window: no click"
        );
        assert!(!r.is_held(Input::MouseRight));
        r.button(Input::MouseRight, true, 10100.0);
        r.button(Input::MouseRight, false, 10150.0);
        assert!(r.level("aim"), "a click after it: a click");
        assert!(!r.is_held(Input::PadLeftTrigger2));
        r.button(Input::PadLeftTrigger2, true, 10200.0);
        assert!(r.is_held(Input::PadLeftTrigger2));
        r.release_mouse();
        assert!(r.is_held(Input::PadLeftTrigger2), "the pad stays");
    }

    #[test]
    fn the_hold_s_time_is_the_file_s_and_layered_like_the_bindings() {
        // Nothing says it: the stated default, and a file with only a hold's time is a layer.
        let mut map = ActionMap::defaults();
        assert_eq!(map.hold_ms(), HOLD_MS);
        map.set_user(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 300}"#).unwrap());
        assert_eq!(map.hold_ms(), 300.0, "the user's layer alone says it");
        assert!(!map.user().is_empty(), "a file with only the time is kept");
        assert_eq!(map.user().len(), 0);
        // Written back as it was read, and read again.
        let text = map.user().to_text();
        assert!(text.contains("\"hold_ms\": 300.0"), "{text}");
        assert_eq!(Layer::parse(&text).unwrap(), *map.user());
        // A pack's file says it too; the user's wins; the last mode's is under the pack's.
        map.set_pack(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 400}"#).unwrap());
        assert_eq!(map.hold_ms(), 300.0);
        map.set_mode(
            "a",
            Some(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 500}"#).unwrap()),
        );
        assert_eq!(map.hold_ms(), 300.0);
        let mut below = ActionMap::defaults();
        below.set_mode(
            "a",
            Some(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 500}"#).unwrap()),
        );
        below.set_mode(
            "b",
            Some(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 600}"#).unwrap()),
        );
        assert_eq!(
            below.hold_ms(),
            600.0,
            "the last mode installed that says it"
        );
        below.set_pack(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 400}"#).unwrap());
        assert_eq!(below.hold_ms(), 400.0, "a pack's is over a mode's");
        // Resetting everything forgets it with the user's bindings; one action's reset
        // leaves it.
        assert!(map.reset(Some("aim")).unwrap().is_empty());
        assert_eq!(map.hold_ms(), 300.0);
        assert!(map.reset(None).unwrap().is_empty());
        assert_eq!(map.hold_ms(), 400.0, "the pack's again");
        assert!(map.user().is_empty());
        // What is broken names the key and adds nothing.
        for (file, said) in [
            (
                r#"{"gamecraft_controls": 1, "hold_ms": 0}"#,
                "`hold_ms` is 0, not a number of milliseconds above 0",
            ),
            (
                r#"{"gamecraft_controls": 1, "hold_ms": 99999}"#,
                "`hold_ms` is 99999, not a number of milliseconds above 0",
            ),
            (
                r#"{"gamecraft_controls": 1, "hold_ms": "200"}"#,
                "`hold_ms` is a number of milliseconds above 0 and at most 5000, which has a string",
            ),
        ] {
            let Err(why) = Layer::parse(file) else {
                panic!("{file} was taken");
            };
            assert!(why.contains(said), "{file}: {why}");
        }
        // Left out as null: no time, and the bindings are read.
        let layer = Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": null}"#).unwrap();
        assert!(layer.is_empty() && layer.hold_ms().is_none());
        // The resolver holds the time of its map: a hold of 300 ms turns on at 300, and a
        // press let go at 250 ms is a click still.
        let mut map = ActionMap::defaults();
        map.set_user(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 300}"#).unwrap());
        let mut r = Resolver::new(&map);
        r.button(Input::MouseRight, true, 0.0);
        r.advance(299.0);
        assert!(!r.level("focus"), "not yet: the hold is 300 ms now");
        r.button(Input::MouseRight, false, 299.0);
        assert!(
            r.level("aim") && !r.level("focus"),
            "let go at 299 ms: a click"
        );
        r.unlatch("aim");
        r.button(Input::MouseRight, true, 1000.0);
        r.button(Input::MouseRight, false, 1250.0);
        assert!(r.level("aim"), "250 ms is a click when the hold is 300 ms");
        r.unlatch("aim");
        r.button(Input::MouseRight, true, 2000.0);
        r.advance(2300.0);
        assert!(r.level("focus"), "on at 300 ms");
        r.button(Input::MouseRight, false, 2300.0);
        assert!(
            !r.level("focus") && !r.level("aim"),
            "at the hold's time it is a hold: no click"
        );
        // The map moves while the button is held: the release of a press from before is no
        // click, and what is pressed after holds for the new time.
        r.button(Input::MouseRight, true, 3000.0);
        map.set_user(Layer::parse(r#"{"gamecraft_controls": 1, "hold_ms": 100}"#).unwrap());
        r.rebind(&map);
        r.button(Input::MouseRight, false, 3050.0);
        assert!(
            !r.level("aim") && !r.level("focus"),
            "a press from before the map moved lets go as no click"
        );
        r.button(Input::MouseRight, true, 4000.0);
        r.advance(4100.0);
        assert!(r.level("focus"), "on at 100 ms now");
    }

    #[test]
    fn a_click_and_a_hold_share_a_button_but_a_press_beside_them_is_a_conflict() {
        // The defaults: aim on a click and focus on a hold of the right mouse button, which
        // is how one button does two things: not a conflict.
        let map = ActionMap::defaults();
        assert!(map.conflicts().is_empty(), "{:?}", map.conflicts());
        // A third action on a plain press of the same button, which the player shares with
        // them, acts with each: the conflict names all three, as two plain bindings of other
        // actions would.
        let map = user(
            r#"{"gamecraft_controls": 1, "bindings": {
                "reload": [{"input": "MouseRight", "shared": true}]}}"#,
        );
        let conflicts = map.conflicts();
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        assert_eq!(
            (conflicts[0].input, conflicts[0].modifiers),
            (Input::MouseRight, Modifiers::NONE)
        );
        let ids: Vec<String> = conflicts[0]
            .actions
            .iter()
            .map(|(id, _)| id.clone())
            .collect();
        assert_eq!(ids, ["aim", "focus", "reload"]);
        // Two clicks, or two holds, of other actions on one key are a conflict; a click and a
        // hold are not, whichever actions they are on.
        let mut map = ActionMap::defaults();
        map.set_user(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "bindings": {
                    "crouch": [{"input": "KeyC", "trigger": "click"}],
                    "prone": [{"input": "KeyC", "trigger": "hold"}],
                    "reload": [{"input": "KeyX", "trigger": "click"}],
                    "interact": [{"input": "KeyX", "trigger": "click"}],
                    "run": [{"input": "KeyZ", "trigger": "hold"}],
                    "jump": [{"input": "KeyZ", "trigger": "hold"}]}}"#,
            )
            .unwrap(),
        );
        let conflicts: Vec<(Input, Vec<String>)> = map
            .conflicts()
            .into_iter()
            .map(|c| {
                (
                    c.input,
                    c.actions
                        .iter()
                        .map(|(id, _)| id.clone())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let names = |a: &str, b: &str| vec![a.to_string(), b.to_string()];
        assert_eq!(
            conflicts,
            [
                (Input::KeyX, names("reload", "interact")),
                (Input::KeyZ, names("run", "jump"))
            ]
        );
        // A click and a hold on one action are two bindings of one action, as ever.
        let mut map = ActionMap::defaults();
        map.set_user(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "bindings": {"interact": [
                    {"input": "KeyE", "trigger": "click"}, {"input": "KeyE", "trigger": "hold"}]}}"#,
            )
            .unwrap(),
        );
        assert!(map.conflicts().is_empty(), "{:?}", map.conflicts());
    }

    #[test]
    fn a_mode_s_own_keys_are_no_clash_to_a_person_and_a_pack_s_key_on_one_is() {
        // In a driver's seat W is the engine and walks nowhere, S brakes and reverses: listed
        // as conflicts, marked beside no key.
        let mut map = ActionMap::defaults();
        install_driving(&mut map, true);
        assert!(!map.conflicts().is_empty());
        assert!(map.clashes().is_empty(), "{:?}", map.clashes());
        // The player's own key on one of the mode's is a clash, seen from both.
        map.set_user(
            Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"reload": ["KeyG"]}}"#).unwrap(),
        );
        let at = |id: &str| (id.to_string(), Input::KeyG, Modifiers::NONE);
        let clashes = map.clashes();
        assert_eq!(clashes.len(), 2, "{clashes:?}");
        assert_eq!(clashes[&at("reload")], ["diff_lock"]);
        assert_eq!(clashes[&at("diff_lock")], ["reload"]);
    }

    #[test]
    fn a_double_tap_toggles_within_its_window() {
        // The default map: Alt double-tapped is free look too.
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::AltLeft, true, 0.0);
        r.button(Input::AltLeft, false, 50.0);
        // Within 300 ms of the first press: latched on (the hold never completed).
        r.button(Input::AltLeft, true, 250.0);
        assert!(r.level("free_look"));
        r.button(Input::AltLeft, false, 300.0);
        r.ticked();
        assert!(
            r.level("free_look"),
            "latched: the key is up and it stays on"
        );
        // A press long after is a first tap: nothing changes, and so is one that follows
        // after more than the window.
        r.button(Input::AltLeft, true, 1000.0);
        r.button(Input::AltLeft, false, 1050.0);
        assert!(r.level("free_look"));
        r.button(Input::AltLeft, true, 1000.0 + DOUBLE_TAP_MS + 20.0);
        assert!(r.level("free_look"));
        r.button(Input::AltLeft, false, 1400.0);
        // A quick pair flips it off; the other Alt key is its own latch.
        r.button(Input::AltLeft, true, 3000.0);
        r.button(Input::AltLeft, false, 3050.0);
        r.button(Input::AltLeft, true, 3200.0);
        assert!(!r.level("free_look"));
        r.button(Input::AltRight, true, 5000.0);
        r.button(Input::AltRight, false, 5050.0);
        r.button(Input::AltRight, true, 5200.0);
        assert!(r.level("free_look"));
    }

    #[test]
    fn a_toggle_flips_on_each_press() {
        let map = user(
            r#"{"gamecraft_controls": 1, "bindings": {"crouch": [{"input": "KeyC", "trigger": "toggle"}]}}"#,
        );
        let mut r = Resolver::new(&map);
        r.button(Input::KeyC, true, 0.0);
        assert!(r.level("crouch"));
        r.button(Input::KeyC, false, 100.0);
        r.ticked();
        assert!(r.level("crouch"), "still crouched after the key is let go");
        r.button(Input::KeyC, true, 200.0);
        assert!(!r.level("crouch"));
        r.button(Input::KeyC, false, 300.0);
        r.button(Input::KeyC, true, 400.0);
        assert!(r.level("crouch"));
    }

    #[test]
    fn a_long_press_fires_once_after_half_a_second() {
        let map = user(
            r#"{"gamecraft_controls": 1, "bindings": {"interact": [{"input": "KeyE", "trigger": "long_press"}]}}"#,
        );
        let mut r = Resolver::new(&map);
        r.button(Input::KeyE, true, 0.0);
        assert!(!r.level("interact"));
        r.advance(LONG_PRESS_MS - 1.0);
        assert!(!r.level("interact"));
        r.advance(LONG_PRESS_MS);
        assert!(r.level("interact"), "one tick of interact");
        r.ticked();
        assert!(!r.level("interact"), "held on, it does not repeat");
        r.advance(2000.0);
        assert!(!r.level("interact"));
        r.button(Input::KeyE, false, 2100.0);
        r.button(Input::KeyE, true, 2200.0);
        r.advance(2200.0 + LONG_PRESS_MS);
        assert!(r.level("interact"), "pressed again: it fires again");
    }

    #[test]
    fn a_release_binding_fires_when_let_go() {
        let map = user(
            r#"{"gamecraft_controls": 1, "bindings": {"restart": [{"input": "F6", "trigger": "release"}]}}"#,
        );
        let mut r = Resolver::new(&map);
        r.button(Input::F6, true, 0.0);
        assert!(r.take_fired().is_empty());
        r.button(Input::F6, false, 900.0);
        assert_eq!(r.take_fired(), ["restart"]);
        // A window action fires on its edge only: held, it does not repeat.
        r.button(Input::F6, true, 1000.0);
        assert!(r.take_fired().is_empty());
    }

    #[test]
    fn a_tap_shorter_than_a_tick_still_reaches_one() {
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::Space, true, 0.0);
        r.button(Input::Space, false, 2.0);
        assert!(r.level("jump"));
        r.ticked();
        assert!(!r.level("jump"));
        // A key on a held axis does not: a tap shorter than a tick moves nothing, as ever.
        r.button(Input::KeyW, true, 10.0);
        r.button(Input::KeyW, false, 12.0);
        assert_eq!(r.axis("move_forward"), 0.0);
        r.button(Input::KeyW, true, 20.0);
        assert!(close(r.axis("move_forward"), 1.0));
        r.button(Input::KeyW, false, 22.0);
        assert_eq!(r.axis("move_forward"), 0.0);
    }

    #[test]
    fn a_button_heard_of_late_is_measured_by_the_shortest_it_can_have_been() {
        let map = ActionMap::defaults();
        // Down at some moment between 0 and 140 ms, up between 140 and 280: a click.
        let mut r = Resolver::new(&map);
        r.button_seen(Input::MouseRight, true, Seen::between(0.0, 140.0));
        r.advance(280.0);
        assert!(!r.level("focus"), "held for 140 ms at the least");
        r.button_seen(Input::MouseRight, false, Seen::between(280.0, 420.0));
        assert!(r.level("aim"), "a click");
        // Down and up between the same two frames: a click too.
        r.button_seen(Input::MouseRight, true, Seen::between(420.0, 900.0));
        r.button_seen(Input::MouseRight, false, Seen::between(420.0, 900.0));
        assert!(!r.level("aim"), "a second click");
        // A hold that ended before the time moved on still fired, and is no click.
        let _ = r.take_fired();
        r.button(Input::MouseRight, true, 1000.0);
        r.button(Input::MouseRight, false, 1000.0 + HOLD_MS);
        assert_eq!(r.take_fired(), ["focus"]);
        assert!(!r.level("aim") && !r.level("focus"));
        // Times that are none count as the caller's moment, and the end never comes first.
        assert_eq!(Seen::between(f64::NAN, -5.0), Seen::at(0.0));
        assert_eq!(Seen::between(9.0, 3.0), Seen::at(9.0));
        assert_eq!(Seen::handed_over(140.0, Some(20.0)), Seen::at(120.0));
        assert_eq!(Seen::handed_over(140.0, Some(500.0)), Seen::at(0.0));
        for age in [None, Some(f64::NAN), Some(-1.0)] {
            assert_eq!(Seen::handed_over(140.0, age), Seen::between(0.0, 140.0));
        }
    }

    #[test]
    fn fire_follows_the_key_at_once_and_jump_keeps_a_tap() {
        // Today's behaviour, unchanged: a tap of jump reaches a tick, fire is what is held.
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::MouseLeft, true, 0.0);
        r.button(Input::MouseLeft, false, 2.0);
        assert!(!r.level("fire"));
        r.button(Input::ShiftLeft, true, 3.0);
        r.button(Input::ShiftLeft, false, 4.0);
        assert!(!r.level("run"));
        r.button(Input::Space, true, 5.0);
        r.button(Input::Space, false, 6.0);
        assert!(r.level("jump"));
        r.ticked();
        assert!(!r.level("jump"));
    }

    #[test]
    fn the_last_device_used_owns_the_walking_axes() {
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::KeyW, true, 0.0);
        assert!(close(r.axis("move_forward"), 1.0));
        // The stick moved off centre: it owns both walking axes.
        r.stick(Input::PadLeftStickX, 1.0, 10.0);
        assert_eq!(r.axis("move_forward"), 0.0);
        assert!(close(r.axis("move_right"), 1.0));
        // A walking key pressed takes them back.
        r.button(Input::KeyS, true, 20.0);
        assert_eq!(r.axis("move_forward"), 0.0);
        r.button(Input::KeyS, false, 30.0);
        r.button(Input::KeyW, false, 40.0);
        r.button(Input::KeyW, true, 50.0);
        assert!(close(r.axis("move_forward"), 1.0) && r.axis("move_right") == 0.0);
        // The stick at rest does not take them from a held key.
        r.stick(Input::PadLeftStickX, 0.0, 60.0);
        assert!(close(r.axis("move_forward"), 1.0));
        // Moved again it owns them again, both axes at once.
        r.stick(Input::PadLeftStickY, -1.0, 70.0);
        assert!(close(r.axis("move_forward"), -1.0));
        assert_eq!(r.axis("move_right"), 0.0);
        // A key pressed while the stick owns takes them back, with every key that is held.
        r.button(Input::KeyD, true, 80.0);
        assert!(close(r.axis("move_forward"), 1.0) && close(r.axis("move_right"), 1.0));
        // Not a number from the stick counts as rest.
        r.stick(Input::PadLeftStickY, f64::NAN, 90.0);
        r.button(Input::KeyD, false, 95.0);
        assert!(close(r.axis("move_right"), 0.0));
    }

    #[test]
    fn a_shared_key_is_a_conflict_that_is_reported_and_both_act() {
        let mut map = ActionMap::defaults();
        // E interacts by default: leaning right on E as well is the user's choice, and is
        // reported.
        let change = map
            .bind("lean_right", Binding::press(Input::KeyE).sharing(), false)
            .unwrap();
        assert!(change.changed && change.took_from.is_empty());
        assert_eq!(change.conflicts.len(), 1);
        let conflict = &change.conflicts[0];
        assert_eq!(conflict.input, Input::KeyE);
        assert_eq!(
            conflict.actions,
            [
                ("lean_right".to_string(), Source::User),
                ("interact".to_string(), Source::Default)
            ]
        );
        // Both are still bound: neither overwrote the other, and both act.
        assert_eq!(map.conflicts(), change.conflicts);
        let mut r = Resolver::new(&map);
        r.button(Input::KeyE, true, 0.0);
        assert!(r.level("interact") && r.level("lean_right"));
        // Resolving it: interact moves to F, as its only binding.
        let change = map
            .bind("interact", Binding::press(Input::KeyF), true)
            .unwrap();
        assert!(change.conflicts.is_empty());
        assert!(map.conflicts().is_empty());
        assert_eq!(
            map.bindings("interact"),
            Some((&[Binding::press(Input::KeyF)][..], Source::User))
        );
    }

    /// A map as a game and its player leave it: the pack cycles the stance with C, and the
    /// player's own file is `user`.
    fn cycled_with_c(user: &str) -> ActionMap {
        let mut map = ActionMap::defaults();
        let pack = r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["KeyC", "KeyJ"]}}"#;
        map.set_pack(Layer::parse(pack).unwrap());
        map.set_user(Layer::parse(user).unwrap());
        map
    }

    /// What a press of C turns on, of the crouch and the cycle.
    fn on_c(map: &ActionMap) -> Vec<&'static str> {
        let mut r = Resolver::new(map);
        r.button(Input::KeyC, true, 0.0);
        r.button(Input::KeyC, false, 80.0);
        let on = |id: &&str| r.level(id);
        ["crouch", "stance_cycle"].into_iter().filter(on).collect()
    }

    /// The case of the play test: the pack's stance cycle and the player's crouch on C.
    #[test]
    fn a_key_does_what_the_player_chose_and_the_pack_s_binding_of_it_gives_way() {
        let player = r#"{"gamecraft_controls": 1, "bindings": {"crouch": ["KeyC"]}}"#;
        let mut map = cycled_with_c(player);
        assert_eq!(on_c(&map), ["crouch"]);
        assert!(map.conflicts().is_empty() && map.clashes().is_empty());
        // The list says so, and the cycle keeps its other key.
        let row = |map: &ActionMap, id: &str| {
            let of_id = |l: &Listed| l.action.id == id;
            map.listed().into_iter().find(of_id).unwrap().to_json()
        };
        let cycle = row(&map, "stance_cycle");
        assert_eq!(
            cycle["gave_way"],
            serde_json::json!([{"input": "KeyC", "to": ["crouch"]}])
        );
        assert_eq!(cycle["bindings"][0]["input"], "KeyJ");
        assert_eq!(map.live_bindings("stance_cycle").len(), 1);
        // Nothing was written over: without the player's choice the key is the pack's again.
        map.reset(Some("crouch")).unwrap();
        assert_eq!(on_c(&map), ["stance_cycle"]);
        // Bound by a command it is the same, and the answer says what lost the key.
        let c = Binding::press(Input::KeyC);
        let change = map.bind("crouch", c, true).unwrap();
        assert_eq!(change.took_from, ["stance_cycle"]);
        assert_eq!(on_c(&map), ["crouch"]);
        // Kept with both: they fight, as was asked, and it is reported. The file says it.
        let change = map.bind("crouch", c.sharing(), true).unwrap();
        assert!(change.changed && change.took_from.is_empty());
        assert_eq!(change.conflicts.len(), 1);
        assert_eq!(on_c(&map), ["crouch", "stance_cycle"]);
        let again = cycled_with_c(&map.user().to_text());
        assert_eq!(again.user(), map.user());
        assert_eq!(on_c(&again), ["crouch", "stance_cycle"]);
    }

    /// Picks `input` for `action` as the controls list does: the short form, naming no
    /// trigger and no scale, so the action's way and side are kept.
    fn pick(map: &mut ActionMap, action: &str, input: Input) -> Change {
        let written = serde_json::json!(input.name());
        map.pick(action, Binding::press(input), &written).unwrap()
    }

    /// `(pad_hands, side, had)`: whether the axis `action` has an input on the pad's hands and
    /// on the desk's (the keyboard and the mouse), for each side (+, -). An input that gives
    /// both sides (a stick, the mouse's motion) counts for both.
    fn sides_on(map: &ActionMap, action: &str) -> Vec<(bool, f64, bool)> {
        let list = map.bindings_of(action).0;
        let pad = Input::PadNorth;
        [true, false]
            .into_iter()
            .flat_map(|hands| {
                let on = |side: f64| {
                    list.iter().any(|b| {
                        b.input.same_hands(pad) == hands
                            && (matches!(b.input.kind(), InputKind::Stick | InputKind::Motion)
                                || b.scale * side > 0.0)
                    })
                };
                [(hands, 1.0, on(1.0)), (hands, -1.0, on(-1.0))]
            })
            .collect()
    }

    /// [`pick`] that may be refused (the wheel for a held axis is).
    fn pick_fallible(map: &mut ActionMap, action: &str, input: Input) -> Result<Change, String> {
        let written = serde_json::json!(input.name());
        map.pick(action, Binding::press(input), &written)
    }

    /// The bindings of `action` as the map lists them: each input with the way it acts.
    fn ways(map: &ActionMap, action: &str) -> Vec<(Input, Trigger)> {
        map.bindings(action).map_or_else(Vec::new, |(list, _)| {
            list.iter().map(|b| (b.input, b.trigger)).collect()
        })
    }

    /// A pack's controls as Courier's: the crouch is a toggle on C and on the pad's north button.
    fn crouch_toggles() -> ActionMap {
        let mut map = ActionMap::defaults();
        map.set_pack(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "bindings": {"crouch": [
                    {"input": "KeyC", "trigger": "toggle"},
                    {"input": "PadNorth", "trigger": "toggle"}]}}"#,
            )
            .unwrap(),
        );
        map
    }

    /// **The pick changes the key, never the trigger** (2026-12-27). A key picked for an
    /// action keeps the way the action had: Courier's crouch toggles still on the key picked
    /// for it and on the pad's button picked for it; where the mouse and the pad differ (`aim`:
    /// a click there, a press here) a pick keeps the way of its own device; a key picked for a
    /// device the action had none on keeps the first way it had; an action bound to nothing
    /// keeps nothing. **And a key picked for one device leaves the other alone**: the pick is
    /// the action's only key on its own hands, and every binding of the other hands stands.
    #[test]
    fn a_pick_changes_the_key_never_the_trigger() {
        let mut map = crouch_toggles();
        // The pack's order stands: the picked key takes the place of the one it replaces.
        pick(&mut map, "crouch", Input::KeyV);
        assert_eq!(
            ways(&map, "crouch"),
            [
                (Input::KeyV, Trigger::Toggle),
                (Input::PadNorth, Trigger::Toggle)
            ]
        );
        // A pick over a pick keeps the way, and the keyboard's key: the pad's Mode button
        // takes the pad's north button's place. Before 2026-12-27 KeyV went here.
        pick(&mut map, "crouch", Input::PadSouth);
        assert_eq!(
            ways(&map, "crouch"),
            [
                (Input::KeyV, Trigger::Toggle),
                (Input::PadSouth, Trigger::Toggle)
            ]
        );
        // The pad's way, and the mouse's own. The mouse and the keyboard are one pair of
        // hands, so the mouse's click takes the mouse button's place and the pad's key
        // stands; a pad's button takes the pad's place and the mouse's click stands.
        pick(&mut map, "aim", Input::PadNorth);
        assert_eq!(
            ways(&map, "aim"),
            [
                (Input::MouseRight, Trigger::Click),
                (Input::PadNorth, Trigger::Press)
            ]
        );
        map.reset(Some("aim")).unwrap();
        pick(&mut map, "aim", Input::MouseMiddle);
        assert_eq!(
            ways(&map, "aim"),
            [
                (Input::MouseMiddle, Trigger::Click),
                (Input::PadLeftTrigger2, Trigger::Press)
            ]
        );
        // A key picked for a device the action had none on keeps the first way it had, and
        // takes the place of the first binding of its hands (the mouse is the keyboard's).
        map.reset(Some("aim")).unwrap();
        pick(&mut map, "aim", Input::F4);
        assert_eq!(
            ways(&map, "aim"),
            [
                (Input::F4, Trigger::Click),
                (Input::PadLeftTrigger2, Trigger::Press)
            ]
        );
        // Bound to nothing: nothing to keep.
        pick(&mut map, "prone", Input::KeyG);
        assert_eq!(ways(&map, "prone"), [(Input::KeyG, Trigger::Press)]);
        // The key the action has already, picked, on an action of one binding: the list is
        // the layer's again, and nothing changed.
        let change = pick(&mut map, "flashlight", Input::KeyL);
        assert!(!change.changed, "{change:?}");
        assert_eq!(change.source, Source::Default);
        // The key the action has already, picked, on an action of two devices: the list is
        // the pack's again, to the letter and in its order, and nothing is the player's: the
        // picked key takes its own place, so no choice of the player's remains.
        map.reset(Some("crouch")).unwrap();
        let change = pick(&mut map, "crouch", Input::KeyC);
        assert!(!change.changed, "{change:?}");
        assert_eq!(change.source, Source::Pack);
        assert_eq!(
            ways(&map, "crouch"),
            [
                (Input::KeyC, Trigger::Toggle),
                (Input::PadNorth, Trigger::Toggle)
            ]
        );
        // A reset gives the pack's ways.
        map.reset(Some("crouch")).unwrap();
        assert_eq!(
            ways(&map, "crouch"),
            [
                (Input::KeyC, Trigger::Toggle),
                (Input::PadNorth, Trigger::Toggle)
            ]
        );
        // An axis: a key picked takes the side the action's first key on its hands had (W is
        // +1), in its place, and the other side keeps its key: W picked away leaves S. The
        // pad's stick stands.
        pick(&mut map, "move_forward", Input::KeyT);
        assert_eq!(
            map.bindings_of("move_forward").0,
            [
                Binding::scaled(Input::KeyT, 1.0),
                Binding::scaled(Input::KeyS, -1.0),
                Binding::scaled(Input::PadLeftStickY, 1.0)
            ]
        );
        // Two keys on one device: both are that device's, and the pick takes both, in the
        // first one's place.
        pick(&mut map, "interact", Input::KeyG);
        assert_eq!(
            map.bindings_of("interact").0,
            [Binding::press(Input::KeyG), Binding::press(Input::PadWest)]
        );
        // Then a pad's button picked for it: the keyboard's key stands to the letter (the
        // keys the pick before took do not come back: a reset gives them).
        pick(&mut map, "interact", Input::PadMode);
        assert_eq!(
            map.bindings_of("interact").0,
            [Binding::press(Input::KeyG), Binding::press(Input::PadMode)]
        );
    }

    /// A trigger or a scale the picked binding **names** wins; one it does not name is kept from
    /// the action. So `{"input": "KeyV", "trigger": "press"}` picked on a toggle gives a press,
    /// and `{"input": "KeyG", "scale": -1}` picked for walking is the backward key (it takes S's
    /// place and leaves W). Before the repair the pick overwrote both with the action's own.
    #[test]
    fn a_pick_that_names_a_trigger_or_a_scale_gets_it() {
        let mut map = crouch_toggles();
        let written = serde_json::json!({"input": "KeyV", "trigger": "press"});
        let binding = Binding::parse("crouch", Kind::Button, &written).unwrap();
        map.pick("crouch", binding, &written).unwrap();
        assert_eq!(
            ways(&map, "crouch"),
            [
                (Input::KeyV, Trigger::Press),
                (Input::PadNorth, Trigger::Toggle)
            ]
        );
        // A named `toggle` too, on an action that was a press.
        map.reset(Some("crouch")).unwrap();
        let written = serde_json::json!({"input": "KeyL", "trigger": "toggle"});
        let binding = Binding::parse("flashlight", Kind::Button, &written).unwrap();
        map.pick("flashlight", binding, &written).unwrap();
        assert_eq!(ways(&map, "flashlight"), [(Input::KeyL, Trigger::Toggle)]);
        // A named scale: G picked for walking, as the backward key. W stands, S gives way.
        let written = serde_json::json!({"input": "KeyG", "scale": -1});
        let binding = Binding::parse("move_forward", Kind::Axis, &written).unwrap();
        map.pick("move_forward", binding, &written).unwrap();
        assert_eq!(
            map.bindings_of("move_forward").0,
            [
                Binding::scaled(Input::KeyW, 1.0),
                Binding::scaled(Input::KeyG, -1.0),
                Binding::scaled(Input::PadLeftStickY, 1.0)
            ]
        );
    }

    /// A key of the axis's own other side, picked, swaps the two: S picked for walking forward
    /// becomes +1 and W becomes -1, so the character walks, backward with W and forward with S.
    /// Before the repair S was +1 and S -1 stood too, and the character did not walk at all.
    /// The same for the wheel's two notches of the pace.
    #[test]
    fn a_key_of_the_other_side_picked_swaps_the_two_and_the_character_walks() {
        let mut map = ActionMap::defaults();
        pick(&mut map, "move_forward", Input::KeyS);
        // The picked key keeps its own place in the row (it was the second key), and W, turned
        // to backward, keeps its: the row reads W, S still, and the character walks with S.
        assert_eq!(
            map.bindings_of("move_forward").0,
            [
                Binding::scaled(Input::KeyW, -1.0),
                Binding::scaled(Input::KeyS, 1.0),
                Binding::scaled(Input::PadLeftStickY, 1.0)
            ]
        );
        // Through the resolver: S held walks forward, W held walks backward.
        let mut r = Resolver::new(&map);
        r.button(Input::KeyS, true, 0.0);
        assert!(close(r.axis("move_forward"), 1.0));
        r.button(Input::KeyS, false, 1.0);
        r.button(Input::KeyW, true, 2.0);
        assert!(close(r.axis("move_forward"), -1.0));
        r.button(Input::KeyW, false, 3.0);
        assert!(close(r.axis("move_forward"), 0.0));
        // Both held: they cancel, as W and S did.
        r.button(Input::KeyW, true, 4.0);
        r.button(Input::KeyS, true, 4.0);
        assert!(close(r.axis("move_forward"), 0.0));
        // The wheel's two notches: the down notch picked for the pace becomes the up one, in
        // its own place, and the up notch becomes the down one.
        pick(&mut map, "pace_adjust", Input::WheelDown);
        assert_eq!(
            map.bindings_of("pace_adjust").0,
            [
                Binding::scaled(Input::WheelUp, -1.0),
                Binding::scaled(Input::WheelDown, 1.0)
            ]
        );
        // Swapping back: W picked again takes forward, S backward.
        pick(&mut map, "move_forward", Input::KeyW);
        assert_eq!(
            map.bindings_of("move_forward").0,
            [
                Binding::scaled(Input::KeyW, 1.0),
                Binding::scaled(Input::KeyS, -1.0),
                Binding::scaled(Input::PadLeftStickY, 1.0)
            ]
        );
    }

    /// An input that gives both sides of an axis at once, a stick or the mouse's motion, is never
    /// replaced by a key or a button, which gives one side. A pad button picked for walking is
    /// added beside the left stick, and the stick stands: backward on the pad stays. A key
    /// picked for the look is added beside the mouse's motion, and the player can still turn.
    /// Before the repair the stick went (its scale is +1, "of that side"), and the motion too.
    #[test]
    fn a_key_picked_for_an_axis_leaves_the_stick_and_the_motion_stand() {
        let mut map = ActionMap::defaults();
        pick(&mut map, "move_forward", Input::PadMode);
        assert_eq!(
            map.bindings_of("move_forward").0,
            [
                Binding::scaled(Input::KeyW, 1.0),
                Binding::scaled(Input::KeyS, -1.0),
                Binding::scaled(Input::PadLeftStickY, 1.0),
                Binding::scaled(Input::PadMode, 1.0)
            ]
        );
        // Through the resolver: the stick still walks both ways.
        let mut r = Resolver::new(&map);
        r.stick(Input::PadLeftStickY, -1.0, 0.0);
        assert!(close(r.axis("move_forward"), -1.0));
        r.stick(Input::PadLeftStickY, 1.0, 1.0);
        assert!(close(r.axis("move_forward"), 1.0));
        r.stick(Input::PadLeftStickY, 0.0, 2.0);
        // The look: a key beside the mouse's motion.
        pick(&mut map, "look_x", Input::KeyQ);
        assert_eq!(
            map.bindings_of("look_x").0,
            [
                Binding::scaled(Input::MouseX, 1.0),
                Binding::scaled(Input::PadRightStickX, 1.0),
                Binding::scaled(Input::KeyQ, 1.0)
            ]
        );
        // A stick picked for an axis does replace the stick of its hands.
        // An axis input picked for an axis does replace the one of its hands: a pack that walks
        // with the left stick, picked the right stick, walks with the right one and the left
        // gives way.
        let mut pack = ActionMap::defaults();
        pack.set_pack(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "bindings": {"move_right": [
                    {"input": "KeyD", "scale": 1}, {"input": "KeyA", "scale": -1},
                    {"input": "PadLeftStickX", "scale": 1}]}}"#,
            )
            .unwrap(),
        );
        pick(&mut pack, "move_right", Input::PadRightStickX);
        assert_eq!(
            pack.bindings_of("move_right").0,
            [
                Binding::scaled(Input::KeyD, 1.0),
                Binding::scaled(Input::KeyA, -1.0),
                Binding::scaled(Input::PadRightStickX, 1.0)
            ]
        );
        // The defaults' walking aside, the right stick picked for it: the left stick (the
        // defaults' sideways stick) gives way, it is the stick of its hands; the keys stand.
        pick(&mut map, "move_right", Input::PadRightStickX);
        assert_eq!(
            map.bindings_of("move_right").0,
            [
                Binding::scaled(Input::KeyD, 1.0),
                Binding::scaled(Input::KeyA, -1.0),
                Binding::scaled(Input::PadRightStickX, 1.0)
            ]
        );
    }

    /// **After any pick, every side an axis had before has an input on the same hands**: the
    /// invariant of a pick, over every action and a set of keys that includes the action's
    /// own, for both the keyboard-and-mouse and the pad. Before the repair a key of the other
    /// side picked left a side without a key, and a button picked took the stick away.
    #[test]
    fn after_any_pick_every_side_an_axis_had_still_has_a_key_on_its_hands() {
        const KEYS: [Input; 14] = [
            Input::KeyW,
            Input::KeyS,
            Input::KeyA,
            Input::KeyD,
            Input::KeyQ,
            Input::KeyT,
            Input::KeyG,
            Input::WheelUp,
            Input::WheelDown,
            Input::MouseMiddle,
            Input::PadMode,
            Input::PadNorth,
            Input::PadLeftStickY,
            Input::MouseX,
        ];
        let mut faults = Vec::new();
        for action in ActionMap::defaults().listed() {
            if !matches!(action.action.kind, Kind::Axis | Kind::Relative) {
                continue;
            }
            let id = action.action.id.to_string();
            for key in KEYS {
                let mut map = ActionMap::defaults();
                let sides = sides_on(&map, &id);
                let Ok(_) = pick_fallible(&mut map, &id, key) else {
                    continue;
                };
                let now = sides_on(&map, &id);
                for (hands, side, had) in &sides {
                    if *had && !now.contains(&(*hands, *side, true)) {
                        let whose = if *hands { "the pad" } else { "the desk" };
                        faults.push(format!(
                            "{id}: {key:?} picked took its {side:+} side off {whose}"
                        ));
                    }
                }
            }
        }
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    /// What a person or a pack writes out in full still wins: `bind` takes a binding as it is
    /// written, a named `press` included, and one added that names no trigger is a plain press.
    #[test]
    fn what_names_a_trigger_gets_it_and_a_binding_added_is_a_press() {
        let mut map = crouch_toggles();
        map.bind("crouch", Binding::press(Input::KeyC), true)
            .unwrap();
        assert_eq!(ways(&map, "crouch"), [(Input::KeyC, Trigger::Press)]);
        map.reset(Some("crouch")).unwrap();
        let added = Binding::parse("crouch", Kind::Button, &serde_json::json!("KeyV")).unwrap();
        map.bind("crouch", added, false).unwrap();
        assert_eq!(
            ways(&map, "crouch"),
            [
                (Input::KeyC, Trigger::Toggle),
                (Input::PadNorth, Trigger::Toggle),
                (Input::KeyV, Trigger::Press)
            ]
        );
    }

    /// What a notch of the wheel does through the resolver, by trigger. A notch is a press and
    /// a release at one instant: a `press` is on for a tick, a `release` and a `tap` fire once,
    /// a `click` and a `toggle` flip a latch on every notch and a `double_tap` on the second
    /// notch within its time, and a `hold` and a `long_press` never act, for they need the key
    /// to stay down.
    #[test]
    fn what_a_notch_of_the_wheel_does_by_trigger() {
        let mut table = Vec::new();
        for trigger in Trigger::ALL {
            let mut map = ActionMap::defaults();
            map.bind("reload", Binding::trigger(Input::WheelUp, *trigger), true)
                .unwrap();
            let mut r = Resolver::new(&map);
            r.wheel(Input::WheelUp, 10.0);
            let first = r.level("reload");
            r.ticked();
            let after_tick = r.level("reload");
            // The second notch within the time of a double tap.
            r.wheel(Input::WheelUp, 200.0);
            let second = r.level("reload");
            r.ticked();
            // Long after: a hold or a long press that was due would be on or have fired.
            r.advance(1000.0);
            let late = r.level("reload");
            table.push((trigger.name(), [first, after_tick, second, late]));
        }
        for (name, levels) in &table {
            println!(
                "| `{name}` | {} |",
                levels
                    .iter()
                    .map(|on| if *on { "on" } else { "off" })
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        }
        let shown = |trigger: Trigger| {
            table
                .iter()
                .find(|(name, _)| *name == trigger.name())
                .map_or([false; 4], |(_, levels)| *levels)
        };
        assert_eq!(shown(Trigger::Press), [true, false, true, false]);
        assert_eq!(shown(Trigger::Release), [true, false, true, false]);
        assert_eq!(shown(Trigger::Tap), [true, false, true, false]);
        assert_eq!(shown(Trigger::Click), [true, true, false, false]);
        assert_eq!(shown(Trigger::Toggle), [true, true, false, false]);
        assert_eq!(shown(Trigger::DoubleTap), [false, false, true, true]);
        // What a notch can never do.
        assert_eq!(shown(Trigger::Hold), [false, false, false, false]);
        assert_eq!(shown(Trigger::LongPress), [false, false, false, false]);
    }

    /// A notch of the wheel picked for an action whose way is a hold or a long press keeps what
    /// a notch can do: a press where the action has no way that stays on (`focus`: a notch
    /// fires it once), a toggle where it has one (`free_look`: a notch flips it and it stays);
    /// a way that acts on a notch stays as it is (`aim`: a click).
    #[test]
    fn a_notch_picked_for_a_hold_keeps_what_a_notch_can_do() {
        let mut map = crouch_toggles();
        // Off the wheel a hold is kept: the mouse's own button, the wheel's device.
        assert_eq!(map.kept_trigger("focus", Input::MouseMiddle), Trigger::Hold);
        // `focus`: on while a key is held; a notch fires it once.
        assert_eq!(map.kept_trigger("focus", Input::WheelUp), Trigger::Press);
        pick(&mut map, "focus", Input::WheelUp);
        assert_eq!(ways(&map, "focus"), [(Input::WheelUp, Trigger::Press)]);
        let mut r = Resolver::new(&map);
        r.wheel(Input::WheelUp, 10.0);
        assert!(r.take_fired().contains(&"focus".to_owned()), "fired once");
        assert!(!r.level("focus"), "and off again: nothing is held");
        // `free_look`: a hold and a double tap; a notch toggles it, and it stays on.
        assert_eq!(
            map.kept_trigger("free_look", Input::WheelUp),
            Trigger::Toggle
        );
        pick(&mut map, "free_look", Input::WheelUp);
        assert_eq!(ways(&map, "free_look"), [(Input::WheelUp, Trigger::Toggle)]);
        let mut r = Resolver::new(&map);
        r.wheel(Input::WheelUp, 10.0);
        r.ticked();
        assert!(r.level("free_look"), "on after a notch");
        r.wheel(Input::WheelUp, 500.0);
        assert!(!r.level("free_look"), "off after the next");
        // A way that acts on a notch stays: the aim's click, the crouch's toggle.
        assert_eq!(map.kept_trigger("aim", Input::WheelUp), Trigger::Click);
        pick(&mut map, "aim", Input::WheelUp);
        // The wheel is the keyboard-and-mouse pair's, so the mouse's click gives way to it;
        // the pad's press stands.
        assert_eq!(
            ways(&map, "aim"),
            [
                (Input::WheelUp, Trigger::Click),
                (Input::PadLeftTrigger2, Trigger::Press)
            ]
        );
        assert_eq!(map.kept_trigger("crouch", Input::WheelUp), Trigger::Toggle);
        // Bound to nothing: a press.
        assert_eq!(map.kept_trigger("prone", Input::WheelUp), Trigger::Press);
    }

    /// Only a choice takes a key: a list the player touched has the keys of the layer below
    /// too, and two choices of the player are both theirs.
    #[test]
    fn a_key_copied_from_below_takes_nothing_and_two_choices_both_act() {
        // The player gave the cycle a key more; its C is still the pack's.
        let mut map = cycled_with_c(
            r#"{"gamecraft_controls": 1, "bindings": {"crouch": ["KeyC"],
                "stance_cycle": ["KeyC", "KeyJ", "KeyN"]}}"#,
        );
        assert_eq!(on_c(&map), ["crouch"]);
        assert_eq!(map.live_bindings("stance_cycle").len(), 2);
        // A pack that binds both to C means both, whatever the player adds to one of them.
        let both = r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["KeyC"], "crouch": ["KeyC"]}}"#;
        map.set_pack(Layer::parse(both).unwrap());
        map.set_user(Layer::new());
        map.bind("crouch", Binding::press(Input::KeyN), false)
            .unwrap();
        assert_eq!(on_c(&map), ["crouch", "stance_cycle"]);
        assert_eq!(map.conflicts().len(), 1);
        // Two of the player's own choices: neither is older than the other.
        let user =
            r#"{"gamecraft_controls": 1, "bindings": {"crouch": ["KeyC"], "prone": ["KeyC"]}}"#;
        let map = cycled_with_c(user);
        assert_eq!(map.conflicts().len(), 1);
        assert!(map.listed().iter().any(|l| {
            l.gave_way
                .first()
                .is_some_and(|g| g.to == ["crouch", "prone"])
        }));
    }

    /// A key gives way by the rule the conflicts are found by, within one part of the game.
    #[test]
    fn a_tap_beside_a_hold_and_the_keys_of_another_mode_do_not_give_way() {
        let mut map = ActionMap::defaults();
        let hold = Binding::trigger(Input::KeyC, Trigger::Hold);
        let pack = r#"{"gamecraft_controls": 1, "bindings": {"reload": [{"input": "KeyC", "trigger": "tap"}]}}"#;
        map.set_pack(Layer::parse(pack).unwrap());
        assert!(
            map.bind("hold_breath", hold, true)
                .unwrap()
                .took_from
                .is_empty()
        );
        // Space jumps and is the handbrake in a driver's seat: crouching on it takes the
        // jump, and the car still stops.
        install_driving(&mut map, true);
        let space = Binding::press(Input::Space);
        let change = map.bind("crouch", space, true).unwrap();
        assert_eq!(change.took_from, ["jump"]);
        assert!(
            map.live_bindings("handbrake")
                .iter()
                .any(|b| b.input == Input::Space)
        );
        // And a pedal on E leaves the hand on the door.
        let e = Binding::press(Input::KeyE);
        assert!(
            map.bind("handbrake", e, false)
                .unwrap()
                .took_from
                .is_empty()
        );
        assert!(map.live_bindings("interact").contains(&e));
        // `shared` is true or false.
        let bad = serde_json::json!({"input": "KeyC", "shared": "yes"});
        let error = Binding::parse("crouch", Kind::Button, &bad).unwrap_err();
        assert!(error.contains("`shared` is true or false"), "{error}");
    }

    #[test]
    fn the_layers_are_defaults_then_pack_then_user() {
        let mut map = ActionMap::defaults();
        assert_eq!(
            map.bindings("jump"),
            Some((
                &[
                    Binding::press(Input::Space),
                    Binding::press(Input::PadSouth)
                ][..],
                Source::Default
            ))
        );
        assert!(map.listed().iter().all(|l| l.source == Source::Default));
        let before = map.revision();
        // A pack sets its own: R reloads, and jump is Space alone.
        map.set_pack(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "bindings": {"reload": ["KeyR"], "jump": ["Space"]}}"#,
            )
            .unwrap(),
        );
        assert!(map.revision() > before);
        assert_eq!(
            map.bindings("reload"),
            Some((&[Binding::press(Input::KeyR)][..], Source::Pack))
        );
        // The user binds reload to T: R (the pack's) stays, T is added.
        let change = map
            .bind("reload", Binding::press(Input::KeyT), false)
            .unwrap();
        assert!(change.changed);
        assert_eq!(change.source, Source::User);
        assert_eq!(
            map.bindings("reload"),
            Some((
                &[Binding::press(Input::KeyR), Binding::press(Input::KeyT)][..],
                Source::User
            ))
        );
        // An action the user never touched still comes from the pack, and one the pack
        // never touched from the defaults.
        assert_eq!(
            map.bindings("jump"),
            Some((&[Binding::press(Input::Space)][..], Source::Pack))
        );
        assert_eq!(
            map.bindings("fire"),
            Some((
                &[
                    Binding::press(Input::MouseLeft),
                    Binding::press(Input::PadRightTrigger2)
                ][..],
                Source::Default
            ))
        );
        // Binding the same again changes nothing.
        let before = map.revision();
        assert!(
            !map.bind("reload", Binding::press(Input::KeyT), false)
                .unwrap()
                .changed
        );
        assert_eq!(map.revision(), before);
        // Replace: the user's list is that binding alone.
        map.bind("reload", Binding::press(Input::KeyY), true)
            .unwrap();
        assert_eq!(
            map.bindings("reload"),
            Some((&[Binding::press(Input::KeyY)][..], Source::User))
        );
        // Unbind one: the others stay.
        map.bind("reload", Binding::press(Input::KeyU), false)
            .unwrap();
        let change = map
            .unbind("reload", Some(&Binding::press(Input::KeyY)))
            .unwrap();
        assert!(change.changed);
        assert_eq!(
            map.bindings("reload"),
            Some((&[Binding::press(Input::KeyU)][..], Source::User))
        );
        // Unbind all: the action has no binding, which is the user's choice too.
        map.unbind("reload", None).unwrap();
        assert_eq!(map.bindings("reload"), Some((&[][..], Source::User)));
        // Reset: the pack's R again; reset all clears the user's layer.
        map.reset(Some("reload")).unwrap();
        assert_eq!(
            map.bindings("reload"),
            Some((&[Binding::press(Input::KeyR)][..], Source::Pack))
        );
        assert!(map.user().is_empty(), "reload was the user's only one");
        let before = map.revision();
        assert!(map.reset(None).unwrap().is_empty());
        assert_eq!(map.revision(), before, "nothing to reset moves nothing");
        assert!(before > 0, "a reset moves the revision: a window sees it");
        assert_eq!(
            map.bindings("reload"),
            Some((&[Binding::press(Input::KeyR)][..], Source::Pack))
        );
    }

    #[test]
    fn the_quick_keys_are_each_one_action_s_and_nobody_else_s() {
        // F5 saves, F9 loads and F6 restarts. The menus bind no key of their own (a row is
        // clicked, or sent as `ui.act`), so on the defaults each of the three keys is one
        // action's, and the map has no conflict.
        let map = ActionMap::defaults();
        for (id, input) in [
            ("quick_save", Input::F5),
            ("quick_load", Input::F9),
            ("restart", Input::F6),
        ] {
            let (bindings, _) = map.bindings(id).unwrap_or_else(|| panic!("no action {id}"));
            assert_eq!(bindings, &[Binding::press(input)], "{id}");
            let others: Vec<String> = map
                .listed()
                .iter()
                .filter(|l| l.action.id != id && l.bindings.iter().any(|(b, _)| b.input == input))
                .map(|l| l.action.id.to_string())
                .collect();
            assert!(others.is_empty(), "{input:?} is also {:?}'", others);
        }
        assert!(map.conflicts().is_empty(), "{:?}", map.conflicts());
    }

    #[test]
    fn the_default_map_is_todays_keys() {
        let defaults = ActionMap::defaults();
        for (id, input) in [
            ("move_forward", Input::KeyW),
            ("move_forward", Input::KeyS),
            ("move_right", Input::KeyD),
            ("move_right", Input::KeyA),
            ("run", Input::ShiftLeft),
            ("run", Input::ShiftRight),
            ("jump", Input::Space),
            ("vault", Input::KeyV),
            ("interact", Input::KeyE),
            ("interact", Input::KeyF),
            ("fire", Input::MouseLeft),
            ("toggle_view", Input::F1),
            ("quick_save", Input::F5),
            ("quick_load", Input::F9),
            ("restart", Input::F6),
            ("pause", Input::KeyP),
            ("release", Input::Escape),
            ("run", Input::PadLeftThumb),
            ("aim", Input::PadLeftTrigger2),
            ("move_forward", Input::PadLeftStickY),
            ("move_right", Input::PadLeftStickX),
            ("jump", Input::PadSouth),
            ("interact", Input::PadWest),
            ("fire", Input::PadRightTrigger2),
            ("look_x", Input::MouseX),
            ("look_y", Input::MouseY),
            ("look_x", Input::PadRightStickX),
            ("look_y", Input::PadRightStickY),
            ("pause", Input::PadStart),
            ("toggle_view", Input::PadSelect),
            ("pace_adjust", Input::WheelUp),
            ("pace_adjust", Input::WheelDown),
            ("raise_held", Input::KeyB),
            ("raise_held", Input::PadNorth),
            ("map", Input::KeyM),
            ("map", Input::PadEast),
            ("map_tool", Input::Tab),
            ("map_tool", Input::PadDpadRight),
            ("map_erase", Input::Delete),
            ("map_erase", Input::PadDpadLeft),
        ] {
            let (bindings, _) = defaults.bindings(id).unwrap();
            assert!(
                bindings.iter().any(|b| b.input == input
                    && b.modifiers == Modifiers::NONE
                    && b.trigger == Trigger::Press),
                "{id} {input:?}"
            );
        }
        // The pad's left trigger aims while it is held; it no longer runs. The right mouse
        // button is one button with two actions: a click toggles the aim, a hold focuses.
        let (run, _) = defaults.bindings("run").unwrap();
        assert!(!run.iter().any(|b| b.input == Input::PadLeftTrigger2));
        assert_eq!(
            defaults.bindings("aim").unwrap().0,
            &[
                Binding::trigger(Input::MouseRight, Trigger::Click),
                Binding::press(Input::PadLeftTrigger2),
            ][..]
        );
        assert_eq!(
            defaults.bindings("focus").unwrap().0,
            &[Binding::trigger(Input::MouseRight, Trigger::Hold)][..]
        );
        assert_eq!(defaults.hold_ms(), HOLD_MS);
        // The plain wheel is the pace's: a step faster up, slower down. Nothing else is on it
        // (the stance's axis is bound to nothing by default).
        assert_eq!(
            defaults.bindings("pace_adjust").unwrap().0,
            &[
                Binding::scaled(Input::WheelUp, 1.0),
                Binding::scaled(Input::WheelDown, -1.0),
            ][..]
        );
        assert_eq!(defaults.bindings("stance_adjust").unwrap().0.len(), 0);
        // W walks forward and S back, D right and A left.
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::KeyS, true, 0.0);
        assert!(close(r.axis("move_forward"), -1.0));
        r.button(Input::KeyA, true, 1.0);
        assert!(close(r.axis("move_right"), -1.0));
        // The mouse turns the view as it moves: right is +x and down is +y, in pixels, and
        // a stick's look arrives as a change too.
        r.motion(Input::MouseX, 12.5);
        r.motion(Input::MouseY, -3.0);
        assert!(close(r.take_relative("look_x"), 12.5));
        assert!(close(r.take_relative("look_y"), -3.0));
        assert_eq!(r.take_relative("look_x"), 0.0, "read once");
        r.motion(Input::PadRightStickY, 10.0);
        assert!(close(r.take_relative("look_y"), 10.0));
        // Free look is Alt held or Alt double-tapped, on either Alt key.
        assert_eq!(map.bindings("free_look").unwrap().0.len(), 4);
        // The window's own keys act on their press, once.
        r.button(Input::KeyP, true, 2.0);
        assert_eq!(r.take_fired(), ["pause"]);
        r.button(Input::KeyP, false, 3.0);
        assert!(r.take_fired().is_empty());
        r.button(Input::F1, true, 4.0);
        r.button(Input::Escape, true, 5.0);
        assert_eq!(r.take_fired(), ["toggle_view", "release"]);
        // The sound's mute is Ctrl+M: the plain M opens the map, and with Ctrl held the
        // binding that wants it fires, not the map's.
        assert_eq!(
            defaults.bindings("mute").unwrap().0,
            &[Binding::with(Input::KeyM, Modifiers::only(Modifier::Ctrl))][..]
        );
        r.button(Input::KeyM, true, 10.0);
        assert_eq!(r.take_fired(), ["map"]);
        r.button(Input::KeyM, false, 11.0);
        r.button(Input::ControlLeft, true, 12.0);
        r.button(Input::KeyM, true, 13.0);
        assert_eq!(r.take_fired(), ["mute"]);
        r.button(Input::KeyM, false, 14.0);
        r.button(Input::ControlLeft, false, 15.0);
        // No default binding is a conflict, and every action is listed.
        assert!(map.conflicts().is_empty());
        assert_eq!(map.listed().len(), ACTIONS.len());
        assert_eq!(Input::ALL.len(), 224, "194 keys, 7 mouse, 2 wheel, 21 pad");
    }

    #[test]
    fn raise_held_is_held_while_the_key_is_and_a_pack_may_toggle_it() {
        let action = action_of("raise_held").unwrap();
        assert_eq!(action.kind, Kind::Button);
        assert_eq!(
            action.output,
            Output::Window,
            "the window raises the view itself"
        );
        assert_eq!(action.group, Group::Combat);
        assert!(!action.tap, "what is held follows the key at once");
        let map = ActionMap::defaults();
        assert!(map.conflicts().is_empty());
        let mut r = Resolver::new(&map);
        assert!(!r.level("raise_held"));
        r.button(Input::KeyB, true, 0.0);
        assert_eq!(r.take_fired(), ["raise_held"]);
        assert!(r.level("raise_held"), "raised while the key is held");
        r.ticked();
        r.button(Input::KeyB, false, 0.5);
        assert!(!r.level("raise_held"), "let go, lowered");
        r.button(Input::PadNorth, true, 1.0);
        assert!(r.level("raise_held"), "the pad's north button too");
        r.button(Input::PadNorth, false, 1.5);
        // A pack's controls file makes it a toggle: each press flips it.
        let mut map = ActionMap::defaults();
        map.set_pack(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "bindings": {"raise_held": [{"input": "KeyB",
                   "trigger": "toggle"}]}}"#,
            )
            .unwrap(),
        );
        let mut r = Resolver::new(&map);
        for (at, on) in [(0.0, true), (1.0, false), (2.0, true)] {
            r.button(Input::KeyB, true, at);
            assert_eq!(r.level("raise_held"), on, "toggled at {at}");
            r.button(Input::KeyB, false, at + 0.2);
            assert_eq!(
                r.level("raise_held"),
                on,
                "a toggle stays until the next press"
            );
        }
        // The user binds it elsewhere without a pack: T raises, and B is taken off.
        let mut map = ActionMap::defaults();
        map.bind("raise_held", Binding::press(Input::KeyT), true)
            .unwrap();
        let mut r = Resolver::new(&map);
        r.button(Input::KeyB, true, 0.0);
        assert!(!r.level("raise_held"));
        r.button(Input::KeyT, true, 0.5);
        assert!(r.level("raise_held"));
    }

    #[test]
    fn a_bad_file_names_its_entry() {
        let bad = |text: &str| Layer::parse(text).unwrap_err();
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jmp": ["Space"]}}"#)
                .contains("unknown action `jmp`; did you mean `jump`?")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": ["Spce"]}}"#)
                .contains("unknown input `Spce`; did you mean `Space`?")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": ["Space", {"input": "KeyX", "trigger": "jerk"}]}}"#)
                .contains("`bindings.jump[1]`: `trigger` `jerk` is not known")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": ["Space", {"input": "PadLeftStickX"}]}}"#)
                .contains("`bindings.jump[1]`: `PadLeftStickX` is a stick and cannot be bound to `jump`")
        );
        assert!(
            bad(
                r#"{"gamecraft_controls": 1, "bindings": {"move_forward": [{"input": "MouseX"}]}}"#
            )
            .contains("cannot be bound to `move_forward`, which is a held axis")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": [{"input": "Space", "scale": 2}]}}"#)
                .contains("`bindings.jump[0]`: `scale` goes with an axis's binding")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"move_forward": [{"input": "KeyW", "trigger": "hold"}]}}"#)
                .contains("`bindings.move_forward[0]`: `trigger` goes with a button's binding")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": ["Space", "Space"]}}"#)
                .contains("`bindings.jump[1]`: `jump` binds `Space` twice")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": ["Space", {"input": "KeyX", "modifers": ["ctrl"]}]}}"#)
                .contains("`bindings.jump[1]`: unknown key `modifers`; did you mean `modifiers`?")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": [{"input": "KeyX", "modifiers": ["super"]}]}}"#)
                .contains("`bindings.jump[0]`: `modifiers` has super; the modifiers are ctrl, shift and alt")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": [{"input": "KeyX", "modifiers": "ctrl"}]}}"#)
                .contains("`modifiers` is a list of names (ctrl, shift, alt), which has a string")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "bindings": {"jump": "Space"}}"#)
                .contains("`bindings.jump` must be a list of bindings, got a string")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 2, "bindings": {}}"#)
                .contains("gamecraft_controls (the format version of a controls file) is 2")
        );
        assert!(
            bad(r#"{"gamecraft_controls": 1, "binding": {}}"#)
                .contains("unknown key `binding`; did you mean `bindings`?")
        );
        assert!(bad("not json").contains("not valid JSON"));
        // Nothing is taken from a file with an error.
        assert!(
            Layer::parse(
                r#"{"gamecraft_controls": 1, "bindings": {"reload": ["KeyR"], "jmp": []}}"#
            )
            .is_err()
        );
        // A file that is only the header is an empty layer.
        assert!(
            Layer::parse(r#"{"gamecraft_controls": 1}"#)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn the_overrides_file_round_trips() {
        let text = r#"{"gamecraft_controls": 1, "bindings": {
            "reload": ["KeyR"],
            "stance_adjust": ["ctrl+WheelUp", {"input": "WheelDown", "modifiers": ["ctrl"], "scale": -1}],
            "interact": [],
            "crouch": [{"input": "KeyC", "trigger": "toggle"}]
        }}"#;
        let layer = Layer::parse(text).unwrap();
        assert_eq!(
            layer.get("reload"),
            Some(&[Binding::press(Input::KeyR)][..])
        );
        assert_eq!(layer.get("interact"), Some(&[][..]));
        assert_eq!(layer.get("jump"), None);
        assert_eq!(layer.len(), 4);
        let written = layer.to_text();
        assert_eq!(Layer::parse(&written).unwrap(), layer);
        // The text is the same each time, in a stable order, and short where it can be.
        assert_eq!(written, layer.to_text());
        assert!(
            written.contains("\n    \"reload\": [\n      \"KeyR\"\n    ],"),
            "{written}"
        );
        assert!(written.contains("\"ctrl+WheelUp\""), "{written}");
        assert!(written.contains("\"scale\": -1.0"), "{written}");
        // The commands write the same file: what the user bound is what is kept.
        let mut map = ActionMap::defaults();
        let stance = layer.get("stance_adjust").unwrap();
        map.bind("reload", Binding::press(Input::KeyR), false)
            .unwrap();
        map.bind("stance_adjust", stance[0], false).unwrap();
        map.bind("stance_adjust", stance[1], false).unwrap();
        map.bind("crouch", layer.get("crouch").unwrap()[0], false)
            .unwrap();
        map.unbind("interact", None).unwrap();
        assert_eq!(map.user().to_text(), written);
    }

    #[test]
    fn a_binding_that_does_not_fit_its_action_is_refused_by_the_commands_too() {
        let mut map = ActionMap::defaults();
        let e = map
            .bind("jump", Binding::scaled(Input::PadLeftStickX, 1.0), false)
            .unwrap_err();
        assert!(e.contains("`jump`") && e.contains("`PadLeftStickX`"), "{e}");
        // The wheel is a button that is down for an instant: it may be bound to a button.
        assert!(
            map.bind("reload", Binding::press(Input::WheelUp), false)
                .is_ok()
        );
        let e = map
            .bind("jmp", Binding::press(Input::KeyW), false)
            .unwrap_err();
        assert!(
            e.contains("unknown action `jmp`; did you mean `jump`?"),
            "{e}"
        );
        let e = map
            .unbind("reload", Some(&Binding::press(Input::KeyR)))
            .unwrap_err();
        assert!(e.contains("`reload` has no binding of `KeyR`"), "{e}");
        let e = map.reset(Some("x")).unwrap_err();
        assert!(e.contains("unknown action `x`"), "{e}");
        let e = map
            .bind("move_forward", Binding::scaled(Input::KeyI, 0.0), false)
            .unwrap_err();
        assert!(e.contains("`scale` is 0"), "{e}");
        // Unbinding everything of an action that has nothing changes nothing.
        assert!(
            !ActionMap::defaults()
                .unbind("reload", None)
                .unwrap()
                .changed
        );
    }

    #[test]
    fn the_binding_with_modifiers_wins_and_its_release_finds_it() {
        let map = user(
            r#"{"gamecraft_controls": 1, "bindings": {"jump": ["Space", {"input": "KeyJ", "modifiers": ["shift"], "trigger": "hold"}]}}"#,
        );
        let mut r = Resolver::new(&map);
        // Shift is run by itself (the default binding), and Shift+J is the hold on jump.
        r.button(Input::ShiftLeft, true, 0.0);
        assert!(r.level("run"));
        r.ticked();
        r.button(Input::KeyJ, true, 10.0);
        // With Shift held the plain J has no binding: nothing until the hold completes.
        assert!(!r.level("jump"));
        r.advance(10.0 + HOLD_MS);
        assert!(r.level("jump"));
        // Let go of Shift first, then J: the release still reaches the binding that won.
        r.ticked();
        r.button(Input::ShiftLeft, false, 300.0);
        assert!(!r.level("run"));
        r.button(Input::KeyJ, false, 400.0);
        assert!(!r.level("jump"), "off when its key comes up, Shift or not");
        // Without Shift, J does nothing at all.
        r.button(Input::KeyJ, true, 500.0);
        r.advance(1000.0);
        assert!(!r.level("jump"));
    }

    #[test]
    fn letting_go_of_everything_stops_every_action_but_no_latch() {
        let map = user(
            r#"{"gamecraft_controls": 1, "bindings": {"crouch": [{"input": "KeyC", "trigger": "toggle"}]}}"#,
        );
        let mut r = Resolver::new(&map);
        r.button(Input::KeyC, true, 0.0);
        r.button(Input::KeyW, true, 5.0);
        assert!(r.level("crouch") && r.axis("move_forward") == 1.0);
        // The window lost the keyboard: every key is let go, and a latch does not survive.
        r.release_all();
        assert!(!r.level("crouch") && r.axis("move_forward") == 0.0);
        r.button(Input::KeyW, false, 10.0);
        assert_eq!(r.axis("move_forward"), 0.0);
        // A new map while a key is held: the key still counts, and fires nothing.
        r.button(Input::KeyP, true, 20.0);
        assert_eq!(r.take_fired(), ["pause"]);
        let mut map2 = ActionMap::defaults();
        map2.bind("move_forward", Binding::scaled(Input::KeyI, 1.0), false)
            .unwrap();
        r.rebind(&map2);
        assert_eq!(r.revision(), map2.revision());
        assert!(r.take_fired().is_empty(), "the rebind fires nothing");
        r.button(Input::KeyP, false, 30.0);
        r.button(Input::KeyW, true, 40.0);
        assert!(close(r.axis("move_forward"), 1.0), "W is still bound");
        r.button(Input::KeyW, false, 50.0);
        assert_eq!(
            r.axis("move_forward"),
            0.0,
            "let go: off at once, a held axis"
        );
        r.ticked();
        r.button(Input::KeyI, true, 60.0);
        assert!(close(r.axis("move_forward"), 1.0), "and I is bound too now");
    }

    #[test]
    fn a_button_held_and_read_again_is_not_pressed_again() {
        // A pad is read every frame: a button still down from the frame before is no press.
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::PadStart, true, 0.0);
        assert_eq!(r.take_fired(), ["pause"]);
        r.button(Input::PadStart, true, 16.0);
        r.button(Input::PadStart, true, 33.0);
        assert!(r.take_fired().is_empty());
        // Held for long: the hold's edge comes once too.
        r.button(Input::AltRight, true, 0.0);
        r.button(Input::AltRight, true, 300.0);
        r.advance(300.0);
        assert!(r.level("free_look"));
        r.button(Input::AltRight, true, 400.0);
        r.advance(400.0);
        r.ticked();
        assert!(r.level("free_look"), "still held, still on");
    }

    #[test]
    fn the_pointer_release_lets_go_of_the_mouse_alone() {
        let map = ActionMap::defaults();
        let mut r = Resolver::new(&map);
        r.button(Input::KeyW, true, 0.0);
        r.button(Input::MouseLeft, true, 1.0);
        assert!(r.level("fire") && r.axis("move_forward") == 1.0);
        r.ticked();
        r.release_mouse();
        assert!(!r.level("fire") && r.axis("move_forward") == 1.0);
        r.button(Input::MouseLeft, false, 2.0);
        assert!(!r.level("fire"));
        // The right button is not bound by default: it does nothing, and is no error.
        r.button(Input::MouseRight, true, 3.0);
        r.button(Input::MouseRight, false, 4.0);
        assert!(r.take_fired().is_empty());
        // Inputs that are not buttons do nothing there.
        r.button(Input::MouseX, true, 5.0);
        r.stick(Input::KeyW, 1.0, 6.0);
        assert!(close(r.axis("move_forward"), 1.0));
    }

    #[test]
    fn the_listing_says_where_each_binding_comes_from() {
        let mut map = ActionMap::defaults();
        map.set_pack(
            Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"reload": ["KeyR"]}}"#).unwrap(),
        );
        map.bind("reload", Binding::press(Input::KeyT), false)
            .unwrap();
        let listed = map.listed();
        assert_eq!(listed.len(), ACTIONS.len());
        assert_eq!(listed[0].action.id, "move_forward");
        let reload = listed.iter().find(|l| l.action.id == "reload").unwrap();
        assert_eq!(reload.source, Source::User);
        let sources: Vec<(Input, Source)> =
            reload.bindings.iter().map(|(b, s)| (b.input, *s)).collect();
        // The list is the user's now: both say where the list comes from.
        assert_eq!(
            sources,
            [(Input::KeyR, Source::User), (Input::KeyT, Source::User)]
        );
        let json = reload.to_json();
        assert_eq!(json["source"], "user");
        assert_eq!(json["bindings"][1]["input"], "KeyT");
        assert_eq!(json["bindings"][1]["source"], "user");
        assert_eq!(json["group"], "combat");
        assert_eq!(json["kind"], "button");
        assert_eq!(json["output"], "input");
        let release = listed.iter().find(|l| l.action.id == "release").unwrap();
        assert_eq!(release.to_json()["output"], "window");
        let stance = listed
            .iter()
            .find(|l| l.action.id == "stance_adjust")
            .unwrap();
        assert_eq!(stance.to_json()["kind"], "relative");
        assert_eq!(stance.to_json()["bindings"], serde_json::json!([]));
        // The short form and the object say the same.
        let b = Binding::with(Input::WheelUp, Modifiers::only(Modifier::Ctrl));
        assert_eq!(b.to_json(), "ctrl+WheelUp");
        assert_eq!(
            Binding::trigger(Input::AltLeft, Trigger::Hold).to_json(),
            serde_json::json!({"input": "AltLeft", "modifiers": [], "trigger": "hold"})
        );
        assert_eq!(
            Binding::scaled(Input::KeyS, -1.0).to_json(),
            serde_json::json!({"input": "KeyS", "modifiers": [], "scale": -1.0})
        );
        assert_eq!(
            Binding::press(Input::Space).describe(Source::Default, true),
            serde_json::json!({"input": "Space", "modifiers": [], "trigger": "press", "scale": 1.0, "source": "default"})
        );
    }

    #[test]
    fn a_mode_s_layer_binds_under_the_pack_and_the_user_only_while_it_is_on() {
        let mut map = ActionMap::defaults();
        // The game master's actions exist for every game, bound to nothing.
        assert!(map.bindings("game_master").unwrap().0.is_empty());
        assert_eq!(map.bindings("game_master").unwrap().1, Source::Default);
        let before = map.revision();
        map.set_mode("none", None);
        assert_eq!(
            map.revision(),
            before,
            "taking off what was not on changes nothing"
        );
        let mode = Layer::parse(
            r#"{"gamecraft_controls": 1, "bindings": {"game_master": ["F10"], "gm_up": ["KeyE"]}}"#,
        )
        .unwrap();
        map.set_mode("game_master", Some(mode.clone()));
        assert_eq!(map.revision(), before + 1);
        assert_eq!(
            map.bindings("game_master"),
            Some((&[Binding::press(Input::F10)][..], Source::Mode))
        );
        assert!(map.mode("game_master").is_some());
        let listed = map.listed();
        let toggle = listed
            .iter()
            .find(|l| l.action.id == "game_master")
            .unwrap();
        assert_eq!(toggle.to_json()["source"], "mode");
        assert_eq!(toggle.to_json()["group"], "game_master");
        assert_eq!(toggle.to_json()["output"], "window");
        // E interacts by default: with the mode on, both act, and it is reported.
        let conflicts = map.conflicts();
        let e = conflicts
            .iter()
            .find(|c| c.input == Input::KeyE)
            .expect("the mode's E is a reported conflict");
        assert_eq!(
            e.actions,
            [
                ("interact".to_string(), Source::Default),
                ("gm_up".to_string(), Source::Mode)
            ]
        );
        let mut r = Resolver::new(&map);
        r.button(Input::KeyE, true, 0.0);
        assert!(r.level("interact") && r.level("gm_up"));
        // The mode's action fires (the window's to hand to the mode); `interact` is a level
        // the input record reads, not a fired window action.
        assert_eq!(r.take_fired(), ["gm_up"]);
        r.button(Input::F10, true, 1.0);
        assert_eq!(r.take_fired(), ["game_master"]);
        // A pack's list is over the mode's, the user's over both.
        map.set_pack(
            Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"game_master": ["F9"]}}"#)
                .unwrap(),
        );
        assert_eq!(
            map.bindings("game_master"),
            Some((&[Binding::press(Input::F9)][..], Source::Pack))
        );
        map.bind("gm_up", Binding::press(Input::KeyR), true)
            .unwrap();
        assert_eq!(map.bindings("gm_up").unwrap().1, Source::User);
        // Bound as the mode binds it: the user's entry goes, the mode's list stands.
        map.bind("gm_up", Binding::press(Input::KeyE), true)
            .unwrap();
        assert_eq!(
            map.bindings("gm_up"),
            Some((&[Binding::press(Input::KeyE)][..], Source::Mode))
        );
        map.bind("gm_up", Binding::press(Input::KeyR), true)
            .unwrap();
        // The mode off: its bindings go with it, the user's stay.
        map.set_mode("game_master", None);
        assert!(map.mode("game_master").is_none());
        assert_eq!(map.modes().count(), 0);
        assert_eq!(map.bindings("gm_down").unwrap().0, &[]);
        assert_eq!(map.bindings("gm_up").unwrap().1, Source::User);
        // Two modes: the one installed later gives its list where both bind an action.
        let a = Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"gm_hold": ["KeyH"]}}"#)
            .unwrap();
        let b = Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"gm_hold": ["KeyJ"]}}"#)
            .unwrap();
        map.set_mode("a", Some(a));
        map.set_mode("b", Some(b.clone()));
        assert_eq!(map.bindings("gm_hold").unwrap().0[0].input, Input::KeyJ);
        assert_eq!(
            map.modes().map(|(id, _)| id).collect::<Vec<_>>(),
            ["a", "b"]
        );
        map.set_mode("a", Some(mode));
        assert_eq!(map.modes().count(), 2, "again: in its place");
        map.set_mode("b", None);
        assert_eq!(map.bindings("gm_hold").unwrap().0, &[]);
        assert_eq!(
            map.mode("a")
                .unwrap()
                .get("game_master")
                .map(|b| b[0].input),
            Some(Input::F10),
            "a's layer, installed again, binds it again"
        );
        // The pack's list still stands over every mode's.
        assert_eq!(map.bindings("game_master").unwrap().1, Source::Pack);
    }
}
