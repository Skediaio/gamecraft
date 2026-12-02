//! The actions a pack declares, as the simulation keeps them (`docs/design/controls.md`, *A
//! pack's own actions*): what is on for a character, as input and as state, and the event and
//! the readings a game's triggers use to react to them. The simulation knows such an action by
//! its name and its value alone: what the name is bound to (a key, a pad button, a hold or a
//! toggle) is the host's controls, never the document's, never hashed and never here.
//!
//! - An input names the actions that are on ([`On`]): a button that is on is 1, a held axis
//!   its value (-1 to 1), a relative axis its change over the tick; an action that is off is
//!   absent. The whole set is the input's, and it holds until replaced, as every field of it.
//! - Each tick the simulation keeps what is on for the character
//!   ([`Sim::actions_on`](crate::Sim::actions_on)) and gives an `action` event for each that
//!   turned on or off in that tick ([`edges`]); those that turned on are kept for the tick
//!   ([`Sim::action_went_on`](crate::Sim::action_went_on)).
//! - It is part of the state hash only while any action is on for any character, so every
//!   world, script and journal without them keeps its hash.

use std::collections::BTreeMap;

/// Most characters of a declared action's name: a lowercase letter, then lowercase letters,
/// digits and `_` ([`is_action_name`], the rule the world's triggers share).
pub const MAX_NAME_CHARS: usize = gamecraft_world::limits::MAX_ACTION_NAME_CHARS;
/// Most characters of the group a declared action is shown under.
pub const MAX_GROUP_CHARS: usize = 32;
/// Most actions one input names as on.
pub const MAX_ON: usize = 32;
/// The largest absolute value an action may have (a button is 1, a held axis at most 1; a
/// relative axis's change over one tick can be larger).
pub const MAX_VALUE: f64 = 1e4;

/// What is on for a character: its actions by name, with their values. In name order, so it
/// hashes and lists the same on every platform.
pub type On = BTreeMap<String, f64>;

/// Whether `name` is a declared action's name: 1 to [`MAX_NAME_CHARS`] characters, a lowercase
/// letter, then lowercase letters, digits and `_` (the world's rule).
pub use gamecraft_world::is_action_name;

/// Whether `name` is a group of the listing: 1 to [`MAX_GROUP_CHARS`] characters, a lowercase
/// letter, then lowercase letters, digits and `_`.
pub fn is_group_name(name: &str) -> bool {
    is_name(name, MAX_GROUP_CHARS)
}

fn is_name(name: &str, max_chars: usize) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let mut len = 1;
    for c in chars {
        len += 1;
        if len > max_chars || !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            return false;
        }
    }
    true
}

/// `on` as the simulation keeps an input's ([`crate::Input::actions`]): at most [`MAX_ON`]
/// actions, each by a well-formed name, each value finite, not 0 and at most [`MAX_VALUE`]
/// in absolute (further is clamped to it, as a held axis's deflection is). A name or a number
/// that is not right is an error naming it.
pub fn clean(on: &On) -> Result<On, String> {
    if on.len() > MAX_ON {
        return Err(format!(
            "{} actions are on; at most {MAX_ON} at a time",
            on.len()
        ));
    }
    let mut kept = On::new();
    for (name, value) in on {
        if !is_action_name(name) {
            return Err(format!(
                "`{name}` is not an action's name: 1 to {MAX_NAME_CHARS} characters, a lowercase \
                 letter, then lowercase letters, digits and `_`"
            ));
        }
        if !value.is_finite() {
            return Err(format!(
                "`{name}` is {value}; an action's value is a finite number (1 for a button that \
                 is on, -1 to 1 for a held axis, the change of a relative axis)"
            ));
        }
        if *value != 0.0 {
            kept.insert(name.clone(), value.clamp(-MAX_VALUE, MAX_VALUE));
        }
    }
    Ok(kept)
}

/// What changed between what was on before a tick ([`before`]) and what is on after it
/// ([`after`]): for each action that turned on (absent before, on after: its value now) or off
/// (on before, absent after: its last value), in name order: `(name, on, value)`. An action
/// that stayed on at another value gives nothing: it never went off.
pub fn edges(before: &On, after: &On) -> Vec<(String, bool, f64)> {
    before
        .keys()
        .chain(after.keys())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter_map(|name| match (before.get(name), after.get(name)) {
            (None, Some(value)) => Some((name.clone(), true, *value)),
            (Some(value), None) => Some((name.clone(), false, *value)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_lowercase_letters_digits_and_underscores() {
        assert!(is_action_name("radio_talk") && is_action_name("a") && is_action_name("x7"));
        for bad in [
            "",
            "Radio",
            "radio talk",
            "1radio",
            "_radio",
            "radio-talk",
            "rädio",
            "radio!",
        ] {
            assert!(!is_action_name(bad), "{bad}");
        }
        let long = format!("a{}", "b".repeat(MAX_NAME_CHARS - 1));
        assert!(is_action_name(&long));
        assert!(!is_action_name(&format!("{long}c")));
        assert!(is_group_name("equipment") && !is_group_name(&"g".repeat(MAX_GROUP_CHARS + 1)));
    }

    #[test]
    fn clean_keeps_what_is_on_and_names_what_is_not_right() {
        let mut on = On::new();
        on.insert("radio_talk".into(), 1.0);
        on.insert("off".into(), 0.0);
        on.insert("big".into(), MAX_VALUE * 2.0);
        let kept = clean(&on).unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept["big"], MAX_VALUE);
        assert!(!kept.contains_key("off"), "an action that is 0 is off");
        on.insert("Bad Name".into(), 1.0);
        let Err(why) = clean(&on) else {
            panic!("taken");
        };
        assert!(why.contains("`Bad Name` is not an action's name"), "{why}");
        on.remove("Bad Name");
        on.insert("nan".into(), f64::NAN);
        assert!(clean(&on).unwrap_err().contains("`nan` is NaN"));
        on.remove("nan");
        let mut many = On::new();
        for k in 0..=MAX_ON {
            many.insert(format!("a{k}"), 1.0);
        }
        assert!(clean(&many).unwrap_err().contains("at most"));
    }

    #[test]
    fn edges_are_the_turns_on_and_off_in_name_order() {
        let mut before = On::new();
        before.insert("b".into(), 0.5);
        before.insert("c".into(), 1.0);
        let mut after = On::new();
        after.insert("a".into(), 1.0);
        after.insert("b".into(), 0.8);
        assert_eq!(
            edges(&before, &after),
            [("a".to_string(), true, 1.0), ("c".to_string(), false, 1.0)]
        );
        assert!(edges(&after, &after).is_empty());
    }
}
