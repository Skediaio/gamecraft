//! Felling: a tree that is cut falls as a body (`docs/design/physics.md`, *Felling and
//! breaking*).
//!
//! [`fell`] is the document edit a felling is. The plant entity keeps its recipe and records
//! the felling ([`gamecraft_world::Felled`]); it gets its stump as a `shape`, a solid cylinder
//! of the trunk's width; and a new entity, the trunk, is a cylinder as long and as wide as the
//! trunk was, with a `body` that weighs its volume at the world's wood density
//! (`physics.felling.wood_density_kg_m3`), standing on the stump's top and leaning
//! [`START_LEAN_DEG`] the way it is felled to fall. Nothing else is stored: the fall follows
//! from the document.
//!
//! **The hinge.** While `felled.hinged` is true the simulation keeps the trunk's base hinged to
//! the stump's top: after every take-over ([`Sim::sync_fellings`]) a hinge of the physics, a
//! revolute joint to the world whose axis is horizontal and at right angles to the fall
//! direction, is made satisfied where the trunk stands, so the fall stays in the vertical
//! plane through that direction; the trunk is kept from falling asleep while it hangs (one
//! leaning a few degrees starts slower than the library's sleep threshold, and would else lie
//! asleep on its lean forever). After every step ([`Sim::settle_fellings`]) the trunk's lean
//! from upright is read off its pose; once it is past [`RELEASE_DEG`] the felling is released:
//! `hinged` is set false in the running world (a change taken over like any other, touching the
//! plant alone, so the trunk goes on flying), the hinge goes and the trunk may sleep again.
//! From then on it is a body like any other, which a machine or a character may push.
//!
//! A plant with a `health` component is felled by damage too ([`Sim::fell_damaged`]): when a
//! hit takes its health to 0, the way the round was going.
//!
//! Nothing of this is state of its own in the hash: the record is text of the document and the
//! trunk is a body, so a world without a felled tree hashes as it did.

use std::collections::BTreeMap;
use std::sync::Arc;

use gamecraft_math::{Orientation, Portable, rad_to_deg, yaw_forward, yaw_of};
use gamecraft_world::limits::{BODY_MASS_MAX_KG, BODY_MASS_MIN_KG};
use gamecraft_world::{
    Body, Component, Entity, EntityDraft, EntityId, Felled, Scale, Shape, ShapeKind, World,
};
use serde::Serialize;

use crate::PlantSpecies;
use crate::Sim;
use crate::SimError;
use crate::physics::{JointSpec, Link};

/// How far a felled trunk leans towards the way it is felled to fall when the felling makes
/// it, degrees from upright. Upright it would stand in balance and never fall (a hinge holds
/// its base, so nothing tips it); the cut's hinge wood leaves a tree leaning a few degrees.
pub const START_LEAN_DEG: f64 = 3.0;

/// How far from upright, degrees, a hinged trunk's axis must lean for the felling to be
/// released: at 90 the trunk is horizontal, its side a hand's width over the ground
/// ([`STUMP_ABOVE_RADIUS_M`]), and from there it falls the rest of the way as a free body.
pub const RELEASE_DEG: f64 = 90.0;

/// How high a stump is at least, metres.
pub const STUMP_MIN_M: f64 = 0.3;

/// How high a stump stands over the trunk's radius, metres: a trunk hinged at the stump's top
/// lies horizontal with its side this far over the ground, so when it is released it falls
/// that last bit onto the ground and does not hang in its hinge.
pub const STUMP_ABOVE_RADIUS_M: f64 = 0.1;

/// The colour of a stump in a picture: sawn wood, linear RGB.
pub const STUMP_COLOR: [f32; 3] = [0.42, 0.3, 0.18];
/// The colour of a felled trunk in a picture: dark bark, linear RGB.
pub const TRUNK_COLOR: [f32; 3] = [0.24, 0.16, 0.1];

/// How high the stump of a trunk `radius_m` wide is, metres: [`STUMP_MIN_M`], or its radius
/// and [`STUMP_ABOVE_RADIUS_M`] when that is more.
pub fn stump_height_m(radius_m: f64) -> f64 {
    if radius_m.is_finite() && radius_m > 0.0 {
        STUMP_MIN_M.max(radius_m + STUMP_ABOVE_RADIUS_M)
    } else {
        STUMP_MIN_M
    }
}

/// The trunk a felling makes a body of, as the plant stands: its growth and the entity's
/// scale applied to the species'.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trunk {
    /// Its radius at the base, metres.
    pub radius_m: f64,
    /// Its length, metres: up to where the leaves begin.
    pub length_m: f64,
}

