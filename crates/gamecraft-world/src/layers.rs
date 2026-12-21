//! Collision layers (`docs/design/physics.md`, *Layers*): the `physics.layers` of a world, up
//! to [`MAX_LAYERS`] named layers with `default` always the first, and the `layer` and
//! `collides_with` a `body`, a solid `shape` and a `character` component name.
//!
//! Two colliders meet only when each lets the other through: a collider is on one layer and
//! collides with the layers its `collides_with` names (left out: every layer). The layers a
//! body or a solid shape is on reach the physics as the library's collision groups, one bit a
//! layer ([`LayerTable::bit`]); a query names the layers it is on the same way. The layers
//! are written only where they are set, so a world that names none writes the text it always
//! did and keeps its hashes.

use crate::error::Ctx;
use crate::felling::Felling;
use crate::limits::{MAX_MATERIAL_NAME_CHARS, WOOD_DENSITY_DEFAULT_KG_M3};
use crate::{Entity, World, WorldError};
use serde::{Deserialize, Serialize};

/// Most layers a world has, `default` among them: a bit a layer. The physics library's
/// groups are 32 bits wide, and a body too heavy for a character to push is kept on a second
/// copy of the layer bits so that a character's capsule never forms a pair with it, which
/// leaves 16 for the layers themselves.
pub const MAX_LAYERS: usize = 16;

/// Most layers a `collides_with` names: every layer but its own.
pub const MAX_COLLIDES_WITH: usize = MAX_LAYERS - 1;

/// The layer everything is on that names none; always the first, bit 0.
pub const DEFAULT_LAYER: &str = "default";

/// The mask of every layer there is: a `collides_with` left out.
pub const EVERY_LAYER: u32 = u32::MAX;

/// Longest name of a layer, characters: the rule of a material's name.
pub const MAX_LAYER_NAME_CHARS: usize = MAX_MATERIAL_NAME_CHARS;

/// The most a loose item may weigh for a character to pass over it, kilograms: what a
/// walking character can push at most.
pub const LOOSE_PASS_OVER_MAX_KG: f64 = 100.0;

/// The mass a loose item may weigh for a character to pass over it when its world says
/// nothing, kilograms: a magazine, a grenade, a radio or a rifle is stepped over, a crate
/// or a heavy bag is an obstacle.
pub const LOOSE_PASS_OVER_DEFAULT_KG: f64 = 5.0;

/// The `physics` of a world: its collision layers, in the order that gives each its bit, what
/// a loose item (an item with a `body`, as a drop or a throw leaves it) does to a character,
/// and how a felled trunk is weighed.
///
/// In JSON `{"physics": {"layers": ["props", "fx"], "loose_items": {"pass_over_kg": 5},
/// "felling": {"wood_density_kg_m3": 700}}}`; `default` is always a layer and is listed first
/// or left out. Absent: only `default`, loose items are passed over up to
/// [`LOOSE_PASS_OVER_DEFAULT_KG`] and a trunk weighs [`WOOD_DENSITY_DEFAULT_KG_M3`] a cubic
/// metre.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layers {
    /// The layers besides `default`, each a plain name, none twice; `default` first when it
    /// is listed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<String>,
    /// What a loose item does to a character; left out: the defaults. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loose_items: Option<LooseItems>,
    /// How a felled trunk is weighed (`felling.rs`); left out: the default density. Written
    /// only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub felling: Option<Felling>,
}

/// How characters meet a loose item: an item with a `body` component (`docs/design/inventory.md`,
/// *A dropped item falls*), from the moment a drop or a throw lets go of it until it lies
/// still. One without a `collision` component is passed over by every character while it
/// weighs at most `pass_over_kg`: the walk does not stop at it and no capsule touches it, so
/// nobody trips over a magazine and nothing kicks it about. A heavier one is a body like any
/// other: the walk stops at it and a capsule may push it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LooseItems {
    /// The most a loose item may weigh, kilograms, 0 to [`LOOSE_PASS_OVER_MAX_KG`], for a
    /// character to pass over it; at 0 nothing is passed over.
    pub pass_over_kg: f64,
}

