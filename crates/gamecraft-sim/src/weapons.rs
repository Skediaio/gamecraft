//! The weapons a character carries in named slots (`weapons` component,
//! `docs/design/held-weapon.md`, *Carried in slots*): which slot is in its hands while the
//! world plays, a switch under way, and what an input's `weapon` asks. State of the simulation,
//! not of the document: the slot in the hands is kept (and hashed) only from the moment a
//! switch moves it off the document's `active`, so every world without a switch keeps its
//! hash.
//!
//! - **The slot in the hands acts.** Wherever the simulation reads a character's launcher (its
//!   shots, its magazine, its fire mode and zero, the flight of a shot), a character with
//!   `weapons` uses the launcher of the slot in its hands ([`crate::Sim::launcher_of`]); a
//!   character with a plain `launcher` behaves as it always did.
//! - **A switch** is asked by an input's `weapon` ([`Switch`]): the next or the previous slot
//!   (around to the first), or a slot by name or index. It takes the slot drawn's `switch_s`
//!   ([`crate::Sim::carried`]), during which the character fires nothing; a reload of the slot
//!   put away is cancelled, and starts again once that slot is drawn empty.
//! - **Each slot keeps its own state** (its magazine, its fire mode and zero,
//!   [`crate::Sim::magazine_of`]), so switching away and back keeps the rounds left.

use crate::DT;
use serde::de::{self, Deserializer, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The ticks a switch of `switch_s` seconds takes: rounded to whole ticks, never less than
/// one and never more than the most a slot may declare (a document refuses more).
pub(crate) fn switch_ticks(switch_s: f64) -> u32 {
    if !switch_s.is_finite() || switch_s <= 0.0 {
        return 1;
    }
    let ticks = (switch_s * f64::from(crate::TICK_HZ)).round();
    if !ticks.is_finite() || ticks < 1.0 {
        1
    } else {
        // The document refuses more than 60 s; a world built in code is clamped.
        (ticks as u32).clamp(1, 60 * crate::TICK_HZ)
    }
}

/// What an input's `weapon` asks of a character that carries `weapons`: a switch to the next
/// or the previous slot, around to the first, or to a slot by its name or its index. A press:
/// the tick that sees it switches (or refuses it) and clears it, so a record that keeps asking
/// switches once. It is never part of the state hash: what it set is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Switch {
    /// The next slot, around to the first.
    Next,
    /// The previous slot, around to the last.
    Previous,
    /// The slot by its name or its index (`0` is the first).
    Slot(SlotAsk),
}

/// A slot by its name or its index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SlotAsk {
    /// The slot's index, `0` the first, as the document's `active` counts.
    Index(usize),
    /// The slot's name, as the document gives it.
    Name(String),
}

impl Switch {
    /// The next slot.
    pub const NEXT: Switch = Switch::Next;
    /// The previous slot.
    pub const PREVIOUS: Switch = Switch::Previous;
    /// The slot of index `index` (`0` the first).
    pub const fn index(index: usize) -> Switch {
        Switch::Slot(SlotAsk::Index(index))
    }
    /// The slot named `name`.
    pub fn named(name: impl Into<String>) -> Switch {
        Switch::Slot(SlotAsk::Name(name.into()))
    }

    /// As the parameter of `sim.input` and the record's field name it: `"next"`,
    /// `"previous"`, a slot's name or its index.
    pub fn name(&self) -> String {
        match self {
            Switch::Next => "next".to_owned(),
            Switch::Previous => "previous".to_owned(),
            Switch::Slot(SlotAsk::Index(index)) => index.to_string(),
            Switch::Slot(SlotAsk::Name(name)) => name.clone(),
        }
    }
}

impl Serialize for Switch {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Switch::Next => serializer.serialize_str("next"),
            Switch::Previous => serializer.serialize_str("previous"),
            Switch::Slot(SlotAsk::Index(index)) => serializer.serialize_u64(*index as u64),
            Switch::Slot(SlotAsk::Name(name)) => serializer.serialize_str(name),
        }
    }
}

impl<'de> Deserialize<'de> for Switch {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Ask;
        impl Visitor<'_> for Ask {
            type Value = Switch;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("\"next\", \"previous\", a slot's name or its index (0 the first)")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Switch, E> {
                Ok(match v {
                    "next" => Switch::Next,
                    "previous" => Switch::Previous,
                    other => Switch::named(other),
                })
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Switch, E> {
                Ok(Switch::index(v as usize))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Switch, E> {
                if v < 0 {
                    return Err(E::custom("a slot's index is 0 or more"));
                }
                self.visit_u64(v as u64)
            }
        }
        deserializer.deserialize_any(Ask)
    }
}