/// Why a plant has no trunk to fell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trunkless {
    /// The entity is no plant.
    NoPlant,
    /// It is felled already.
    Felled,
    /// Its species is not one the simulation was handed.
    Unknown,
    /// Its species has no trunk of its own (a shrub, grass, a hedge), or the trunk the
    /// recipe gives is not a positive finite size.
    NoTrunk,
}

impl Trunkless {
    /// The sentence of it, for the entity `entity` named `name`.
    pub fn sentence(self, entity: EntityId, name: &str) -> String {
        match self {
            Trunkless::NoPlant => format!(
                "entity {entity} (\"{name}\") is no plant, so it has no trunk to fell; name a \
                 plant (an entity with a `plant` component)"
            ),
            Trunkless::Felled => format!(
                "the plant {entity} (\"{name}\") is felled already; its trunk is the entity the \
                 felling made, and another felling would make a second one"
            ),
            Trunkless::Unknown => format!(
                "the plant {entity} (\"{name}\") is of a species the simulation was not \
                 handed, so the trunk it would fall as is not known"
            ),
            Trunkless::NoTrunk => format!(
                "the plant {entity} (\"{name}\") has no trunk to fell: a tree, a conifer or a \
                 palm has one (a single stem up to its crown), a shrub, a hedge, grass or a \
                 climber does not"
            ),
        }
    }
}

/// The trunk of the plant `entity` as it stands, or why there is none: of a species the table
/// lists whose `trunk_radius_m` is set, [`PlantSpecies::crown_base_m`] long, the plant's
/// growth and the entity's middle scale applied. Not for a felled plant.
pub fn trunk_of(
    entity: &Entity,
    species: &BTreeMap<String, PlantSpecies>,
) -> Result<Trunk, Trunkless> {
    let Some(plant) = entity.plant() else {
        return Err(Trunkless::NoPlant);
    };
    if plant.felled.is_some() {
        return Err(Trunkless::Felled);
    }
    let Some(known) = species.get(&plant.species) else {
        return Err(Trunkless::Unknown);
    };
    let Some(radius) = known.trunk_radius_m else {
        return Err(Trunkless::NoTrunk);
    };
    let scale = entity.scale.middle();
    let trunk = Trunk {
        radius_m: radius * plant.growth * scale,
        length_m: known.crown_base_m * plant.growth * scale,
    };
    let sized = plant.growth.is_finite()
        && scale.is_finite()
        && trunk.radius_m.is_finite()
        && trunk.radius_m > 0.0
        && trunk.length_m.is_finite()
        && trunk.length_m > 0.0;
    if sized {
        Ok(trunk)
    } else {
        Err(Trunkless::NoTrunk)
    }
}

/// How far the entity's axis leans from upright, degrees 0 to 180: the angle between its own
/// +Y turned into the world and the world's +Y. 0 upright, 90 horizontal, 180 upside down.
pub fn lean_deg(orientation: &Orientation) -> f64 {
    let up = orientation.turn([0.0, 1.0, 0.0]);
    if !up.iter().all(|v| v.is_finite()) {
        return 0.0;
    }
    rad_to_deg(up[1].clamp(-1.0, 1.0).pacos())
}

/// The top of the stump of the felled plant `plant`, world metres: its position plus the
/// height of its `shape` (a cylinder, times its y scale); its position for a felled plant
/// without a stump. `None` for an entity that is not in the world.
pub fn stump_top(world: &World, plant: EntityId) -> Option<[f64; 3]> {
    let e = world.entity(plant)?;
    let height = match e.shape() {
        Some(shape) if shape.kind == ShapeKind::Cylinder => shape.size[1] * e.scale.y,
        _ => 0.0,
    };
    let height = if height.is_finite() && height > 0.0 {
        height
    } else {
        0.0
    };
    Some([e.position[0], e.position[1] + height, e.position[2]])
}

/// The hinge of the trunk `trunk` of the felled plant `plant`: a hinge to the world at the
/// stump's top, about the horizontal axis at right angles to the fall direction, in the
/// trunk's own frame. `None` when either entity is gone or the plant is not felled.
pub(crate) fn hinge_spec(world: &World, trunk: EntityId, plant: EntityId) -> Option<JointSpec> {
    let entity = world.entity(trunk)?;
    let felled = world
        .entity(plant)?
        .plant()?
        .felled
        .as_ref()
        .filter(|f| f.direction_deg.is_finite())?;
    let direction = yaw_forward(felled.direction_deg);
    // The axis at right angles to the fall direction, in the world: the fall's cross product
    // with up.
    let axis_world = [-direction.z, 0.0, direction.x];
    let length = (axis_world[0] * axis_world[0] + axis_world[2] * axis_world[2]).sqrt();
    if !(length.is_finite() && length > 1e-9) {
        return None;
    }
    let axis_world = [axis_world[0] / length, 0.0, axis_world[2] / length];
    let axis = entity.orientation().unturn(axis_world);
    Some(JointSpec {
        link: Link::Revolute {
            axis,
            limits: None,
            motor: None,
        },
        // The trunk's base, where the body's frame is.
        anchor: [0.0, 0.0, 0.0],
        other_anchor: stump_top(world, plant),
    })
}

