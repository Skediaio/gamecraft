//! How the sides of a world stand to each other: the `sides` section of the document, a
//! relation per pair of sides and a default for the pairs it does not name
//! (`docs/design/ai.md`, *Sides*).
//!
//! A character's side is its behaviour's `team`, or the name in one of its `team:` tags
//! ([`crate::Entity::side`]). Two characters are enemies when their sides stand as
//! [`Relation::Enemy`], friends as [`Relation::Friend`], and neither as [`Relation::Neutral`];
//! a character without a side is nobody's friend and nobody's enemy. Until the section
//! existed (2026-12-11) the rule was the simulation's own, as every world's default still is:
//! two sides are enemies and a side is its own friend. A world whose section is empty writes
//! none, so its text is the text it always wrote.

use crate::error::{Ctx, WorldError};
use crate::limits::MAX_SIDES;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The prefix of the tag that gives an entity without a behaviour's `team` its side:
/// `team:red`.
pub const SIDE_TAG_PREFIX: &str = "team:";

/// How one side stands to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Relation {
    /// On the same side in the fight: not fought, held fire for, and a footstep of theirs is
    /// not a stranger's.
    Friend,
    /// Neither: not fought, and nobody to hold fire for.
    Neutral,
    /// Fought on sight.
    Enemy,
}

impl Relation {
    /// The names, as the file and the commands spell them.
    pub const NAMES: [&'static str; 3] = ["friend", "neutral", "enemy"];

    /// The name, as the file spells it.
    pub fn name(self) -> &'static str {
        match self {
            Relation::Friend => "friend",
            Relation::Neutral => "neutral",
            Relation::Enemy => "enemy",
        }
    }

    /// The relation of `name`, as the file spells it; `None` for any other word.
    pub fn of(name: &str) -> Option<Relation> {
        Self::NAMES
            .iter()
            .zip([Relation::Friend, Relation::Neutral, Relation::Enemy])
            .find_map(|(said, relation)| (*said == name).then_some(relation))
    }
}

/// The `sides` section of the document: how its sides stand to each other.
///
/// In the file: `{"default": "enemy", "pairs": {"blue": {"red": "friend"}}}`. A pair is
/// written once, the side that sorts first first, and read in either order; a pair the file
/// names under both orders stands as the one says when they agree, and is refused when they
/// differ. `default` is written only where it is not `enemy`, `pairs` only where there are
/// any, and the section only where it says either: a world that says nothing writes the text
/// it always wrote.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sides {
    /// How two sides stand to each other whose pair `pairs` does not name. `enemy`, as every
    /// world's was, unless the document says otherwise. A side is a friend of itself whatever
    /// this says.
    #[serde(skip_serializing_if = "is_the_default")]
    pub default: Relation,
    /// The named pairs: a side, and for each side it is named with their relation. Each pair
    /// once, the side that sorts first first.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pairs: BTreeMap<String, BTreeMap<String, Relation>>,
}

/// The relation of two sides whose pair is not named, in every world that says nothing.
pub const DEFAULT_RELATION: Relation = Relation::Enemy;

fn is_the_default(relation: &Relation) -> bool {
    *relation == DEFAULT_RELATION
}

impl Default for Sides {
    /// Nothing named and the default of every world: two sides are enemies.
    fn default() -> Sides {
        Sides {
            default: DEFAULT_RELATION,
            pairs: BTreeMap::new(),
        }
    }
}

/// The two names of a pair in the order they are kept: the one that sorts first first.
fn ordered<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    if a <= b { (a, b) } else { (b, a) }
}

/// What the file says of the sides, as it says it: read before the pairs are put in their
/// order.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ReadSides {
    default: Relation,
    pairs: BTreeMap<String, BTreeMap<String, Relation>>,
}

impl Default for ReadSides {
    fn default() -> ReadSides {
        ReadSides {
            default: DEFAULT_RELATION,
            pairs: BTreeMap::new(),
        }
    }
}