impl Default for LooseItems {
    fn default() -> Self {
        LooseItems {
            pass_over_kg: LOOSE_PASS_OVER_DEFAULT_KG,
        }
    }
}

impl LooseItems {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "physics.loose_items.pass_over_kg",
            self.pass_over_kg,
            0.0,
            LOOSE_PASS_OVER_MAX_KG,
            " kilograms",
        )
    }
}

impl Layers {
    /// The layers of a world that names none but `default`.
    pub fn new() -> Layers {
        Layers::default()
    }

    /// The layers named `names`.
    pub fn of(names: &[&str]) -> Layers {
        Layers {
            layers: names.iter().map(|n| (*n).to_owned()).collect(),
            loose_items: None,
            felling: None,
        }
    }

    /// The most a loose item may weigh for a character to pass over it, kilograms: what
    /// `loose_items` says, else [`LOOSE_PASS_OVER_DEFAULT_KG`].
    pub fn pass_over_kg(&self) -> f64 {
        self.loose_items
            .as_ref()
            .map_or(LOOSE_PASS_OVER_DEFAULT_KG, |l| l.pass_over_kg)
    }

    /// The density a felled trunk's wood is weighed at, kilograms per cubic metre: what
    /// `felling` says, else [`WOOD_DENSITY_DEFAULT_KG_M3`].
    pub fn wood_density_kg_m3(&self) -> f64 {
        self.felling
            .as_ref()
            .map_or(WOOD_DENSITY_DEFAULT_KG_M3, Felling::density_kg_m3)
    }

    /// Its own rules: at most [`MAX_LAYERS`] with `default` counted, every name a plain
    /// name, none twice, and `default` only first.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.layers.len() > MAX_LAYERS {
            return Err(ctx.invalid(
                "physics.layers",
                format!("a list of {}", self.layers.len()),
                format!(
                    "a world has at most {MAX_LAYERS} layers, `default` among them; give fewer"
                ),
            ));
        }
        let mut seen: Vec<&str> = Vec::with_capacity(self.layers.len());
        for (n, name) in self.layers.iter().enumerate() {
            let field = || format!("physics.layers[{n}]");
            if !is_collision_layer(name) {
                return Err(ctx.invalid(
                    field,
                    name,
                    format!(
                        "a layer is a plain name: 1 to {MAX_LAYER_NAME_CHARS} ASCII letters, \
                         digits, `-` and `_`, such as \"props\""
                    ),
                ));
            }
            if seen.contains(&name.as_str()) {
                return Err(ctx.invalid(
                    field,
                    name,
                    "a layer is named once; the list has it twice",
                ));
            }
            if n > 0 && name == DEFAULT_LAYER {
                return Err(ctx.invalid(
                    field,
                    name,
                    "`default` is always a layer and the first one; list it first or leave it \
                     out",
                ));
            }
            seen.push(name);
        }
        if let Some(loose) = &self.loose_items {
            loose.validate(ctx)?;
        }
        if let Some(felling) = &self.felling {
            felling.validate(ctx)?;
        }
        Ok(())
    }
}

/// Whether `name` is a collision layer's name: 1 to [`MAX_LAYER_NAME_CHARS`] ASCII letters,
/// digits, `-` and `_`.
pub fn is_collision_layer(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_LAYER_NAME_CHARS
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The layers of one collider of a world, as masks a physics or a query keeps: a bit a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerMasks {
    /// The layer it is on: one bit, `default` is bit 0.
    pub on: u32,
    /// The layers it collides with: every bit when its component names none.
    pub with: u32,
}

/// The layers of one world by bit: `default` is bit 0, the world's `physics.layers` follow
/// in their order. The same for every entity of the world, made once at a take-over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerTable {
    names: Vec<String>,
}