/// A cylinder `shape` of diameter `diameter_m` and `height_m`, solid and drawn, in `color`.
fn cylinder(diameter_m: f64, height_m: f64, color: [f32; 3]) -> Component {
    Component::Shape(Shape {
        kind: ShapeKind::Cylinder,
        size: [diameter_m, height_m, diameter_m],
        color,
        solid: true,
        visible: true,
        ..Shape::default()
    })
}

/// Fells the plant `plant` of `world` so its trunk falls towards `direction_deg` (degrees as
/// an entity's yaw: 0 towards -z, 90 towards -x), and says the trunk it made. The document
/// edit of a felling, the one the `plant.fell` command and the simulation's own felling by
/// damage make: the plant records [`Felled`] and gets its stump (a solid cylinder `shape` of
/// the trunk's width, [`stump_height_m`] high), and the trunk is a new entity, a cylinder of
/// the trunk's length and width with a `body` of its volume at the world's wood density, on
/// the stump's top, leaning [`START_LEAN_DEG`] the way it falls, in the plant's layer. From
/// then on the simulation hinges it ([`Sim::sync_fellings`]). `species` is the table of
/// plants the simulation was handed ([`Sim::set_plant_species`]). Refused, changing nothing,
/// for an entity that is no plant, a felled one, one of a species the table does not list or
/// one without a trunk ([`Trunkless`]), and for a direction that is not a number.
pub fn fell(
    world: &mut World,
    plant: EntityId,
    direction_deg: f64,
    species: &BTreeMap<String, PlantSpecies>,
) -> Result<EntityId, SimError> {
    let entity = world.entity(plant).ok_or(SimError::NoEntity(plant))?;
    if !direction_deg.is_finite() {
        return Err(SimError::BadInput(
            "`direction_deg` is not a number; give the way the trunk falls, in degrees as an \
             entity's yaw (0 towards -z, 90 towards -x)"
                .to_owned(),
        ));
    }
    let trunk = trunk_of(entity, species)
        .map_err(|why| SimError::BadInput(why.sentence(plant, &entity.name)))?;
    let scale = entity.scale;
    let (name, layer) = (entity.name.clone(), entity.layer.clone());
    let middle = scale.middle();
    // In the plant's own units, before its scale: the stump is the plant entity's shape.
    let radius = trunk.radius_m / middle;
    let stump = stump_height_m(radius);
    let top = [
        entity.position[0],
        entity.position[1] + stump * scale.y,
        entity.position[2],
    ];
    if !top.iter().all(|v| v.is_finite()) {
        return Err(SimError::BadInput(format!(
            "the plant {plant} (\"{name}\") does not stand at a finite place, so its trunk \
             cannot be made to stand on its stump"
        )));
    }
    // The wood: the trunk's cylinder at the world's density, within what a body may weigh.
    let volume_m3 = std::f64::consts::PI * trunk.radius_m * trunk.radius_m * trunk.length_m;
    let mass_kg =
        (volume_m3 * world.wood_density_kg_m3()).clamp(BODY_MASS_MIN_KG, BODY_MASS_MAX_KG);
    let direction = yaw_forward(direction_deg);
    let lean = Orientation::leaning([direction.x, 1.0, direction.z], START_LEAN_DEG, 0.0);
    let trunk_id = world
        .add_entity(EntityDraft {
            name: format!("{name} trunk"),
            position: top,
            rotation_y_deg: lean.yaw_deg,
            pitch_deg: lean.pitch_deg,
            roll_deg: lean.roll_deg,
            scale: Scale::uniform(1.0),
            components: vec![
                cylinder(2.0 * trunk.radius_m, trunk.length_m, TRUNK_COLOR),
                Component::Body(Body::of_mass(mass_kg)),
            ],
            layer,
        })
        .map_err(|e| SimError::World(e.to_string()))?;
    let Some(entity) = world.entity_mut(plant) else {
        return Err(SimError::NoEntity(plant));
    };
    entity.set_component(cylinder(2.0 * radius, stump, STUMP_COLOR));
    if let Some(record) = entity.plant_mut().and_then(|p| p.felled.as_mut()) {
        *record = Felled::hinged_to(direction_deg, trunk_id);
    } else if let Some(plant_component) = entity.plant_mut() {
        plant_component.felled = Some(Felled::hinged_to(direction_deg, trunk_id));
    }
    Ok(trunk_id)
}

