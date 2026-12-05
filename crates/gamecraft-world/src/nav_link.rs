//! Off-mesh links: the `nav_link` component and the kinds of a link
//! (`docs/design/navigation.md`, *Off-mesh links*).
//!
//! **The recipe** is two points, a kind and whether it goes both ways: `{"type": "nav_link",
//! "kind": "ladder", "from": [0, 0, 0], "to": [0, 3, -0.5], "both_ways": true}` climbs a
//! ladder from the entity's own position to 3 m above it and half a metre north, and back down;
//! `"kind": "vault"` with `"both_ways": false` is a one-way vault over a fence, from `from` to
//! `to`. Each point is the entity's position plus an offset in its frame (as a cable's ends are,
//! [`Cable`]), so a link follows the entity it is on and a prefab can carry one. A `drop` is
//! never a component: the mesh finds a jump down at every ledge an agent can drop from.
//!
//! **Nothing else is stored.** Where a link is on the mesh follows from the points
//! ([`NavLink::placed`]): the navigation mesh snaps `from` to the walkable ground it starts on
//! and looks for `to` on the ground it lands on, and says so when it cannot
//! (`gamecraft_nav::tile::RejectedLink`). A link that is not placed is kept in the document
//! and listed with its reason by `nav.links`.
//!
//! A link is data for the navigation mesh only: it collides with nothing, and no ray, line of
//! sight or projectile hits it. A character crosses one because its behaviour walks the mesh
//! and writes the matching input (`docs/design/navigation.md`, *The walk*).

use crate::error::Ctx;
use crate::limits::{MAX_COORDINATE_M, NAV_LINK_LENGTH_MAX_M};
use crate::{Entity, WorldError};
use serde::{Deserialize, Serialize};

/// What a way crosses where nobody walks: a jump down, a ladder or a vault. The kind of a
/// link of the navigation mesh (`docs/design/navigation.md`, *Off-mesh links*); a `nav_link`
/// component is a `ladder` or a `vault`, and a `drop` is found by the mesh at ledges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// A jump down from a ledge, at most the agent's `max_drop_m`: the character walks off and
    /// falls. One way: down.
    Drop,
    /// A ladder: the character climbs along the link at a ladder's speed, up or down.
    Ladder,
    /// A vault over an obstacle, as the vault mechanic takes it: the character presses `vault`
    /// at the link's start and lands beyond.
    Vault,
    /// A door ([`crate::door`]): the mesh places one through every doorway a `door` entity
    /// fills, both ways, and a character crosses it when the door is unlocked or it holds the
    /// key; it opens the door at the link's start, waits for the swing and walks through.
    /// Never a `nav_link` component's kind and never in `character.can`: a door is crossed
    /// by whoever may open it.
    Door,
}

impl LinkKind {
    /// Every kind, in the order the answers list them.
    pub const ALL: [LinkKind; 4] = [
        LinkKind::Drop,
        LinkKind::Ladder,
        LinkKind::Vault,
        LinkKind::Door,
    ];

    /// The kinds a `nav_link` component may have, as its validation names them.
    pub const DECLARED: [&'static str; 2] = ["ladder", "vault"];

    /// The kind's place in [`LinkKind::ALL`], for hashes and bits.
    pub const fn index(self) -> u8 {
        match self {
            LinkKind::Drop => 0,
            LinkKind::Ladder => 1,
            LinkKind::Vault => 2,
            LinkKind::Door => 3,
        }
    }

    /// The name, as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            LinkKind::Drop => "drop",
            LinkKind::Ladder => "ladder",
            LinkKind::Vault => "vault",
            LinkKind::Door => "door",
        }
    }

    /// The kind of its name, `None` for any other text.
    pub fn parse(name: &str) -> Option<LinkKind> {
        Self::ALL.iter().copied().find(|k| k.name() == name)
    }
}

/// The offset of a point a component does not give: the entity's own position.
fn default_offset() -> [f64; 3] {
    [0.0; 3]
}

/// The default of a flag that is on ([`NavLink::both_ways`]).
fn default_true() -> bool {
    true
}