/// The weapons a character carries while the world plays ([`crate::Sim::carried`]): the slot
/// in its hands and the switch under way, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carried {
    /// The slot in the hands: the document's `active` until a switch moves it.
    pub active: usize,
    /// The switch under way: the slot put away and how long the one drawn cannot fire.
    pub switching: Option<Switching>,
}

/// A switch under way: from the tick the `weapon` input was taken to the tick the slot drawn
/// can fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switching {
    /// The slot put away.
    pub from: usize,
    /// The slot drawn (the one in the hands from the first tick of the switch).
    pub to: usize,
    /// Ticks until the slot drawn can fire.
    pub ticks_left: u32,
    /// Ticks the whole switch takes: the slot drawn's `switch_s`.
    pub ticks_total: u32,
}

impl Switching {
    /// How long the switch takes, seconds.
    pub fn switch_s(&self) -> f64 {
        f64::from(self.ticks_total) * DT
    }

    /// How long until the slot drawn can fire, seconds.
    pub fn left_s(&self) -> f64 {
        f64::from(self.ticks_left) * DT
    }

    /// How far the switch has gone, 0 (the slot put away is still up) to 1 (the one drawn
    /// is in the hands).
    pub fn progress(&self) -> f64 {
        if self.ticks_total == 0 {
            return 1.0;
        }
        1.0 - f64::from(self.ticks_left) / f64::from(self.ticks_total)
    }
}

/// The state of one slot's launcher that the simulation keeps: its magazine (as every
/// launcher's, [`crate::combat::Magazine`]), created the first time the slot acts.
pub(crate) type SlotKey = (gamecraft_world::EntityId, u8);

/// The key of slot `slot` of `entity`.
pub(crate) fn key_of(entity: gamecraft_world::EntityId, slot: usize) -> Option<SlotKey> {
    u8::try_from(slot).ok().map(|slot| (entity, slot))
}

/// Whether a magazine is as it starts (full with a launcher's `capacity`, ready, nothing
/// fired): then nothing is kept for a slot.
pub(crate) fn is_fresh(magazine: &crate::combat::Magazine, capacity: u32) -> bool {
    magazine.left == capacity
        && magazine.shots == 0
        && magazine.ready_in_s == 0.0
        && !magazine.reloading
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::WeaponSlot;

    #[test]
    fn a_switch_reads_as_the_parameter_names_it() {
        for (text, ask) in [
            (r#""next""#, Switch::Next),
            (r#""previous""#, Switch::Previous),
            ("1", Switch::index(1)),
            (r#""pistol""#, Switch::named("pistol")),
        ] {
            assert_eq!(serde_json::from_str::<Switch>(text).unwrap(), ask, "{text}");
            assert_eq!(serde_json::to_string(&ask).unwrap(), text);
        }
        assert!(serde_json::from_str::<Switch>("true").is_err());
        assert!(serde_json::from_str::<Switch>("1.5").is_err());
        assert!(serde_json::from_str::<Switch>("-1").is_err());
        assert!(serde_json::from_str::<Switch>("null").is_err());
        assert_eq!(Switch::named("pistol").name(), "pistol");
        assert_eq!(Switch::index(3).name(), "3");
    }

    #[test]
    fn the_switch_takes_its_slot_s_seconds_in_whole_ticks() {
        assert_eq!(switch_ticks(WeaponSlot::DEFAULT_SWITCH_S), 48);
        assert_eq!(switch_ticks(0.5), 30);
        assert_eq!(switch_ticks(0.011), 1, "never less than one tick");
        assert_eq!(switch_ticks(f64::NAN), 1);
        assert_eq!(
            switch_ticks(1e9),
            60 * crate::TICK_HZ,
            "clamped to the most"
        );
        let s = Switching {
            from: 0,
            to: 1,
            ticks_left: 24,
            ticks_total: 48,
        };
        assert_eq!(s.left_s(), 0.4);
        assert_eq!(s.switch_s(), 0.8);
        assert!((s.progress() - 0.5).abs() < 1e-12);
    }
}