/// A felled plant of the running world as [`Sim::fellings`] answers it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FelledTrunk {
    /// The plant: a stump now.
    pub plant: EntityId,
    /// Its trunk, a rigid body.
    pub trunk: EntityId,
    /// The way it was felled to fall, degrees as an entity's yaw.
    pub direction_deg: f64,
    /// How far the trunk leans from upright now, degrees: 0 upright, 90 horizontal.
    pub lean_deg: f64,
    /// Whether it still hangs on the stump.
    pub hinged: bool,
}

/// The trunk the plant `plant` of `world` is felled to fall as, when its record says `hinged`
/// and names a trunk that is in the world.
fn hinged_trunk(world: &World, plant: EntityId) -> Option<EntityId> {
    let felled = world.entity(plant)?.plant()?.felled.as_ref()?;
    let trunk = felled.trunk?;
    felled
        .hinged
        .then_some(trunk)
        .filter(|t| world.entity(*t).is_some())
}

impl Sim {
    /// The felled plants of the running world whose trunks hang on their stumps, in id order
    /// of their trunks: the stump, the trunk, the way it fell, how far it leans now and that
    /// it is hinged (a trunk released from its stump is a body like any other, under
    /// `sim.state`'s `bodies`).
    pub fn fellings(&self) -> Vec<FelledTrunk> {
        self.fellings
            .iter()
            .filter_map(|&(trunk, plant)| {
                let felled = self.world.entity(plant)?.plant()?.felled.as_ref()?;
                let lean_deg = self
                    .world
                    .entity(trunk)
                    .map(|e| lean_deg(&e.orientation()))
                    .unwrap_or(0.0);
                Some(FelledTrunk {
                    plant,
                    trunk,
                    direction_deg: felled.direction_deg,
                    lean_deg,
                    hinged: felled.hinged,
                })
            })
            .collect()
    }

    /// Brings the hinges of the felled trunks up to date with the world just taken over
    /// (after the bodies and the joints, [`Sim::sync_physics`]): a plant whose `felled` says
    /// `hinged` and names a trunk that is in the world keeps that trunk in the list, and its
    /// hinge is made where the trunk stands when the physics holds none for it; one that is
    /// no longer hinged, or whose trunk went, leaves the list and loses its hinge. Listed
    /// (`touched`), the plants the change touched are looked at; whole, every plant is.
    pub(crate) fn sync_fellings(&mut self, touched: Option<&[EntityId]>) {
        let before = std::mem::take(&mut self.fellings);
        let mut kept: Vec<(EntityId, EntityId)> = Vec::with_capacity(before.len());
        match touched {
            Some(touched) => {
                kept.extend(before.iter().copied().filter(|&(trunk, plant)| {
                    !crate::sorted_has(touched, plant)
                        && self.world.entity(plant).is_some()
                        && self.world.entity(trunk).is_some()
                }));
                for &plant in touched {
                    if let Some(trunk) = hinged_trunk(&self.world, plant)
                        && !kept.iter().any(|&(t, _)| t == trunk)
                    {
                        kept.push((trunk, plant));
                    }
                }
                kept.sort();
            }
            None => {
                kept.extend(
                    self.world
                        .entities()
                        .filter_map(|e| hinged_trunk(&self.world, e.id).map(|trunk| (trunk, e.id))),
                );
            }
        }
        // Those that left the list lose their hinge and may sleep again.
        for &(trunk, _) in &before {
            if kept.iter().any(|&(t, _)| t == trunk) {
                continue;
            }
            self.release_hinge(trunk);
        }
        self.fellings = kept;
        let pairs = self.fellings.clone();
        for (trunk, plant) in pairs {
            if self.physics.has_joint(trunk) {
                continue;
            }
            // Without a dynamic body there is nothing to hinge: a trunk whose `body` was
            // taken off while it was hinged stands as it is.
            if self.physics.is_dynamic(trunk) != Some(true) {
                continue;
            }
            let Some(spec) = hinge_spec(&self.world, trunk, plant) else {
                continue;
            };
            match self
                .physics
                .set_joint(trunk, None, spec, None)
                .and_then(|()| self.physics.set_may_sleep(trunk, false))
            {
                Ok(()) => {}
                Err(why) => self.problem(format!(
                    "the trunk {trunk} of the felled plant {plant} could not be hinged to its \
                     stump: {why}; it falls as a free body"
                )),
            }
        }
    }

