//! winit's physical key codes by the controls' names: the same names (`KeyW`, `F1`,
//! `ShiftLeft`), so a controls file says the same whoever reads the key, and a layout never
//! changes what a key does; and what the window does with a key event and with a change of
//! the modifiers: the part of its event handling that needs no window, so a test can drive it.

use crate::game::Game;
use crate::input::Action;
use gamecraft_engine::controls::Input;
use winit::keyboard::{KeyCode, PhysicalKey};

/// The controls' input of a physical key: every key winit names. `None` for one it does not
/// know (its codes are not exhaustive).
pub fn input_of(code: KeyCode) -> Option<Input> {
    Some(match code {
        KeyCode::Backquote => Input::Backquote,
        KeyCode::Backslash => Input::Backslash,
        KeyCode::BracketLeft => Input::BracketLeft,
        KeyCode::BracketRight => Input::BracketRight,
        KeyCode::Comma => Input::Comma,
        KeyCode::Digit0 => Input::Digit0,
        KeyCode::Digit1 => Input::Digit1,
        KeyCode::Digit2 => Input::Digit2,
        KeyCode::Digit3 => Input::Digit3,
        KeyCode::Digit4 => Input::Digit4,
        KeyCode::Digit5 => Input::Digit5,
        KeyCode::Digit6 => Input::Digit6,
        KeyCode::Digit7 => Input::Digit7,
        KeyCode::Digit8 => Input::Digit8,
        KeyCode::Digit9 => Input::Digit9,
        KeyCode::Equal => Input::Equal,
        KeyCode::IntlBackslash => Input::IntlBackslash,
        KeyCode::IntlRo => Input::IntlRo,
        KeyCode::IntlYen => Input::IntlYen,
        KeyCode::KeyA => Input::KeyA,
        KeyCode::KeyB => Input::KeyB,
        KeyCode::KeyC => Input::KeyC,
        KeyCode::KeyD => Input::KeyD,
        KeyCode::KeyE => Input::KeyE,
        KeyCode::KeyF => Input::KeyF,
        KeyCode::KeyG => Input::KeyG,
        KeyCode::KeyH => Input::KeyH,
        KeyCode::KeyI => Input::KeyI,
        KeyCode::KeyJ => Input::KeyJ,
        KeyCode::KeyK => Input::KeyK,
        KeyCode::KeyL => Input::KeyL,
        KeyCode::KeyM => Input::KeyM,
        KeyCode::KeyN => Input::KeyN,
        KeyCode::KeyO => Input::KeyO,
        KeyCode::KeyP => Input::KeyP,
        KeyCode::KeyQ => Input::KeyQ,
        KeyCode::KeyR => Input::KeyR,
        KeyCode::KeyS => Input::KeyS,
        KeyCode::KeyT => Input::KeyT,
        KeyCode::KeyU => Input::KeyU,
        KeyCode::KeyV => Input::KeyV,
        KeyCode::KeyW => Input::KeyW,
        KeyCode::KeyX => Input::KeyX,
        KeyCode::KeyY => Input::KeyY,
        KeyCode::KeyZ => Input::KeyZ,
        KeyCode::Minus => Input::Minus,
        KeyCode::Period => Input::Period,
        KeyCode::Quote => Input::Quote,
        KeyCode::Semicolon => Input::Semicolon,
        KeyCode::Slash => Input::Slash,
        KeyCode::AltLeft => Input::AltLeft,
        KeyCode::AltRight => Input::AltRight,
        KeyCode::Backspace => Input::Backspace,
        KeyCode::CapsLock => Input::CapsLock,
        KeyCode::ContextMenu => Input::ContextMenu,
        KeyCode::ControlLeft => Input::ControlLeft,
        KeyCode::ControlRight => Input::ControlRight,
        KeyCode::Enter => Input::Enter,
        KeyCode::SuperLeft => Input::SuperLeft,
        KeyCode::SuperRight => Input::SuperRight,
        KeyCode::ShiftLeft => Input::ShiftLeft,
        KeyCode::ShiftRight => Input::ShiftRight,
        KeyCode::Space => Input::Space,
        KeyCode::Tab => Input::Tab,
        KeyCode::Convert => Input::Convert,
        KeyCode::KanaMode => Input::KanaMode,
        KeyCode::Lang1 => Input::Lang1,
        KeyCode::Lang2 => Input::Lang2,
        KeyCode::Lang3 => Input::Lang3,
        KeyCode::Lang4 => Input::Lang4,
        KeyCode::Lang5 => Input::Lang5,
        KeyCode::NonConvert => Input::NonConvert,
        KeyCode::Delete => Input::Delete,
        KeyCode::End => Input::End,
        KeyCode::Help => Input::Help,
        KeyCode::Home => Input::Home,
        KeyCode::Insert => Input::Insert,
        KeyCode::PageDown => Input::PageDown,
        KeyCode::PageUp => Input::PageUp,
        KeyCode::ArrowDown => Input::ArrowDown,
        KeyCode::ArrowLeft => Input::ArrowLeft,
        KeyCode::ArrowRight => Input::ArrowRight,
        KeyCode::ArrowUp => Input::ArrowUp,
        KeyCode::NumLock => Input::NumLock,
        KeyCode::Numpad0 => Input::Numpad0,
        KeyCode::Numpad1 => Input::Numpad1,
        KeyCode::Numpad2 => Input::Numpad2,
        KeyCode::Numpad3 => Input::Numpad3,
        KeyCode::Numpad4 => Input::Numpad4,
        KeyCode::Numpad5 => Input::Numpad5,
        KeyCode::Numpad6 => Input::Numpad6,
        KeyCode::Numpad7 => Input::Numpad7,
        KeyCode::Numpad8 => Input::Numpad8,
        KeyCode::Numpad9 => Input::Numpad9,
        KeyCode::NumpadAdd => Input::NumpadAdd,
        KeyCode::NumpadBackspace => Input::NumpadBackspace,
        KeyCode::NumpadClear => Input::NumpadClear,
        KeyCode::NumpadClearEntry => Input::NumpadClearEntry,
        KeyCode::NumpadComma => Input::NumpadComma,
        KeyCode::NumpadDecimal => Input::NumpadDecimal,
        KeyCode::NumpadDivide => Input::NumpadDivide,
        KeyCode::NumpadEnter => Input::NumpadEnter,
        KeyCode::NumpadEqual => Input::NumpadEqual,
        KeyCode::NumpadHash => Input::NumpadHash,
        KeyCode::NumpadMemoryAdd => Input::NumpadMemoryAdd,
        KeyCode::NumpadMemoryClear => Input::NumpadMemoryClear,
        KeyCode::NumpadMemoryRecall => Input::NumpadMemoryRecall,
        KeyCode::NumpadMemoryStore => Input::NumpadMemoryStore,
        KeyCode::NumpadMemorySubtract => Input::NumpadMemorySubtract,
        KeyCode::NumpadMultiply => Input::NumpadMultiply,
        KeyCode::NumpadParenLeft => Input::NumpadParenLeft,
        KeyCode::NumpadParenRight => Input::NumpadParenRight,
        KeyCode::NumpadStar => Input::NumpadStar,
        KeyCode::NumpadSubtract => Input::NumpadSubtract,
        KeyCode::Escape => Input::Escape,
        KeyCode::Fn => Input::Fn,
        KeyCode::FnLock => Input::FnLock,
        KeyCode::PrintScreen => Input::PrintScreen,
        KeyCode::ScrollLock => Input::ScrollLock,
        KeyCode::Pause => Input::Pause,
        KeyCode::BrowserBack => Input::BrowserBack,
        KeyCode::BrowserFavorites => Input::BrowserFavorites,
        KeyCode::BrowserForward => Input::BrowserForward,
        KeyCode::BrowserHome => Input::BrowserHome,
        KeyCode::BrowserRefresh => Input::BrowserRefresh,
        KeyCode::BrowserSearch => Input::BrowserSearch,
        KeyCode::BrowserStop => Input::BrowserStop,
        KeyCode::Eject => Input::Eject,
        KeyCode::LaunchApp1 => Input::LaunchApp1,
        KeyCode::LaunchApp2 => Input::LaunchApp2,
        KeyCode::LaunchMail => Input::LaunchMail,
        KeyCode::MediaPlayPause => Input::MediaPlayPause,
        KeyCode::MediaSelect => Input::MediaSelect,
        KeyCode::MediaStop => Input::MediaStop,
        KeyCode::MediaTrackNext => Input::MediaTrackNext,
        KeyCode::MediaTrackPrevious => Input::MediaTrackPrevious,
        KeyCode::Power => Input::Power,
        KeyCode::Sleep => Input::Sleep,
        KeyCode::AudioVolumeDown => Input::AudioVolumeDown,
        KeyCode::AudioVolumeMute => Input::AudioVolumeMute,
        KeyCode::AudioVolumeUp => Input::AudioVolumeUp,
        KeyCode::WakeUp => Input::WakeUp,
        KeyCode::Meta => Input::Meta,
        KeyCode::Hyper => Input::Hyper,
        KeyCode::Turbo => Input::Turbo,
        KeyCode::Abort => Input::Abort,
        KeyCode::Resume => Input::Resume,
        KeyCode::Suspend => Input::Suspend,
        KeyCode::Again => Input::Again,
        KeyCode::Copy => Input::Copy,
        KeyCode::Cut => Input::Cut,
        KeyCode::Find => Input::Find,
        KeyCode::Open => Input::Open,
        KeyCode::Paste => Input::Paste,
        KeyCode::Props => Input::Props,
        KeyCode::Select => Input::Select,
        KeyCode::Undo => Input::Undo,
        KeyCode::Hiragana => Input::Hiragana,
        KeyCode::Katakana => Input::Katakana,
        KeyCode::F1 => Input::F1,
        KeyCode::F2 => Input::F2,
        KeyCode::F3 => Input::F3,
        KeyCode::F4 => Input::F4,
        KeyCode::F5 => Input::F5,
        KeyCode::F6 => Input::F6,
        KeyCode::F7 => Input::F7,
        KeyCode::F8 => Input::F8,
        KeyCode::F9 => Input::F9,
        KeyCode::F10 => Input::F10,
        KeyCode::F11 => Input::F11,
        KeyCode::F12 => Input::F12,
        KeyCode::F13 => Input::F13,
        KeyCode::F14 => Input::F14,
        KeyCode::F15 => Input::F15,
        KeyCode::F16 => Input::F16,
        KeyCode::F17 => Input::F17,
        KeyCode::F18 => Input::F18,
        KeyCode::F19 => Input::F19,
        KeyCode::F20 => Input::F20,
        KeyCode::F21 => Input::F21,
        KeyCode::F22 => Input::F22,
        KeyCode::F23 => Input::F23,
        KeyCode::F24 => Input::F24,
        KeyCode::F25 => Input::F25,
        KeyCode::F26 => Input::F26,
        KeyCode::F27 => Input::F27,
        KeyCode::F28 => Input::F28,
        KeyCode::F29 => Input::F29,
        KeyCode::F30 => Input::F30,
        KeyCode::F31 => Input::F31,
        KeyCode::F32 => Input::F32,
        KeyCode::F33 => Input::F33,
        KeyCode::F34 => Input::F34,
        KeyCode::F35 => Input::F35,
        _ => return None,
    })
}

