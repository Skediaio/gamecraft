//! Gear worn by a character (`docs/design/skeleton.md`, *Gear slots and layers*;
//! `docs/design/characters.md`, *Gear on the wearer*).
//!
//! The worn list is `model.wears`: a plain list of [`Worn`] items in the order they were put on,
//! each the item of the gear table (`slot`, `layer`, `mesh`, `mount`, `hides`, `covers`,
//! `provides_sockets`, `wants_variant`, `first_person`, and the `variants` a higher layer may
//! ask for), the same names a pack's `items.json` uses, so an item of a pack is copied in as it
//! is (its other keys are ignored). [`resolve`] applies the rules of the table to the list: one
//! item per slot, the layers in order, what a higher layer covers dropped from a lower one, the
//! variant a higher layer asks for put in its place, and the body regions every item hides as
//! one set. A pure function of the list; nothing of it is derived data to store. The inventory
//! (`worn: true` on a container slot) will fill the same list later.
//!
//! # Layers hide what they cover (2026-12-08)
//!
//! The regions an item names in `hides` are not drawn in the body (as before, by the names of
//! its nodes) **nor in any item of a lower layer**: a triangle of a skinned mesh lies in the
//! region ([`REGIONS`]) whose joints weigh most over its corners ([`triangle_regions`]), and
//! [`Regions::hides`] decides whether a layer above it covers that region ([`Resolved`]). An
//! item whose `layer` is 0 takes the usual layer of its slot ([`default_layer`]). Render-only:
//! nothing of it is in a document or a hash.

use crate::error::Ctx;
use crate::model::is_model_path;
use crate::{WorldError, attachments::SOCKET_PREFIX, attachments::is_socket_name};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Most items one character wears.
pub const MAX_WORN: usize = 32;
/// Most characters of a slot, an id or a variant name.
pub const MAX_NAME_CHARS: usize = 64;
/// Most names in one of an item's lists (regions hidden, sockets covered or provided, variants).
pub const MAX_LISTED: usize = 32;
/// The largest layer.
pub const MAX_LAYER: u32 = 1000;
/// The mount of a skinned item: the wearer's skeleton, not a socket.
pub const SKELETON: &str = "skeleton";

/// Influences a vertex carries, as the reader of skins keeps them (`gamecraft_project::skin`).
pub const INFLUENCES: usize = 4;

/// A body region of the canonical skeleton (`docs/design/skeleton.md`, *Body regions*): what
/// an item names in `hides`, and where the triangles of a skinned mesh lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// Its name, as the mannequin's node of the region is named.
    pub name: &'static str,
    /// The canonical joints whose vertices lie in it (`tools/characters/canonical-humanoid.json`).
    pub joints: &'static [&'static str],
}

/// The sixteen body regions, in the order the mannequin's script numbers them.
pub const REGIONS: [Region; 16] = [
    Region {
        name: "body_head",
        joints: &["head", "eyes"],
    },
    Region {
        name: "body_neck",
        joints: &["neck_01", "neck_02", "neck_03"],
    },
    Region {
        name: "body_torso",
        joints: &[
            "spine_01",
            "spine_02",
            "spine_03",
            "spine_04",
            "spine_05",
            "clavicle_l",
            "clavicle_r",
        ],
    },
    Region {
        name: "body_pelvis",
        joints: &["root", "pelvis"],
    },
    Region {
        name: "body_upperarm_l",
        joints: &["upperarm_l", "upperarm_twist_01_l"],
    },
    Region {
        name: "body_upperarm_r",
        joints: &["upperarm_r", "upperarm_twist_01_r"],
    },
    Region {
        name: "body_forearm_l",
        joints: &["lowerarm_l", "lowerarm_twist_01_l"],
    },
    Region {
        name: "body_forearm_r",
        joints: &["lowerarm_r", "lowerarm_twist_01_r"],
    },
    Region {
        name: "body_hand_l",
        joints: &[
            "hand_l",
            "thumb_01_l",
            "thumb_02_l",
            "thumb_03_l",
            "index_metacarpal_l",
            "index_01_l",
            "index_02_l",
            "index_03_l",
            "middle_metacarpal_l",
            "middle_01_l",
            "middle_02_l",
            "middle_03_l",
            "ring_metacarpal_l",
            "ring_01_l",
            "ring_02_l",
            "ring_03_l",
            "pinky_metacarpal_l",
            "pinky_01_l",
            "pinky_02_l",
            "pinky_03_l",
        ],
    },
    Region {
        name: "body_hand_r",
        joints: &[
            "hand_r",
            "thumb_01_r",
            "thumb_02_r",
            "thumb_03_r",
            "index_metacarpal_r",
            "index_01_r",
            "index_02_r",
            "index_03_r",
            "middle_metacarpal_r",
            "middle_01_r",
            "middle_02_r",
            "middle_03_r",
            "ring_metacarpal_r",
            "ring_01_r",
            "ring_02_r",
            "ring_03_r",
            "pinky_metacarpal_r",
            "pinky_01_r",
            "pinky_02_r",
            "pinky_03_r",
        ],
    },
    Region {
        name: "body_thigh_l",
        joints: &["thigh_l", "thigh_twist_01_l"],
    },
    Region {
        name: "body_thigh_r",
        joints: &["thigh_r", "thigh_twist_01_r"],
    },
    Region {
        name: "body_shin_l",
        joints: &["calf_l", "calf_twist_01_l"],
    },
    Region {
        name: "body_shin_r",
        joints: &["calf_r", "calf_twist_01_r"],
    },
    Region {
        name: "body_foot_l",
        joints: &["foot_l", "ball_l"],
    },
    Region {
        name: "body_foot_r",
        joints: &["foot_r", "ball_r"],
    },
];

