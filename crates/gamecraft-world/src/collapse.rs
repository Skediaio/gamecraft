//! How a character's body falls when it goes down (`docs/design/death.md`): the `collapse` block
//! of a [`Character`](crate::Character), where a kept world has it lie ([`Lies`]), and what a
//! model's file says of a clip that is a fall ([`ClipFall`]).

use serde::{Deserialize, Serialize};

use crate::error::Ctx;
use crate::limits::{
    COLLAPSE_MASS_KG, COLLAPSE_MASS_MAX_KG, COLLAPSE_MASS_MIN_KG, COLLAPSE_PUSH, COLLAPSE_PUSH_MAX,
    FALL_BOX_MAX_M, FALL_BOX_MIN_M, FALL_DOWN_MAX_S, FALL_DOWN_MIN_S, MAX_COORDINATE_M,
};
use crate::{Character, WorldError};

/// How far the four numbers of a unit rotation may be off a length of 1.
const UNIT_ERROR: f64 = 1e-6;

fn is_mass(v: &f64) -> bool {
    v.to_bits() == COLLAPSE_MASS_KG.to_bits()
}

fn is_push(v: &f64) -> bool {
    v.to_bits() == COLLAPSE_PUSH.to_bits()
}

/// What makes the body fall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CollapseStyle {
    /// A fall chosen among the clips of its model, or the engine's own: the body is one rigid
    /// box that the world stops.
    #[default]
    Clip,
}

/// The `collapse` block of a [`Character`]: its body falls when it goes down, and lies where
/// the world leaves it room. Without the block it lies on its left side at once.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Collapse {
    /// What makes it fall.
    pub style: CollapseStyle,
    /// The mass of the body, kilograms, [`COLLAPSE_MASS_MIN_KG`] to [`COLLAPSE_MASS_MAX_KG`].
    /// Default [`COLLAPSE_MASS_KG`].
    #[serde(skip_serializing_if = "is_mass")]
    pub mass_kg: f64,
    /// What the momentum of the round that downed it is multiplied by, 0 to
    /// [`COLLAPSE_PUSH_MAX`]. Default [`COLLAPSE_PUSH`]: what a round really gives.
    #[serde(skip_serializing_if = "is_push")]
    pub push: f64,
}

impl Default for Collapse {
    fn default() -> Self {
        Collapse {
            style: CollapseStyle::Clip,
            mass_kg: COLLAPSE_MASS_KG,
            push: COLLAPSE_PUSH,
        }
    }
}

impl Collapse {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "character.collapse.mass_kg",
            self.mass_kg,
            COLLAPSE_MASS_MIN_KG,
            COLLAPSE_MASS_MAX_KG,
            " kg",
        )?;
        ctx.range(
            "character.collapse.push",
            self.push,
            0.0,
            COLLAPSE_PUSH_MAX,
            "",
        )
    }
}

/// What a body lies on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiesOn {
    /// Its belly.
    Prone,
    /// Its back.
    #[default]
    Supine,
    /// Its side.
    Side,
}

impl LiesOn {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            LiesOn::Prone => "prone",
            LiesOn::Supine => "supine",
            LiesOn::Side => "side",
        }
    }
}

/// Where a kept world has the body of a character that is down lie (`character.lies`):
/// `sim.stop {keep: true}` writes it, a start lays the body there again, at rest. While the
/// world plays it is the run's state and the document has none of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lies {
    /// The fall: the name of the clip whose last key is the pose it lies in, or of the
    /// engine's own (`fall_back`, `fall_front`, `fall_left`, `fall_right`, `slump`). A file
    /// that keeps no name has the engine's own, named again by where its head lies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall: Option<String>,
    /// What it lies on.
    pub on: LiesOn,
    /// The middle of its box, world metres.
    pub at: [f64; 3],
    /// How the box is turned: a unit quaternion `[x, y, z, w]`; its +Y runs from the sole to
    /// the crown, its -Z out of the chest.
    pub rotation: [f64; 4],
    /// The box: across the body, sole to crown, back to chest, metres.
    pub size: [f64; 3],
}

impl Lies {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for v in self.at {
            ctx.range(
                "character.lies.at",
                v,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                " metres",
            )?;
        }
        for v in self.size {
            ctx.range(
                "character.lies.size",
                v,
                FALL_BOX_MIN_M,
                FALL_BOX_MAX_M,
                " metres",
            )?;
        }
        let long: f64 = self.rotation.iter().map(|v| v * v).sum();
        if !(long.is_finite() && (long - 1.0).abs() <= UNIT_ERROR) {
            return Err(ctx.invalid(
                "character.lies.rotation",
                format!("{:?}", self.rotation),
                "it must be a unit quaternion [x, y, z, w]; take `lies` off the character to \
                 have it fall where it stands",
            ));
        }
        Ok(())
    }
}

/// A side of a body: where the hit that downed it came from, or where its head goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodySide {
    Front,
    Back,
    Left,
    Right,
}

impl BodySide {
    /// Every side, in the order they are named.
    pub const ALL: [BodySide; 4] = [
        BodySide::Front,
        BodySide::Back,
        BodySide::Left,
        BodySide::Right,
    ];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            BodySide::Front => "front",
            BodySide::Back => "back",
            BodySide::Left => "left",
            BodySide::Right => "right",
        }
    }

    /// The other side of the body.
    pub fn opposite(self) -> BodySide {
        match self {
            BodySide::Front => BodySide::Back,
            BodySide::Back => BodySide::Front,
            BodySide::Left => BodySide::Right,
            BodySide::Right => BodySide::Left,
        }
    }
}

/// The stance a fall begins in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FallStance {
    Stand,
    Crouch,
    Prone,
}

/// What a model's file says of a clip that is a fall, with what the host measured of its last
/// key. The simulation chooses among a model's falls and lays the body by the box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipFall {
    /// The stances it begins in.
    pub stance: Vec<FallStance>,
    /// The sides a hit it answers comes from.
    pub hit_from: Vec<BodySide>,
    /// Whether it is for a body that was moving; `None`: either.
    pub moving: Option<bool>,
    /// Where the head goes.
    pub head: BodySide,
    /// What the body lies on at the end.
    pub lies: LiesOn,
    /// When the body has reached the ground, seconds from the start.
    pub down_s: f64,
    /// The box around the body in the last key: across it, sole to crown, back to chest,
    /// metres, at the model's own scale; `None` where it could not be measured: the box of the
    /// engine's own fall.
    pub size: Option<[f64; 3]>,
}

impl ClipFall {
    /// Whether its numbers are a fall: what is kept of what the host handed over.
    pub fn is_valid(&self) -> bool {
        (FALL_DOWN_MIN_S..=FALL_DOWN_MAX_S).contains(&self.down_s)
            && self
                .size
                .iter()
                .flatten()
                .all(|v| (FALL_BOX_MIN_M..=FALL_BOX_MAX_M).contains(v))
            && !self.stance.is_empty()
            && !self.hit_from.is_empty()
    }
}

impl Character {
    /// The block a new character of the engine's own gets: it falls when it goes down.
    pub fn falling() -> Character {
        Character {
            collapse: Some(Collapse::default()),
            ..Character::default()
        }
    }
}