impl<'de> Deserialize<'de> for Sides {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Sides, D::Error> {
        let read = ReadSides::deserialize(deserializer)?;
        let mut sides = Sides {
            default: read.default,
            pairs: BTreeMap::new(),
        };
        for (a, others) in &read.pairs {
            for (b, relation) in others {
                let (first, second) = ordered(a, b);
                let slot = sides
                    .pairs
                    .entry(first.to_string())
                    .or_default()
                    .entry(second.to_string());
                match slot {
                    std::collections::btree_map::Entry::Occupied(there)
                        if *there.get() != *relation =>
                    {
                        return Err(D::Error::custom(format!(
                            "sides.pairs.{a}.{b}: the pair {first} and {second} is said twice, \
                             as {} here and as {} before; name a pair once, the side that comes \
                             first first",
                            relation.name(),
                            there.get().name()
                        )));
                    }
                    std::collections::btree_map::Entry::Occupied(mut there) => {
                        // Said under both orders alike: once.
                        there.insert(*relation);
                    }
                    std::collections::btree_map::Entry::Vacant(there) => {
                        there.insert(*relation);
                    }
                }
            }
        }
        Ok(sides)
    }
}

impl Sides {
    /// Whether the section says nothing the default does not: no pair, and the default of
    /// every world. The file writes none.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty() && is_the_default(&self.default)
    }

    /// The relation of the pair `a` and `b` where the section names it; `None` for any other
    /// pair.
    pub fn pair(&self, a: &str, b: &str) -> Option<Relation> {
        let (first, second) = ordered(a, b);
        self.pairs.get(first).and_then(|o| o.get(second)).copied()
    }

    /// How side `a` stands to side `b`, the same either way: a side is its own friend; a
    /// named pair stands as it is named; any other two as the default.
    pub fn relation(&self, a: &str, b: &str) -> Relation {
        if a == b {
            return Relation::Friend;
        }
        self.pair(a, b).unwrap_or(self.default)
    }

    /// Names the pair `a` and `b`: they stand as `relation` from now on, the same either
    /// way. Kept once, the side that sorts first first.
    pub fn set(&mut self, a: &str, b: &str, relation: Relation) {
        let (first, second) = ordered(a, b);
        self.pairs
            .entry(first.to_string())
            .or_default()
            .insert(second.to_string(), relation);
    }

    /// The named pairs, each once, the side that sorts first first.
    pub fn named(&self) -> impl Iterator<Item = (&str, &str, Relation)> + '_ {
        self.pairs.iter().flat_map(|(a, others)| {
            others
                .iter()
                .map(move |(b, relation)| (a.as_str(), b.as_str(), *relation))
        })
    }

    /// The sides named among the pairs, in order.
    pub fn sides(&self) -> BTreeSet<String> {
        let mut sides = BTreeSet::new();
        for (a, others) in &self.pairs {
            sides.insert(a.clone());
            sides.extend(others.keys().cloned());
        }
        sides
    }

    /// The section against its rules: every side's name is a name, no side is named with
    /// itself, and at most [`MAX_SIDES`] sides are named.
    pub(crate) fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        let mut sides: BTreeSet<&str> = BTreeSet::new();
        for (a, others) in &self.pairs {
            Self::check_name(ctx, "sides.pairs", a)?;
            sides.insert(a.as_str());
            for b in others.keys() {
                Self::check_name(ctx, &format!("sides.pairs.{a}"), b)?;
                sides.insert(b.as_str());
            }
        }
        for (a, others) in &self.pairs {
            if others.contains_key(a) {
                return Err(ctx.invalid(
                    format!("sides.pairs.{a}.{a}"),
                    format!("{a} with itself"),
                    "a side is its own friend; name two different sides",
                ));
            }
        }
        if sides.len() > MAX_SIDES {
            return Err(ctx.invalid(
                "sides.pairs",
                format!("{} sides", sides.len()),
                format!("a world names at most {MAX_SIDES} sides among its pairs"),
            ));
        }
        Ok(())
    }

    /// `name`, a side's name under `container`, is a name: at least one character other than a
    /// space, at most [`MAX_NAME_CHARS`]. The error names the key itself when it is too long,
    /// and the section when it is blank (a blank key sorts first, so where it sits is no
    /// help).
    fn check_name(ctx: Ctx, container: &str, name: &str) -> Result<(), WorldError> {
        if name.trim().is_empty() {
            return Err(ctx.invalid(
                container,
                if name.is_empty() {
                    "empty"
                } else {
                    "spaces only"
                },
                "it must hold at least one character other than a space",
            ));
        }
        ctx.name(format!("{container}.{name}"), name)
    }
}

impl std::fmt::Display for Relation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