/// The index of the region `name` names; `None` for a name that is no region.
pub fn region_index(name: &str) -> Option<u8> {
    REGIONS
        .iter()
        .position(|r| r.name == name)
        .and_then(|i| u8::try_from(i).ok())
}

/// The region whose name is nearest to `name` by edit distance, when one is near enough to be
/// a misspelling of it (within a third of the longer name, at least two edits) or one holds
/// the other; `None` when nothing is close. For a sentence that names the nearest one.
pub fn nearest_region(name: &str) -> Option<&'static str> {
    let wanted: Vec<char> = name.chars().collect();
    if wanted.len() > MAX_NAME_CHARS {
        return None;
    }
    REGIONS
        .iter()
        .map(|r| r.name)
        .filter_map(|candidate| {
            let d = edit_distance(&wanted, candidate);
            let limit = (wanted.len().max(candidate.len()) / 3).max(2);
            let holds = wanted.len() >= 3 && (candidate.contains(name) || name.contains(candidate));
            (d <= limit || holds).then_some((d, candidate))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, candidate)| candidate)
}

/// The Levenshtein distance between `a` and the region name `b`, in characters. Bounded by
/// the lengths (a name is at most [`MAX_NAME_CHARS`]).
fn edit_distance(a: &[char], b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut row: Vec<usize> = Vec::with_capacity(previous.len());
        row.push(i + 1);
        for (diagonal, cb) in previous.iter().zip(&b) {
            let left = row.last().copied().unwrap_or(usize::MAX - 1);
            let up = previous.get(row.len()).copied().unwrap_or(usize::MAX - 1);
            let cost = diagonal + usize::from(ca != cb);
            row.push(cost.min(up + 1).min(left + 1));
        }
        previous = row;
    }
    previous.last().copied().unwrap_or(0)
}

/// The region the canonical joint `name` lies in: `body_torso` for `spine_03`, `body_hand_l`
/// for `index_02_l`; `None` for a joint the table does not name.
pub fn region_of_joint(name: &str) -> Option<u8> {
    REGIONS.iter().enumerate().find_map(|(i, r)| {
        r.joints
            .contains(&name)
            .then(|| u8::try_from(i).ok())
            .flatten()
    })
}

/// A set of body regions, a bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Regions(u32);

impl Regions {
    /// No region.
    pub const NONE: Self = Self(0);

    /// The region `name` names; [`Self::NONE`] for a name that is no region.
    pub fn named(name: &str) -> Self {
        region_index(name).map_or(Self::NONE, |i| Self(1 << i))
    }

    /// Every region the `names` name; a name that is no region adds nothing.
    pub fn all_named<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        names
            .into_iter()
            .fold(Self::NONE, |all, name| all.union(Self::named(name)))
    }

    /// Whether no region is in the set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The regions of both sets.
    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether `region` (an index into [`REGIONS`]) is in the set.
    pub fn contains(self, region: u8) -> bool {
        self.0 & (1 << region) != 0
    }

    /// Whether the sets share a region.
    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// The names of the regions in the set, in the order of [`REGIONS`].
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        REGIONS.iter().enumerate().filter_map(move |(i, r)| {
            u8::try_from(i)
                .ok()
                .filter(|i| self.contains(*i))
                .map(|_| r.name)
        })
    }

    /// Whether a triangle that lies in `region` ([`triangle_regions`]) is left out under this
    /// set: a region the set holds, never a triangle of no region (a rigid part, a joint the
    /// table does not name). The one place that decides what a layer hides.
    pub fn hides(self, region: Option<u8>) -> bool {
        region.is_some_and(|region| self.contains(region))
    }
}

/// The region of each triangle of a skinned primitive, `None` where no joint of the table
/// weighs on it: over the triangle's three corners the weights are summed per region, and the
/// region with the most wins (the lowest index on a tie), as `tools/characters/base_body.py`
/// splits a body. A palette row's region is that of the canonical joint it follows (`names`:
/// what the rig check gives for each row, a joint map applied and an extra joint following its
/// nearest canonical ancestor); a row the table does not name weighs for nothing. A corner the
/// lists do not both hold, a weight that is not a finite number or not positive, and a
/// triangle the index list cuts short put the triangle in no region: it is drawn.
pub fn triangle_regions(
    names: &[String],
    joints: &[[u16; INFLUENCES]],
    weights: &[[f32; INFLUENCES]],
    indices: &[u32],
) -> Vec<Option<u8>> {
    let mut out = Vec::with_capacity(indices.len() / 3);
    // The influences of one triangle, as (region, weight).
    let mut influences: Vec<(u8, f32)> = Vec::with_capacity(3 * INFLUENCES);
    for triangle in indices.as_chunks::<3>().0 {
        influences.clear();
        let mut whole = true;
        for corner in triangle {
            let at = usize::try_from(*corner).unwrap_or(usize::MAX);
            let (Some(row), Some(w)) = (joints.get(at), weights.get(at)) else {
                whole = false;
                break;
            };
            for (joint, weight) in row.iter().zip(w.iter()) {
                let weight = *weight;
                if weight.is_finite()
                    && weight > 0.0
                    && let Some(region) = names
                        .get(usize::from(*joint))
                        .and_then(|name| region_of_joint(name))
                {
                    influences.push((region, weight));
                }
            }
        }
        if !whole {
            out.push(None);
            continue;
        }
        let mut best: Option<(u8, f32)> = None;
        for &(region, _) in &influences {
            // In the order of the influences, so the sum is the same on every run.
            let total: f32 = influences
                .iter()
                .filter_map(|(of, w)| (*of == region).then_some(*w))
                .sum();
            if best.is_none_or(|(b, w)| total > w || (total == w && region < b)) {
                best = Some((region, total));
            }
        }
        out.push(best.map(|(region, _)| region));
    }
    out
}