    /// Takes the hinge off the trunk `trunk` and lets it sleep again.
    fn release_hinge(&mut self, trunk: EntityId) {
        self.physics.remove_joint(trunk);
        if self.physics.is_dynamic(trunk) == Some(true)
            && let Err(why) = self.physics.set_may_sleep(trunk, true)
        {
            self.problem(format!(
                "the trunk {trunk} could not be let to sleep again: {why}"
            ));
        }
    }

    /// Reads the felled trunks after the step: one that still hangs on its stump and leans
    /// past [`RELEASE_DEG`] is released, its plant's record set to `hinged: false` in one
    /// change taken over, so the hinge goes and the trunk goes on flying as a free body.
    pub(crate) fn settle_fellings(&mut self) {
        let released: Vec<(EntityId, EntityId)> = self
            .fellings
            .iter()
            .copied()
            .filter(|&(trunk, _)| {
                self.world
                    .entity(trunk)
                    .is_some_and(|e| lean_deg(&e.orientation()) >= RELEASE_DEG)
            })
            .collect();
        if released.is_empty() {
            return;
        }
        let mut next = self.world.clone();
        for &(_, plant) in &released {
            if let Some(felled) = next
                .entity_mut(plant)
                .and_then(Entity::plant_mut)
                .and_then(|p| p.felled.as_mut())
            {
                felled.hinged = false;
            }
        }
        if let Err(why) = self.replace_world(next) {
            // The document still says hinged, but the trunk lies: the hinge goes all the same,
            // and the sentence says why the record stayed.
            self.problem(format!(
                "a felled trunk that lies could not be released from its stump: {why}"
            ));
            for &(trunk, plant) in &released {
                self.fellings.retain(|&(_, p)| p != plant);
                self.release_hinge(trunk);
            }
        }
    }

    /// Fells the standing plant `plant` of the running world so its trunk falls towards
    /// `direction_deg`: [`fell`] on a copy of the world, taken over as a change touching the
    /// plant and the trunk it makes, so the hinge is made at once and the trunk falls from the
    /// next tick. The trunk it made. What [`fell`] refuses is the error.
    pub fn fell(&mut self, plant: EntityId, direction_deg: f64) -> Result<EntityId, SimError> {
        let species = Arc::clone(&self.plants);
        let mut next = self.world.clone();
        let trunk = fell(&mut next, plant, direction_deg, &species)?;
        self.replace_world(next)?;
        Ok(trunk)
    }

    /// Fells the plants a hit brought down: those with a `health` component at 0 that are not
    /// felled yet, each the way the round that used up its health was going
    /// ([`Sim::note_felling_direction`]), else the way the plant faces. One change for all. A
    /// plant without a trunk (a shrub at health 0) is left as it is; what else could not be
    /// felled is a sentence in `problems`.
    pub(crate) fn fell_damaged(&mut self) {
        let species = Arc::clone(&self.plants);
        let directions = std::mem::take(&mut self.fell_directions);
        let mut next = self.world.clone();
        let brought_down: Vec<(EntityId, f64, String)> = next
            .entities()
            .filter(|e| {
                e.plant().is_some_and(|p| p.felled.is_none())
                    && e.health().is_some_and(|h| h.is_down())
            })
            .filter(|e| trunk_of(e, &species).is_ok())
            .map(|e| {
                (
                    e.id,
                    directions.get(&e.id).copied().unwrap_or(e.rotation_y_deg),
                    e.name.clone(),
                )
            })
            .collect();
        if brought_down.is_empty() {
            return;
        }
        for (plant, direction_deg, name) in brought_down {
            if let Err(why) = fell(&mut next, plant, direction_deg, &species) {
                self.problem(format!(
                    "the plant {plant} (\"{name}\") was not felled: {why}"
                ));
            }
        }
        if let Err(why) = self.replace_world(next) {
            self.problem(format!(
                "a plant brought down by damage was not felled: {why}"
            ));
        }
    }

    /// Remembers the way a round was going when it hit the plant `plant`, for the felling
    /// damage brings about: the horizontal direction of the round's velocity, as a yaw.
    pub(crate) fn note_felling_direction(&mut self, plant: EntityId, velocity: [f64; 3]) {
        if let Some(yaw) = yaw_of(velocity[0], velocity[2]) {
            self.fell_directions.insert(plant, yaw);
        }
    }
}
