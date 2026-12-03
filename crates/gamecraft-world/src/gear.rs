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
    /// Its layer, 0 to [`MAX_LAYER`]: a higher layer covers a lower one. Default 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub layer: u32,
    /// Where it is mounted: `skeleton` (the default, a skinned item) or a socket of the
    /// wearer's model, `socket_head` or `head`.
    #[serde(default = "skeleton", skip_serializing_if = "is_skeleton")]
    pub mount: String,
    /// The body regions (`body_torso`, ...) it hides fully: not drawn while it is worn, a union
    /// over everything worn.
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
}

/// What a worn list comes to ([`resolve`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved<'a> {
    /// The items that are worn, the lowest layer first (the list's order within a layer).
    pub items: Vec<Item<'a>>,
    /// The body regions hidden: the union over the items worn.
    pub hides: BTreeSet<&'a str>,
    /// What was wrong, as sentences: an item whose slot is taken, a variant that is not
    /// there.
    pub problems: Vec<String>,
}

/// Applies the rules of the gear table to `wears`: a slot holds one item (the first in the
/// list; a later one is dropped and said), items go from the lowest layer up, an item of a
/// lower layer mounted on a socket a higher item covers is dropped, the variant a higher
/// layer's `wants_variant` names replaces the mesh of the lower item in that slot (said when
/// the item has no such variant), and `hides` is the union of what the items worn hide.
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
    kept.sort_by_key(|(index, w)| (w.layer, *index));
    // What a higher layer covers is not worn on a lower one.
    let covering: Vec<(u32, &str)> = kept
        .iter()
        .flat_map(|(_, w)| w.covers.iter().map(|s| (w.layer, socket_of(s))))
        .collect();
    kept.retain(|(_, w)| {
        w.socket().is_none_or(|socket| {
            !covering
                .iter()
                .any(|(layer, covered)| *layer > w.layer && *covered == socket)
        })
    });
    // The variants a higher layer asks of the one below.
    let mut meshes: BTreeMap<usize, &str> = BTreeMap::new();
    for (_, asking) in &kept {
        for (slot, variant) in &asking.wants_variant {
            let Some((index, below)) = kept
                .iter()
                .find(|(_, w)| w.slot == *slot && w.layer < asking.layer)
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
    let items = kept
        .into_iter()
        .map(|(index, worn)| Item {
            index,
            worn,
            mesh: meshes.get(&index).copied().unwrap_or(&worn.mesh),
        })
        .collect();
    Resolved {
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
        // Hostile lists resolve without a panic.
        let mut hostile = vec![Worn::of("gear/a.glb"); 40];
        for w in &mut hostile {
            w.covers = vec!["socket_head".into()];
            w.mount = "head".into();
            w.wants_variant.insert("x".into(), "y".into());
        }
        let _ = resolve(&hostile);
    }
}