/// The usual layer of a slot (`docs/design/skeleton.md`, *Gear slots and layers*): what an
/// item in `slot` has where it says none. 0 for a slot the table does not name.
pub fn default_layer(slot: &str) -> u32 {
    DEFAULT_LAYERS
        .iter()
        .find(|(named, _)| *named == slot)
        .map_or(0, |(_, layer)| *layer)
}

/// The usual layer of each slot of the gear table.
const DEFAULT_LAYERS: &[(&str, u32)] = &[
    ("uniform_bottom", 10),
    ("uniform_top", 20),
    ("gloves", 30),
    ("boots", 30),
    ("face", 30),
    ("eyewear", 40),
    ("armour", 40),
    ("headset", 45),
    ("chest_rig", 50),
    ("helmet", 50),
    ("backpack", 60),
    ("nvg", 60),
];

/// Whether an item is drawn in the first person: `both`, or `third_only` (a helmet, a face
/// covering: not drawn through the wearer's own eyes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstPerson {
    /// Drawn in both views. The default.
    #[default]
    Both,
    /// Drawn in the third person only.
    ThirdOnly,
}

/// One item a character wears.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Worn {
    /// The item's model, a path inside a pack's `assets/` folder ending in `.glb` or `.gltf`:
    /// a **skinned** item has a skin on the canonical skeleton (the wearer's palette moves it),
    /// a **rigid** one has none and follows the joint of its `mount` socket.
    pub mesh: String,
    /// The item's id in its pack, for a message and a command to name it. Default empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The slot it is worn in (`uniform_top`, `armour`, `helmet`, ...): a character wears at
    /// most one item per slot; an empty slot is any number of unslotted items. Default empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub slot: String,
    /// Its layer, 0 to [`MAX_LAYER`]: a higher layer covers a lower one (the regions of the
    /// lower one it `hides` are not drawn). An item whose layer is 0 takes the usual layer of
    /// its slot ([`default_layer`]: [`Worn::layer_of`]). Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub layer: u32,
    /// Where it is mounted: `skeleton` (the default, a skinned item) or a socket of the
    /// wearer's model, `socket_head` or `head`.
    #[serde(default = "skeleton", skip_serializing_if = "is_skeleton")]
    pub mount: String,
    /// The body regions (`body_torso`, ...) it hides fully: not drawn while it is worn, in the
    /// body and in every item of a lower layer (a triangle lies in the region whose joints
    /// weigh most on it), a union over everything worn. Every name is a region of [`REGIONS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hides: Vec<String>,
    /// The sockets it covers: an item of a lower layer mounted on one is not worn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covers: Vec<String>,
    /// The sockets its own model provides (a helmet's `socket_nvg`), for what is worn on them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provides_sockets: Vec<String>,
    /// The variant it asks of the item in another slot of a lower layer, by slot: the OTV
    /// asks `uniform_top` for `deflated`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wants_variant: BTreeMap<String, String>,
    /// The meshes of its variants by name, what a higher layer's `wants_variant` swaps in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variants: BTreeMap<String, String>,
    /// Whether it is drawn in the first person.
    #[serde(default, skip_serializing_if = "is_both")]
    pub first_person: FirstPerson,
}

fn skeleton() -> String {
    SKELETON.to_string()
}