/// Bit equality: only the exact default (`true`) is left out, so `false` reads back the same
/// and a world that never turns the flag off keeps its text.
fn is_true(v: &bool) -> bool {
    *v
}

/// An off-mesh link: two points, a kind and whether it goes both ways (the crate docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavLink {
    /// What crosses it: `ladder` or `vault`. A `drop` is refused: the mesh finds those; so is
    /// `door`: a door is a `door` component.
    pub kind: LinkKind,
    /// Where the link starts: an offset `[x, y, z]` in metres from the entity's position, in
    /// its frame (as a cable's `from`), each within ±1000000. The mesh snaps it to the
    /// walkable ground it lies on, within a metre. Default `[0, 0, 0]`.
    #[serde(default = "default_offset")]
    pub from: [f64; 3],
    /// Where it ends: an offset in the entity's frame, as `from`, on the ground the character
    /// lands on (a ladder's top, the far side of a fence). The two points must not be the same
    /// by their data, and at most [`NAV_LINK_LENGTH_MAX_M`] apart.
    #[serde(default = "default_offset")]
    pub to: [f64; 3],
    /// The link can be taken both ways, `from` to `to` and back. Default true; written only
    /// when it is false (a one-way vault, a ladder that is only climbed down).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub both_ways: bool,
}

impl NavLink {
    /// A link of `kind` from the offset `from` to the offset `to` of its own entity, both
    /// ways.
    pub fn between(kind: LinkKind, from: [f64; 3], to: [f64; 3]) -> NavLink {
        NavLink {
            kind,
            from,
            to,
            both_ways: true,
        }
    }

    /// The link placed on `entity`: its two points in world metres, the offsets scaled along
    /// the entity's own axes and turned as the entity is (as [`Cable::placed`] places a
    /// cable's ends). `None` when a point is not a finite number within 1000000 m of the
    /// origin on every axis: the link cannot be placed.
    pub fn placed(&self, entity: &Entity) -> Option<PlacedLink> {
        Some(PlacedLink {
            from: crate::cable::offset_in_frame(entity, self.from)?,
            to: crate::cable::offset_in_frame(entity, self.to)?,
        })
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.kind == LinkKind::Drop {
            return Err(ctx.invalid(
                "nav_link.kind",
                "drop",
                "a nav_link is a ladder or a vault; a jump down is found by the navigation \
                 mesh at every ledge an agent can drop from (its max_drop_m)",
            ));
        }
        if self.kind == LinkKind::Door {
            return Err(ctx.invalid(
                "nav_link.kind",
                "door",
                "a nav_link is a ladder or a vault; a door is a `door` component on the entity \
                 that fills the doorway, and the mesh places its link itself",
            ));
        }
        for (name, offset) in [("nav_link.from", &self.from), ("nav_link.to", &self.to)] {
            for (axis, &v) in offset.iter().enumerate() {
                ctx.range(
                    || format!("{name}[{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        if self.from == self.to {
            return Err(ctx.invalid(
                "nav_link.to",
                format!("[{}, {}, {}]", self.to[0], self.to[1], self.to[2]),
                "both ends of the link would be the same point; give `to` an offset in metres \
                 from the entity (in its frame): a ladder's top, the far side of a fence",
            ));
        }
        let (dx, dy, dz) = (
            self.to[0] - self.from[0],
            self.to[1] - self.from[1],
            self.to[2] - self.from[2],
        );
        let length = (dx * dx + dy * dy + dz * dz).sqrt();
        if !(length.is_finite() && length <= NAV_LINK_LENGTH_MAX_M) {
            return Err(ctx.invalid(
                "nav_link.to",
                format!("{length:.1} m from nav_link.from"),
                format!(
                    "the two ends of a link are at most {NAV_LINK_LENGTH_MAX_M} m apart: a \
                     ladder, a fence, not a way across the world"
                ),
            ));
        }
        Ok(())
    }
}

/// A link placed on its entity: where its two points are, world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedLink {
    /// Where it starts.
    pub from: [f64; 3],
    /// Where it ends.
    pub to: [f64; 3],
}