/// What a key types as text, character by character: a control character is not text (a
/// platform hands Enter and Tab over as text too, with the key's own event). The one filter
/// of every text typed in the window: a menu's field, a marker on the map.
pub fn typed(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().filter(|c| !c.is_control())
}

/// What the window does with a key event: the key of physical code `physical_key` went down
/// (`pressed`) or up, as [`input_of`] names it and the controls' map binds it; a repeat of a
/// held key (`repeat`) does nothing. `text` is what the key types, for a search that is open
/// (the game master's list). `true` says a window action released the pointer (Esc). A key the
/// controls do not name does nothing.
pub fn key_event(
    game: &mut Game,
    physical_key: &PhysicalKey,
    pressed: bool,
    repeat: bool,
    text: Option<&str>,
) -> bool {
    if repeat {
        return false;
    }
    if pressed && let Some(text) = text.filter(|t| !t.is_empty()) {
        game.text(text);
    }
    let PhysicalKey::Code(code) = physical_key else {
        return false;
    };
    let Some(input) = input_of(*code) else {
        return false;
    };
    game.input(input, pressed) == Some(Action::Release)
}

/// What the window does when the platform says the modifiers changed (winit's
/// `WindowEvent::ModifiersChanged`): whether Ctrl, Shift and Alt are held. A modifier key's
/// own event does not reach every window (a desktop may keep a lone Alt to itself, an input
/// method may take it), while this one does; so a modifier the controls do not see held yet
/// is pressed here, by its left key (the event does not say which of the two it was), and
/// one they still see held is let go. When both kinds come for one press the second says
/// nothing new: a key held is not pressed again ([`gamecraft_engine::controls::Resolver::button`])
/// and a key let go is not let go twice. `true` says a window action released the pointer.
pub fn modifiers_changed(game: &mut Game, ctrl: bool, shift: bool, alt: bool) -> bool {
    let modifiers: [(bool, [Input; 2]); 3] = [
        (ctrl, [Input::ControlLeft, Input::ControlRight]),
        (shift, [Input::ShiftLeft, Input::ShiftRight]),
        (alt, [Input::AltLeft, Input::AltRight]),
    ];
    let mut release = false;
    for (held, [left, right]) in modifiers {
        let (left_held, right_held) = (game.key_held(left), game.key_held(right));
        if held {
            if !(left_held || right_held) {
                release |= game.input(left, true) == Some(Action::Release);
            }
        } else {
            for (input, was) in [(left, left_held), (right, right_held)] {
                if was {
                    release |= game.input(input, false) == Some(Action::Release);
                }
            }
        }
    }
    release
}