fn is_skeleton(mount: &String) -> bool {
    mount == SKELETON
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

fn is_both(v: &FirstPerson) -> bool {
    *v == FirstPerson::Both
}

/// A socket's name without its `socket_` prefix: `socket_head` and `head` name one socket.
pub fn socket_of(name: &str) -> &str {
    name.strip_prefix(SOCKET_PREFIX).unwrap_or(name)
}

impl Worn {
    /// The item that wears the model `mesh` on the skeleton, in no slot, at layer 0.
    pub fn of(mesh: impl Into<String>) -> Worn {
        Worn {
            mesh: mesh.into(),
            id: String::new(),
            slot: String::new(),
            layer: 0,
            mount: skeleton(),
            hides: Vec::new(),
            covers: Vec::new(),
            provides_sockets: Vec::new(),
            wants_variant: BTreeMap::new(),
            variants: BTreeMap::new(),
            first_person: FirstPerson::Both,
        }
    }

    /// Whether it is mounted on the skeleton and not on a socket.
    pub fn on_skeleton(&self) -> bool {
        self.mount == SKELETON
    }

    /// The socket it is mounted on, without the prefix; `None` for the skeleton.
    pub fn socket(&self) -> Option<&str> {
        (!self.on_skeleton()).then(|| socket_of(&self.mount))
    }

    /// The layer it is worn at: its own, else the usual layer of its slot
    /// ([`default_layer`]) where it says none.
    pub fn layer_of(&self) -> u32 {
        if self.layer > 0 {
            self.layer
        } else {
            default_layer(&self.slot)
        }
    }

    /// The body regions it covers: those its `hides` names (a name that is no region, which
    /// validation refuses, adds nothing here).
    pub fn regions(&self) -> Regions {
        Regions::all_named(self.hides.iter().map(String::as_str))
    }

    /// What it is called in a sentence: its id, else its mesh.
    pub fn name(&self) -> &str {
        if self.id.is_empty() {
            &self.mesh
        } else {
            &self.id
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        let bad_path = |what: &str, path: &str| {
            let shown: String = path.chars().take(80).collect();
            ctx.invalid(
                format!("{field}.{what}"),
                format!("{shown:?}"),
                "it must be a path inside the pack's assets/ folder ending in .glb or .gltf, \
                 such as \"gear/helmet.glb\"",
            )
        };
        if !is_model_path(&self.mesh) {
            return Err(bad_path("mesh", &self.mesh));
        }
        let name = |what: &str, value: &str, empty_ok: bool| {
            let fine = (empty_ok || !value.is_empty())
                && value.chars().count() <= MAX_NAME_CHARS
                && !value.chars().any(char::is_control);
            fine.then_some(()).ok_or_else(|| {
                let shown: String = value.chars().take(MAX_NAME_CHARS + 8).collect();
                ctx.invalid(
                    format!("{field}.{what}"),
                    format!("{shown:?}"),
                    format!(
                        "it must be 1 to {MAX_NAME_CHARS} characters with no control character"
                    ),
                )
            })
        };
        name("id", &self.id, true)?;
        name("slot", &self.slot, true)?;
        if self.layer > MAX_LAYER {
            return Err(ctx.invalid(
                format!("{field}.layer"),
                self.layer,
                format!("it must be a whole number from 0 to {MAX_LAYER}"),
            ));
        }
        if !self.on_skeleton() && !is_socket_name(socket_of(&self.mount)) {
            return Err(ctx.invalid(
                format!("{field}.mount"),
                format!("{:?}", self.mount.chars().take(80).collect::<String>()),
                "it must be `skeleton` or the name of a socket of the wearer's model, such as \
                 \"socket_head\" (1 to 64 ASCII letters, digits, `-` and `_`)",
            ));
        }
        for (what, list) in [
            ("hides", &self.hides),
            ("covers", &self.covers),
            ("provides_sockets", &self.provides_sockets),
        ] {
            if list.len() > MAX_LISTED {
                return Err(ctx.invalid(
                    format!("{field}.{what}"),
                    format!("{} names", list.len()),
                    format!("it must hold at most {MAX_LISTED}"),
                ));
            }
            for (i, n) in list.iter().enumerate() {
                name(&format!("{what}[{i}]"), n, false)?;
            }
        }
        // A hidden region is a body region by name; a typo names the nearest one.
        for (i, n) in self.hides.iter().enumerate() {
            if region_index(n).is_none() {
                let nearest = match nearest_region(n) {
                    Some(near) => format!("; the nearest is `{near}`"),
                    None => String::new(),
                };
                let shown: String = n.chars().take(MAX_NAME_CHARS + 8).collect();
                let known: Vec<&str> = REGIONS.iter().map(|r| r.name).collect();
                return Err(ctx.invalid(
                    format!("{field}.hides[{i}]"),
                    format!("{shown:?}"),
                    format!(
                        "it must be a body region of the canonical skeleton, one of {}{nearest}",
                        known.join(", ")
                    ),
                ));
            }
        }
        if self.wants_variant.len() > MAX_LISTED || self.variants.len() > MAX_LISTED {
            return Err(ctx.invalid(
                format!("{field}.variants"),
                format!(
                    "{} variants",
                    self.variants.len().max(self.wants_variant.len())
                ),
                format!("`variants` and `wants_variant` must each hold at most {MAX_LISTED}"),
            ));
        }
        for (slot, variant) in &self.wants_variant {
            name(&format!("wants_variant.{slot}"), slot, false)?;
            name(&format!("wants_variant.{slot}"), variant, false)?;
        }
        for (variant, mesh) in &self.variants {
            name(&format!("variants.{variant}"), variant, false)?;
            if !is_model_path(mesh) {
                return Err(bad_path(&format!("variants.{variant}"), mesh));
            }
        }
        Ok(())
    }
}

/// Checks a character's worn list: at most [`MAX_WORN`] items, each valid.
pub(crate) fn validate(wears: &[Worn], ctx: Ctx) -> Result<(), WorldError> {
    if wears.len() > MAX_WORN {
        return Err(ctx.invalid(
            "model.wears",
            format!("{} items", wears.len()),
            format!("it must hold at most {MAX_WORN} items"),
        ));
    }
    for (i, w) in wears.iter().enumerate() {
        w.validate(ctx, &format!("model.wears[{i}]"))?;
    }
    Ok(())
}

/// One item that is worn after the rules, with the mesh it is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<'a> {
    /// Its place in the worn list.
    pub index: usize,
    /// The item.
    pub worn: &'a Worn,
    /// The mesh to draw: the item's own, or its variant when a higher layer asked for one.
    pub mesh: &'a str,
    /// The layer it is worn at: its own, else its slot's usual one ([`Worn::layer_of`]).
    pub layer: u32,
    /// The body regions it covers ([`Worn::regions`]): not drawn below it.
    pub regions: Regions,
    /// The regions of it that items of a higher layer cover: its triangles there are not
    /// drawn ([`triangle_regions`], [`Regions::hides`]). Nothing covers it at its own layer.
    pub hidden: Regions,
}

/// What a worn list comes to ([`resolve`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved<'a> {
    /// The items that are worn, the lowest layer first (the list's order within a layer).
    pub items: Vec<Item<'a>>,
    /// The body regions hidden: the union over the items worn, as they named them (the names
    /// of the body's own nodes).
    pub hides: BTreeSet<&'a str>,
    /// The same as a set of regions ([`Regions`]): what the body is not drawn in.
    pub regions: Regions,
    /// What was wrong, as sentences: an item whose slot is taken, a variant that is not
    /// there.
    pub problems: Vec<String>,
}