impl LayerTable {
    /// The layers of `world`.
    pub fn of(world: &World) -> LayerTable {
        let mut names = Vec::with_capacity(MAX_LAYERS);
        names.push(DEFAULT_LAYER.to_owned());
        if let Some(layers) = &world.physics {
            for name in &layers.layers {
                if name != DEFAULT_LAYER {
                    names.push(name.clone());
                }
            }
        }
        LayerTable { names }
    }

    /// Every layer by bit, `default` first.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The bit of the layer `name`: its place in [`LayerTable::names`], `None` for a layer
    /// the world does not have.
    pub fn bit(&self, name: &str) -> Option<u32> {
        self.names
            .iter()
            .position(|n| n == name)
            .and_then(|at| u32::try_from(at).ok())
    }

    /// The layers of a collider with the `collision` component `collision` (`None`: the
    /// default layer, every layer): the bit of the layer it names and the mask of those it
    /// lets through.
    pub fn masks(&self, collision: Option<&Collision>) -> LayerMasks {
        match collision {
            None => LayerMasks {
                on: 1,
                with: EVERY_LAYER,
            },
            Some(collision) => LayerMasks {
                on: self
                    .bit(collision.layer_or_default())
                    .map_or(1, |bit| 1 << bit),
                with: collision
                    .collides_with()
                    .map_or(EVERY_LAYER, |names| self.mask(names)),
            },
        }
    }

    /// The mask of the layers `names` name (0 for a layer the world does not have).
    pub fn mask(&self, names: &[String]) -> u32 {
        names.iter().fold(0, |mask, name| match self.bit(name) {
            Some(bit) if bit < 32 => mask | (1 << bit),
            _ => mask,
        })
    }
}

impl Default for LayerTable {
    fn default() -> Self {
        LayerTable {
            names: vec![DEFAULT_LAYER.to_owned()],
        }
    }
}

/// `layer` must be a layer name; `field` names it in the error.
pub(crate) fn check_layer(ctx: Ctx, field: &str, layer: &str) -> Result<(), WorldError> {
    if is_collision_layer(layer) {
        return Ok(());
    }
    let shown: String = layer.chars().take(MAX_LAYER_NAME_CHARS + 8).collect();
    Err(ctx.invalid(
        field,
        format!("{shown:?}"),
        format!(
            "a layer is a plain name: 1 to {MAX_LAYER_NAME_CHARS} ASCII letters, digits, `-` \
             and `_`, such as \"props\""
        ),
    ))
}

/// `collides_with` must be at most [`MAX_COLLIDES_WITH`] layers, each a layer name, none
/// twice; `field` names it in the error.
pub(crate) fn check_collides_with(
    ctx: Ctx,
    field: &str,
    names: &[String],
) -> Result<(), WorldError> {
    if names.len() > MAX_COLLIDES_WITH {
        return Err(ctx.invalid(
            field,
            format!("a list of {}", names.len()),
            format!(
                "it names at most {MAX_COLLIDES_WITH} layers (every layer but its own); leave \
                 it out to collide with every layer"
            ),
        ));
    }
    for (n, name) in names.iter().enumerate() {
        check_layer(ctx, &format!("{field}[{n}]"), name)?;
        if names.iter().take(n).any(|other| other == name) {
            return Err(ctx.invalid(
                format!("{field}[{n}]"),
                name,
                "a layer is named once; the list has it twice",
            ));
        }
    }
    Ok(())
}

/// The error for a layer no world has: `field` of the entity names it, and the sentence
/// says which layers there are.
pub(crate) fn unknown_layer(ctx: Ctx, field: &str, name: &str, known: &LayerTable) -> WorldError {
    let names: Vec<&str> = known.names.iter().map(String::as_str).collect();
    let expected = if names.len() <= 1 {
        "no layer has that name; the world has only `default` (name the others with \
         physics.set)"
            .to_string()
    } else {
        format!(
            "no layer has that name; the world's layers are: {}",
            names.join(", ")
        )
    };
    ctx.invalid(field, name, expected)
}