/// Applies the rules of the gear table to `wears`: a slot holds one item (the first in the
/// list; a later one is dropped and said), items go from the lowest layer up (an item's own,
/// else its slot's usual one), an item of a lower layer mounted on a socket a higher item
/// covers is dropped, the variant a higher layer's `wants_variant` names replaces the mesh of
/// the lower item in that slot (said when the item has no such variant), `hides` is the union
/// of what the items worn hide, and of each item the regions items of a **higher** layer cover
/// are not drawn ([`Item::hidden`]: equal layers both draw).
pub fn resolve(wears: &[Worn]) -> Resolved<'_> {
    let mut problems = Vec::new();
    let mut slots: BTreeMap<&str, &Worn> = BTreeMap::new();
    let mut kept: Vec<(usize, &Worn)> = Vec::new();
    for (index, w) in wears.iter().enumerate() {
        if !w.slot.is_empty() {
            if let Some(first) = slots.get(w.slot.as_str()) {
                problems.push(format!(
                    "`{}` is not worn: slot `{}` already holds `{}`",
                    w.name(),
                    w.slot,
                    first.name()
                ));
                continue;
            }
            slots.insert(&w.slot, w);
        }
        kept.push((index, w));
    }
    kept.sort_by_key(|(index, w)| (w.layer_of(), *index));
    // What a higher layer covers is not worn on a lower one.
    let covering: Vec<(u32, &str)> = kept
        .iter()
        .flat_map(|(_, w)| w.covers.iter().map(|s| (w.layer_of(), socket_of(s))))
        .collect();
    kept.retain(|(_, w)| {
        w.socket().is_none_or(|socket| {
            !covering
                .iter()
                .any(|(layer, covered)| *layer > w.layer_of() && *covered == socket)
        })
    });
    // The variants a higher layer asks of the one below.
    let mut meshes: BTreeMap<usize, &str> = BTreeMap::new();
    for (_, asking) in &kept {
        for (slot, variant) in &asking.wants_variant {
            let Some((index, below)) = kept
                .iter()
                .find(|(_, w)| w.slot == *slot && w.layer_of() < asking.layer_of())
            else {
                continue;
            };
            if meshes.contains_key(index) {
                continue;
            }
            match below.variants.get(variant) {
                Some(mesh) => {
                    meshes.insert(*index, mesh.as_str());
                }
                None => problems.push(format!(
                    "`{}` asks `{}` for its variant `{variant}`, which it does not have",
                    asking.name(),
                    below.name()
                )),
            }
        }
    }
    let hides = kept
        .iter()
        .flat_map(|(_, w)| w.hides.iter().map(String::as_str))
        .collect();
    // What a higher layer covers is not drawn below it: for each item, the regions of the
    // items worn above it (equal layers both draw).
    let items: Vec<Item> = kept
        .iter()
        .map(|(index, worn)| {
            let layer = worn.layer_of();
            // An item is at its own layer, so it never covers itself; an equal layer does not
            // either: both draw.
            let hidden = kept.iter().fold(Regions::NONE, |all, (_, above)| {
                if above.layer_of() > layer {
                    all.union(above.regions())
                } else {
                    all
                }
            });
            Item {
                index: *index,
                worn,
                mesh: meshes.get(index).copied().unwrap_or(&worn.mesh),
                layer,
                regions: worn.regions(),
                hidden,
            }
        })
        .collect();
    Resolved {
        regions: items
            .iter()
            .fold(Regions::NONE, |all, item| all.union(item.regions)),
        items,
        hides,
        problems,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// An item as a pack's `items.json` writes it: the keys the list knows are read, the
    /// others (`kind`, `budget_triangles`, `kit`, `held_view`) are ignored.
    fn item(value: serde_json::Value) -> Worn {
        serde_json::from_value(value).expect("an item reads")
    }

    fn kit() -> Vec<Worn> {
        vec![
            item(
                json!({"id": "trousers", "slot": "uniform_bottom", "layer": 10, "kind": "skinned",
                "mesh": "gear/trousers.glb", "mount": "skeleton",
                "hides": ["body_pelvis", "body_thigh_l"], "budget_triangles": 9000}),
            ),
            item(
                json!({"id": "coat", "slot": "uniform_top", "layer": 20, "mesh": "gear/coat.glb",
                "hides": ["body_torso", "body_upperarm_l"],
                "variants": {"deflated": "gear/coat-deflated.glb"}}),
            ),
            item(
                json!({"id": "otv", "slot": "armour", "layer": 40, "mesh": "gear/vest.glb",
                "covers": ["socket_chest"], "wants_variant": {"uniform_top": "deflated"},
                "provides_sockets": ["socket_pouch_ifak"]}),
            ),
            item(
                json!({"id": "helmet", "slot": "helmet", "layer": 50, "kind": "rigid",
                "mesh": "gear/helmet.glb", "mount": "socket_head", "first_person": "third_only"}),
            ),
            item(
                json!({"id": "plate", "slot": "chest_rig", "layer": 5, "mesh": "gear/plate.glb",
                "mount": "socket_chest"}),
            ),
        ]
    }

    /// The rules of the table: layers in order, a covered socket drops the lower item mounted
    /// on it, the variant a higher layer asks for replaces the lower mesh, hides are a union.
    #[test]
    fn the_table_is_applied() {
        let wears = kit();
        let r = resolve(&wears);
        assert_eq!(r.problems, Vec::<String>::new());
        let ids: Vec<&str> = r.items.iter().map(|i| i.worn.id.as_str()).collect();
        assert_eq!(
            ids,
            ["trousers", "coat", "otv", "helmet"],
            "lowest layer first; the plate on the covered chest socket is dropped"
        );
        let coat = r.items.iter().find(|i| i.worn.id == "coat").unwrap();
        assert_eq!(
            coat.mesh, "gear/coat-deflated.glb",
            "the vest asks for `deflated`"
        );
        let vest = r.items.iter().find(|i| i.worn.id == "otv").unwrap();
        assert_eq!(vest.mesh, "gear/vest.glb");
        assert_eq!(
            r.hides.iter().copied().collect::<Vec<_>>(),
            [
                "body_pelvis",
                "body_thigh_l",
                "body_torso",
                "body_upperarm_l"
            ],
            "a union over everything worn"
        );
        let helmet = r.items.iter().find(|i| i.worn.id == "helmet").unwrap();
        assert_eq!(helmet.worn.first_person, FirstPerson::ThirdOnly);
        assert_eq!(helmet.worn.socket(), Some("head"));
        assert_eq!(coat.worn.socket(), None);
        // Without the vest the coat keeps its own mesh and the plate is worn.
        let mut bare = kit();
        bare.remove(2);
        let r = resolve(&bare);
        let coat = r.items.iter().find(|i| i.worn.id == "coat").unwrap();
        assert_eq!(coat.mesh, "gear/coat.glb");
        assert!(r.items.iter().any(|i| i.worn.id == "plate"));
    }

    /// A slot holds one item, the first of the list; a variant the item lacks is said.
    #[test]
    fn a_slot_holds_one_item_and_a_missing_variant_is_said() {
        let mut wears = kit();
        wears.push(item(
            json!({"id": "second_helmet", "slot": "helmet", "layer": 50,
            "mesh": "gear/other.glb"}),
        ));
        wears.get_mut(1).unwrap().variants.clear();
        let r = resolve(&wears);
        assert_eq!(r.problems.len(), 2, "{:?}", r.problems);
        assert!(
            r.problems[0].contains("`second_helmet` is not worn"),
            "{:?}",
            r.problems
        );
        assert!(r.problems[0].contains("slot `helmet` already holds `helmet`"));
        assert!(
            r.problems[1].contains("`otv` asks `coat` for its variant `deflated`"),
            "{:?}",
            r.problems
        );
        assert!(!r.items.iter().any(|i| i.worn.id == "second_helmet"));
    }

    /// The list is plain data: it round trips through the file as written, and a world
    /// without gear writes nothing.
    #[test]
    fn the_list_round_trips() {
        let wears = kit();
        let text = serde_json::to_string(&wears).unwrap();
        let back: Vec<Worn> = serde_json::from_str(&text).unwrap();
        assert_eq!(wears.len(), back.len());
        assert_eq!(back.first().map(|w| w.mount.as_str()), Some("skeleton"));
        let model = crate::Model::of("characters/body.glb");
        assert!(!serde_json::to_string(&model).unwrap().contains("wears"));
    }

    /// A bad item names the field and the value, and never panics.
    #[test]
    fn a_bad_item_is_refused_with_its_field() {
        let ctx = Ctx::WORLD;
        let mut w = Worn::of("gear/coat.glb");
        assert!(w.validate(ctx, "model.wears[0]").is_ok());
        w.mesh = "../etc/passwd".into();
        let e = w.validate(ctx, "model.wears[0]").unwrap_err().to_string();
        assert!(e.contains("model.wears[0].mesh"), "{e}");
        let mut w = Worn::of("gear/coat.glb");
        w.layer = MAX_LAYER + 1;
        assert!(
            w.validate(ctx, "model.wears[2]")
                .unwrap_err()
                .to_string()
                .contains("model.wears[2].layer")
        );
        let mut w = Worn::of("gear/coat.glb");
        w.mount = "socket bad".into();
        assert!(
            w.validate(ctx, "x")
                .unwrap_err()
                .to_string()
                .contains("x.mount")
        );
        let mut w = Worn::of("gear/coat.glb");
        w.hides = vec!["body_torso".into(); MAX_LISTED + 1];
        assert!(
            w.validate(ctx, "x")
                .unwrap_err()
                .to_string()
                .contains("x.hides")
        );
        let mut w = Worn::of("gear/coat.glb");
        w.variants.insert("deflated".into(), "not a path".into());
        assert!(
            w.validate(ctx, "x")
                .unwrap_err()
                .to_string()
                .contains("x.variants.deflated")
        );
        let too_many = vec![Worn::of("gear/coat.glb"); MAX_WORN + 1];
        let e = validate(&too_many, ctx).unwrap_err().to_string();
        assert!(e.contains("model.wears") && e.contains("32"), "{e}");
        // Hostile lists resolve without a panic: a name that is no region, layers wherever,
        // and every socket covered by every other item.
        let mut hostile = vec![Worn::of("gear/a.glb"); 40];
        for (i, w) in hostile.iter_mut().enumerate() {
            w.wants_variant.insert("x".into(), "y".into());
            w.hides = vec!["no_region".into(), "body_torso".into()];
            w.layer = u32::try_from(i % 3).unwrap_or(0);
        }
        let resolved = resolve(&hostile);
        assert_eq!(resolved.items.len(), 40);
        for item in &resolved.items {
            let expected = if item.layer == 2 {
                Regions::NONE
            } else {
                Regions::named("body_torso")
            };
            assert_eq!(item.hidden, expected, "layer {}", item.layer);
            assert_eq!(item.regions, Regions::named("body_torso"));
        }
        assert_eq!(resolved.regions, Regions::named("body_torso"));
        for w in &mut hostile {
            w.covers = vec!["socket_head".into()];
            w.mount = "head".into();
        }
        let resolved = resolve(&hostile);
        assert_eq!(
            resolved.items.len(),
            13,
            "only the top layer (layer 2: the third of forty, from the third item) keeps its \
             socket; the 27 under a higher layer that covers it lose it"
        );
        assert!(resolved.items.iter().all(|item| item.layer == 2));
    }

    /// The regions are the canonical table's: every joint of `tools/characters/canonical-
    /// humanoid.json` lies in exactly one, a joint outside it in none, and a misspelt name
    /// names the nearest region.
    #[test]
    fn the_regions_are_the_canonical_table_s() {
        let known: Vec<&str> = REGIONS.iter().map(|r| r.name).collect();
        assert_eq!(known.len(), 16);
        for r in &REGIONS {
            assert_eq!(
                region_index(r.name),
                u8::try_from(REGIONS.iter().position(|x| x.name == r.name).unwrap()).ok()
            );
            for j in r.joints {
                assert_eq!(
                    region_of_joint(j).map(|i| REGIONS[i as usize].name),
                    Some(r.name),
                    "{j}"
                );
            }
        }
        assert_eq!(region_of_joint("spine_03"), region_index("body_torso"));
        assert_eq!(region_of_joint("index_02_l"), region_index("body_hand_l"));
        assert_eq!(
            region_of_joint("calf_twist_01_r"),
            region_index("body_shin_r")
        );
        assert_eq!(region_of_joint("root"), region_index("body_pelvis"));
        assert_eq!(
            region_of_joint("magazine"),
            None,
            "a joint the table does not name"
        );
        assert_eq!(nearest_region("body_torsoo"), Some("body_torso"));
        assert_eq!(nearest_region("upperarm_l"), Some("body_upperarm_l"));
        assert_eq!(nearest_region("torso"), Some("body_torso"));
        assert_eq!(nearest_region("zzzzzzzz"), None);
        assert!(
            Regions::all_named(["body_torso", "nope", "body_head"])
                .names()
                .eq(["body_head", "body_torso"])
        );
        assert!(Regions::NONE.is_empty());
        assert!(!Regions::named("body_head").is_empty());
    }

    /// A palette in a small order of canonical names, with a weighted extra joint that follows
    /// `spine_03` as the rig check names it.
    fn palette() -> Vec<String> {
        [
            "pelvis",
            "spine_03",
            "upperarm_l",
            "spine_03",
            "bucket",
            "hand_l",
        ]
        .map(String::from)
        .to_vec()
    }

    /// The region of a triangle is the one whose joints weigh most over its corners: a
    /// triangle bound to the spine lies in the torso, one bound to an upper arm in that arm,
    /// the weights of two joints of one region add up, a tie goes to the lowest region, and a
    /// joint nobody names weighs nothing.
    #[test]
    fn a_triangle_s_region_is_where_its_corners_weigh_most() {
        let names = palette();
        // Rows: the pelvis, the spine, the left upper arm, an extra joint under the spine,
        // a joint of no region, the left hand.
        let joints: Vec<[u16; INFLUENCES]> = vec![
            [0, 0, 0, 0], // 0: pelvis
            [1, 0, 0, 0], // 1: spine_03
            [2, 0, 0, 0], // 2: upperarm_l
            [3, 1, 0, 0], // 3: the extra joint (0.5) and the spine (0.5)
            [4, 1, 0, 0], // 4: the unnamed joint (0.7) and the spine (0.3)
            [5, 0, 0, 0], // 5: hand_l
            [2, 1, 0, 0], // 6: upperarm 0.5, spine 0.5
        ];
        let weights: Vec<[f32; INFLUENCES]> = vec![
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.5, 0.5, 0.0, 0.0],
            [0.7, 0.3, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.5, 0.5, 0.0, 0.0],
        ];
        let torso = region_index("body_torso");
        let arm = region_index("body_upperarm_l");
        let indices: Vec<u32> = vec![
            1, 3, 1, // torso: the spine and its extra joint
            3, 4, 1, // torso: spine 1.3 against the unnamed 0.7
            2, 2, 2, // the upper arm
            6, 6, 6, // a tie between the torso and the arm: the lowest region, the torso
            5, 0, 5, // the hand weighs 2 against the pelvis 1: the hand
            9, 9, 9, // a corner the lists do not hold: no region
        ];
        let regions = triangle_regions(&names, &joints, &weights, &indices);
        assert_eq!(
            regions,
            vec![torso, torso, arm, torso, region_index("body_hand_l"), None,]
        );
        // An index list cut short, and a weight that is not a number: drawn, never a panic.
        let regions = triangle_regions(&names, &joints, &weights, &[1, 1]);
        assert!(regions.is_empty());
        let mut nan = weights.clone();
        nan[1] = [f32::NAN, 0.0, 0.0, 0.0];
        let regions = triangle_regions(&names, &joints, &nan, &[1, 1, 1]);
        assert_eq!(regions, vec![None]);
        let names = Vec::new();
        let regions = triangle_regions(&names, &joints, &weights, &[1, 2, 5]);
        assert_eq!(
            regions,
            vec![None],
            "a palette without names puts nothing in a region"
        );
    }

    /// A vest over a shirt: the vest's `hides` leaves the shirt's torso triangles out and
    /// keeps its sleeves; a belt of a region the vest does not name stays; equal layers both
    /// draw; and the body loses the union of what is worn.
    #[test]
    fn a_vest_hides_the_shirt_s_torso_and_not_its_sleeves() {
        let shirt = item(json!({
            "id": "shirt", "slot": "uniform_top", "mesh": "gear/shirt.glb",
            "hides": ["body_torso", "body_upperarm_l", "body_upperarm_r"]
        }));
        let vest = item(json!({
            "id": "vest", "slot": "armour", "mesh": "gear/vest.glb", "hides": ["body_torso"]
        }));
        let belt = item(json!({
            "id": "belt", "slot": "uniform_bottom", "mesh": "gear/belt.glb",
            "hides": ["body_pelvis"]
        }));
        assert_eq!(
            shirt.layer_of(),
            20,
            "a shirt takes its slot's layer where it says none"
        );
        assert_eq!(vest.layer_of(), 40);
        assert_eq!(belt.layer_of(), 10);
        let worn = [shirt.clone(), vest.clone(), belt.clone()];
        let r = resolve(&worn);
        assert_eq!(r.problems, Vec::<String>::new());
        let of = |id: &str| r.items.iter().find(|i| i.worn.id == id).unwrap();
        assert_eq!(
            of("shirt").hidden.names().collect::<Vec<_>>(),
            ["body_torso"]
        );
        assert_eq!(
            of("vest").hidden,
            Regions::NONE,
            "nothing is worn over the vest"
        );
        assert_eq!(
            of("belt").hidden.names().collect::<Vec<_>>(),
            ["body_torso", "body_upperarm_l", "body_upperarm_r"],
            "everything worn over the belt covers those regions of it"
        );
        assert_eq!(
            r.regions.names().collect::<Vec<_>>(),
            [
                "body_torso",
                "body_pelvis",
                "body_upperarm_l",
                "body_upperarm_r"
            ],
            "the body is not drawn in the union"
        );
        // The shirt's own triangles: a chest bound to the spine, sleeves to the upper arms.
        let names = palette();
        let joints: Vec<[u16; INFLUENCES]> =
            vec![[1, 0, 0, 0], [2, 0, 0, 0], [3, 0, 0, 0], [2, 1, 0, 0]];
        let weights: Vec<[f32; INFLUENCES]> = vec![
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.8, 0.2, 0.0, 0.0],
        ];
        let indices: Vec<u32> = vec![0, 2, 0, 1, 1, 1, 3, 3, 3, 2, 2, 0];
        let regions = triangle_regions(&names, &joints, &weights, &indices);
        let hidden = of("shirt").hidden;
        let drawn: Vec<bool> = regions.iter().map(|r| !hidden.hides(*r)).collect();
        assert_eq!(
            drawn,
            [false, true, true, false],
            "the chest goes, the sleeves stay"
        );
        // The same list with the vest at the shirt's layer: both draw.
        let mut twin = vest.clone();
        twin.layer = shirt.layer_of();
        let worn = [shirt.clone(), twin, belt.clone()];
        let r = resolve(&worn);
        assert_eq!(of_in(&r, "shirt").hidden, Regions::NONE);
        assert_eq!(
            of_in(&r, "belt").hidden.names().collect::<Vec<_>>(),
            ["body_torso", "body_upperarm_l", "body_upperarm_r"]
        );
        // A shirt alone hides its own regions of the body and nothing of itself.
        let worn = [shirt];
        let r = resolve(&worn);
        assert_eq!(of_in(&r, "shirt").hidden, Regions::NONE);
        assert_eq!(
            of_in(&r, "shirt").regions.names().collect::<Vec<_>>(),
            ["body_torso", "body_upperarm_l", "body_upperarm_r"]
        );
        fn of_in<'a>(r: &'a Resolved<'a>, id: &str) -> &'a Item<'a> {
            r.items.iter().find(|i| i.worn.id == id).unwrap()
        }
    }

    /// A name that is no region is refused with the nearest one, and never hides a node of the
    /// body by a name that was never a region.
    #[test]
    fn an_unknown_region_is_refused_with_the_nearest_one() {
        let ctx = Ctx::WORLD;
        let mut w = Worn::of("gear/coat.glb");
        w.hides = vec!["body_torsoo".into()];
        let e = w.validate(ctx, "model.wears[0]").unwrap_err().to_string();
        assert!(
            e.contains("model.wears[0].hides[0]") && e.contains("body_torsoo"),
            "{e}"
        );
        assert!(e.contains("the nearest is `body_torso`"), "{e}");
        assert!(
            e.contains("body_upperarm_l"),
            "the sentence lists the regions: {e}"
        );
        w.hides = vec!["zzzzzzzzzz".into()];
        let e = w.validate(ctx, "model.wears[0]").unwrap_err().to_string();
        assert!(!e.contains("nearest"), "{e}");
        w.hides = vec!["body_torso".into(), "helmet_shell".into()];
        let e = w.validate(ctx, "model.wears[0]").unwrap_err().to_string();
        assert!(e.contains("model.wears[0].hides[1]"), "{e}");
        w.hides = vec!["body_torso".into()];
        assert!(w.validate(ctx, "model.wears[0]").is_ok());
    }
}