/// The layer rules of a world on its entities, of `checked` (every entity of a full check,
/// or those a change touched): the `layer` and every layer of the `collides_with` of a
/// `collision` component are layers the world has. The error names the entity, the field and
/// the layer, and says which layers there are.
pub(crate) fn check_entity_layers<'a>(
    world: &World,
    checked: impl Iterator<Item = &'a Entity>,
) -> Result<(), WorldError> {
    let table = LayerTable::of(world);
    for entity in checked {
        let Some(collision) = entity.collision() else {
            continue;
        };
        let ctx = Ctx::entity(entity.id);
        if let Some(name) = &collision.layer
            && table.bit(name).is_none()
        {
            return Err(unknown_layer(ctx, "collision.layer", name, &table));
        }
        if let Some(names) = &collision.collides_with {
            for name in names {
                if table.bit(name).is_none() {
                    return Err(unknown_layer(ctx, "collision.collides_with", name, &table));
                }
            }
        }
    }
    Ok(())
}

/// The `collision` component: on which layer an entity's colliders are and which layers they
/// collide with. It is read for every collider of the entity: a rigid body (its `shape` or its
/// model's bounding box), a solid `shape` or `model`, and the capsule of a `character`. An
/// entity without it is on `default` and collides with every layer.
///
/// In JSON `{"type": "collision", "layer": "props", "collides_with": ["default", "fx"]}`. The
/// names must be layers of the world ([`Layers`]); a world checks that, naming the entity.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collision {
    /// The layer its colliders are on; left out: [`DEFAULT_LAYER`]. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// The layers its colliders collide with; left out: every layer. An empty list collides
    /// with none. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collides_with: Option<Vec<String>>,
}

impl Collision {
    /// The component that names nothing: the default layer, every layer.
    pub fn new() -> Collision {
        Collision::default()
    }

    /// On the layer `layer`, colliding with every layer.
    pub fn on(layer: &str) -> Collision {
        Collision {
            layer: Some(layer.to_owned()),
            collides_with: None,
        }
    }

    /// The layer it is on: the one given, or [`DEFAULT_LAYER`].
    pub fn layer_or_default(&self) -> &str {
        self.layer.as_deref().unwrap_or(DEFAULT_LAYER)
    }

    /// The layers it collides with: `None` for every layer, or the list.
    pub fn collides_with(&self) -> Option<&[String]> {
        self.collides_with.as_deref()
    }

    /// Its own rules: a plain layer name, and at most [`MAX_COLLIDES_WITH`] plain names,
    /// none twice. Whether the world has them, [`World::validate`] says.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(name) = &self.layer {
            check_layer(ctx, "collision.layer", name)?;
        }
        if let Some(names) = &self.collides_with {
            check_collides_with(ctx, "collision.collides_with", names)?;
        }
        Ok(())
    }
}

impl World {
    /// The most a loose item may weigh for a character to pass over it, kilograms: what the
    /// world's `physics.loose_items.pass_over_kg` says, else [`LOOSE_PASS_OVER_DEFAULT_KG`]
    /// (`docs/design/inventory.md`, *A dropped item falls*).
    pub fn pass_over_kg(&self) -> f64 {
        self.physics
            .as_ref()
            .map_or(LOOSE_PASS_OVER_DEFAULT_KG, Layers::pass_over_kg)
    }

    /// The density a felled trunk's wood is weighed at, kilograms per cubic metre: what the
    /// world's `physics.felling.wood_density_kg_m3` says, else [`WOOD_DENSITY_DEFAULT_KG_M3`]
    /// (`docs/design/physics.md`, *Felling and breaking*).
    pub fn wood_density_kg_m3(&self) -> f64 {
        self.physics
            .as_ref()
            .map_or(WOOD_DENSITY_DEFAULT_KG_M3, Layers::wood_density_kg_m3)
    }
}
