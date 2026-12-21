//! Felling: a tree that is cut falls as a body (`docs/design/physics.md`, *Felling and
//! breaking*).
//!
//! [`fell`] is the document edit a felling is. The plant entity keeps its recipe and records
//! the felling ([`gamecraft_world::Felled`]); it gets its stump as a `shape`, a solid cylinder
//! of the trunk's width; and a new entity, the trunk, is a cylinder as long and as wide as the
//! trunk was, with a `body` that weighs its volume at the world's wood density
//! (`physics.felling.wood_density_kg_m3`), standing on the stump and leaning
//! [`start_lean_deg`] the way it is felled to fall. Nothing else is stored: the fall follows
//! from the document.
//!
//! **The hinge.** While `felled.hinged` is true the simulation keeps the trunk hanging on its
//! stump where a cut leaves it: the edge of the stump on the side the tree falls to, where
//! the notch of the face cut closes. After every take-over ([`Sim::sync_fellings`]) a hinge of
//! the physics, a revolute joint to the world, is made satisfied where the trunk stands: its
//! axis is horizontal and at right angles to the fall direction, through the point of the
//! trunk's base rim on that side, so the trunk turns about that edge, the back of its base
//! lifting off the stump as a felled tree's does, and the fall stays in the vertical plane
//! through the direction. Its base stands a finger's width clear of the stump
//! ([`BASE_CLEARANCE_M`]) so the physics meets nothing between the two while it hangs. The
//! trunk is kept from falling asleep while it hangs (one leaning a few degrees starts slower
//! than the library's sleep threshold, and would else lie asleep on its lean forever). After
//! every step ([`Sim::settle_fellings`]) the trunk's lean from upright is read off its pose;
//! once it is past [`RELEASE_DEG`] the felling is released: `hinged` is set false in the
//! running world (a change taken over like any other, touching the plant alone, so the trunk
//! goes on flying), the hinge goes and the trunk may sleep again. From then on it is a body
//! like any other, which a machine or a character may push, with one thing done for it until
//! it lies still: its spin about its own axis is damped ([`ROLL_DAMPING_PER_S`]), because a
//! trunk's bark and branch stubs do not let it roll where a smooth cylinder on flat ground
//! rolls on forever.
//!
//! **The oracle.** A trunk is a solid cylinder of length `L` and radius `r` turning about a
//! transverse axis through a point of its base's rim: `theta'' = g ((L/2) sin theta - r cos
//! theta) / (L^2/3 + 5 r^2/4)`, with `theta` the lean from upright; it is in balance up to
//! `atan(2 r / L)`, so the start lean is past that ([`start_lean_deg`]), and the time to
//! horizontal is the integral of its energy (the tests of `gamecraft-sim` work it out): a
//! trunk 10 m long and 0.3 m wide takes 3.9 s from 5 degrees, 235 ticks.
//!
//! A plant with a `health` component is felled by damage too ([`Sim::fell_damaged`]): when a
//! hit takes its health to 0, the way the round was going.
//!
//! **Events.** Each felling is said once, as `plant_felled` ([`felled_event`]), on the tick of
//! the cut: the command's, or the hit's that used up the plant's health. A trunk that comes to
//! rest after its release is said once, as `trunk_landed`, on the tick the physics puts it to
//! sleep ([`Sim::settle_rolls`]): the moment a machine may take it up. A document that brings
//! a tree felled or its trunk lying says neither: it happened in another run.
//!
//! Nothing of this is state of its own in the hash: the record is text of the document and the
//! trunk is a body, so a world without a felled tree hashes as it did.

use std::collections::BTreeMap;
use std::sync::Arc;

use gamecraft_math::{Orientation, Portable, deg_to_rad, rad_to_deg, yaw_forward, yaw_of};
use gamecraft_world::limits::{BODY_MASS_MAX_KG, BODY_MASS_MIN_KG};
use gamecraft_world::{
    Body, Component, Entity, EntityDraft, EntityId, Felled, Scale, Shape, ShapeKind, World,
};
use serde::Serialize;

use crate::DT;
use crate::PlantSpecies;
use crate::Sim;
use crate::SimError;
use crate::events::EventKind;
use crate::physics::{JointSpec, Link, Velocity};

/// How far a felled trunk leans towards the way it is felled to fall when the felling makes
/// it, degrees from upright, at least ([`start_lean_deg`]). Upright it would stand in
/// balance and never fall (a hinge holds its base, so nothing tips it); a cut leaves a tree
/// leaning a few degrees, enough to go past its balance.
pub const START_LEAN_DEG: f64 = 5.0;

/// How far past its balance a felled trunk starts, degrees: the lean it is made with is at
/// least this over the lean it is in balance at ([`balance_lean_deg`]).
pub const PAST_BALANCE_DEG: f64 = 1.0;

/// The lean from upright, degrees, at which a trunk `trunk` hinged at the rim of its base is
/// in balance: its middle exactly over the hinge, `atan(2 r / L)`.
pub fn balance_lean_deg(trunk: &Trunk) -> f64 {
    if trunk.length_m.is_finite() && trunk.length_m > 1e-9 {
        rad_to_deg((2.0 * trunk.radius_m).patan2(trunk.length_m))
    } else {
        90.0
    }
}

/// The lean towards the way it falls that the trunk `trunk` is made with, degrees from
/// upright: [`START_LEAN_DEG`], or [`PAST_BALANCE_DEG`] past its balance ([`balance_lean_deg`])
/// when that is more (a short fat trunk balances at a large lean).
pub fn start_lean_deg(trunk: &Trunk) -> f64 {
    START_LEAN_DEG.max(balance_lean_deg(trunk) + PAST_BALANCE_DEG)
}

/// How far from upright, degrees, a hinged trunk's axis must lean for the felling to be
/// released: at 90 the trunk is horizontal, its side a hand's width over the ground
/// ([`STUMP_ABOVE_RADIUS_M`]), and from there it falls the rest of the way as a free body.
pub const RELEASE_DEG: f64 = 90.0;

/// How high a stump is at least, metres.
pub const STUMP_MIN_M: f64 = 0.3;

/// How high a stump stands over the trunk's radius, metres: a trunk hinged at its stump's edge
/// lies horizontal with its side this far over the ground, so when it is released it falls
/// that last bit onto the ground and does not hang on its stump.
pub const STUMP_ABOVE_RADIUS_M: f64 = 0.1;

/// How high the near rim of a felled trunk's base stands clear of its stump's top, metres, so
/// the physics meets nothing between the two while it hangs and the fall is the hinge's alone
/// (more than the library's prediction distance of a contact).
pub const BASE_CLEARANCE_M: f64 = 0.01;

/// How fast the roll of a released trunk dies out, per second, from its release until it
/// lies still ([`SETTLING_TICKS`] at most): its spin about its own axis and the speed it
/// rolls with, together, as what a trunk's bark and branch stubs take off the roll a smooth
/// cylinder keeps, so it settles along the way it fell.
pub const ROLL_DAMPING_PER_S: f64 = 4.0;

/// A roll slower than this, radians per second, is stopped outright while a released trunk
/// settles: the bark bites. (The ground's mesh keeps a cylinder creeping at a roll under
/// this, faster than the library lets a body sleep at.)
pub const ROLL_STICK_RADPS: f64 = 0.1;

/// How many ticks at most after its release a trunk's roll is damped: after that it is a
/// body like any other, whether it came to rest or not.
pub const SETTLING_TICKS: u32 = 300;

/// A trunk released from its stump that did not come to rest yet ([`Sim::settling`]): its roll
/// is damped for its first [`SETTLING_TICKS`], and it is watched until it sleeps, to say
/// `trunk_landed` once ([`Sim::settle_rolls`]). Not state of its own in the hash: a replay of
/// the commands brings the list back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Settling {
    /// The plant it was cut from, a stump.
    pub(crate) plant: EntityId,
    /// The trunk.
    pub(crate) trunk: EntityId,
    /// The ticks since its release.
    pub(crate) ticks: u32,
    /// Whether it was seen awake since its release: a trunk is said to land only once it moved.
    /// One released upright by a document (its `hinged` set false while it stood) may sleep
    /// where it stands before anything topples it; that is no landing.
    pub(crate) moved: bool,
}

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

/// The radius of the cylinder `entity`'s `shape` makes, metres (half its width, its middle
/// scale applied); `None` for anything else.
fn cylinder_radius(entity: &Entity) -> Option<f64> {
    let shape = entity
        .shape()
        .filter(|shape| shape.kind == ShapeKind::Cylinder)?;
    let radius = shape.size[0] * entity.scale.middle() / 2.0;
    (radius.is_finite() && radius > 1e-6).then_some(radius)
}

/// The hinge of the trunk `trunk` of the felled plant `plant`: a hinge to the world about the
/// horizontal axis at right angles to the fall direction, through the point of the trunk's
/// base rim on the side it falls to (the stump's edge there, where a cut's notch closes), as
/// [`JointSpec`] says it: the point in the trunk's own frame and in the world, the axis in the
/// trunk's own frame. `None` when either entity is gone, the plant is not felled or the trunk
/// is no cylinder: nothing to hinge, then.
pub(crate) fn hinge_spec(world: &World, trunk: EntityId, plant: EntityId) -> Option<JointSpec> {
    let entity = world.entity(trunk)?;
    let felled = world
        .entity(plant)?
        .plant()?
        .felled
        .as_ref()
        .filter(|f| f.direction_deg.is_finite())?;
    let direction = yaw_forward(felled.direction_deg);
    let flat = direction.x.phypot(direction.z);
    if !(flat.is_finite() && flat > 1e-9) {
        return None;
    }
    let orientation = entity.orientation();
    // The axis at right angles to the fall direction, horizontal, in the trunk's own frame.
    let axis = orientation.unturn([-direction.z / flat, 0.0, direction.x / flat]);
    // The fall direction in the trunk's own frame, flattened on its base, and the point of
    // the base's rim on that side.
    let towards = orientation.unturn([direction.x, 0.0, direction.z]);
    let across = towards[0].phypot(towards[2]);
    let radius = cylinder_radius(entity)?;
    if !(across.is_finite() && across > 1e-9) {
        return None;
    }
    let anchor = [
        radius * towards[0] / across,
        0.0,
        radius * towards[2] / across,
    ];
    let turned = orientation.turn(anchor);
    let other_anchor = [
        entity.position[0] + turned[0],
        entity.position[1] + turned[1],
        entity.position[2] + turned[2],
    ];
    other_anchor
        .iter()
        .all(|v| v.is_finite())
        .then_some(JointSpec {
            link: Link::Revolute {
                axis,
                limits: None,
                motor: None,
                actuator: None,
            },
            anchor,
            other_anchor: Some(other_anchor),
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
    // On the stump, leaning: lifted by what its lean dips the near rim of its base and a
    // clearance besides, so that rim, where the hinge takes it, stands just clear of the
    // stump's top and the back of its base lifts off it.
    let lean_deg = start_lean_deg(&trunk);
    let lift = trunk.radius_m * deg_to_rad(lean_deg).psin() + BASE_CLEARANCE_M;
    let top = [
        entity.position[0],
        entity.position[1] + stump * scale.y + lift,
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
    let lean = Orientation::leaning([direction.x, 1.0, direction.z], lean_deg, 0.0);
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

/// The event of the felling of the plant `plant` of `world`: `plant_felled` with the plant, the
/// trunk its record names and the way it falls ([`fell`] made them), cut by `who` when a
/// character did. `None` for a plant that is not felled or names no trunk that is in the world.
/// The one the `plant.fell` command says ([`Sim::fell`] says it itself) and the one the tick
/// says for a plant damage brought down.
pub fn felled_event(world: &World, plant: EntityId, who: Option<EntityId>) -> Option<EventKind> {
    let entity = world.entity(plant)?;
    let felled = entity.plant()?.felled.as_ref()?;
    let trunk = felled.trunk?;
    if !felled.direction_deg.is_finite() || world.entity(trunk).is_none() {
        return None;
    }
    Some(EventKind::PlantFelled {
        target: plant,
        trunk,
        direction_deg: felled.direction_deg,
        who,
    })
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
        for &(trunk, plant) in &before {
            if kept.iter().any(|&(t, _)| t == trunk) {
                continue;
            }
            self.release_hinge(trunk, plant);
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

    /// Takes the hinge off the trunk `trunk` of the felled plant `plant`, lets it sleep again
    /// and notes it as settling: its roll is damped from now until it lies still or
    /// [`SETTLING_TICKS`] have passed, and it is watched until it sleeps, to say it landed.
    fn release_hinge(&mut self, trunk: EntityId, plant: EntityId) {
        self.physics.remove_joint(trunk);
        if !self.settling.iter().any(|s| s.trunk == trunk) {
            self.settling.push(Settling {
                plant,
                trunk,
                ticks: 0,
                moved: false,
            });
        }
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
    /// change taken over, so the hinge goes and the trunk goes on flying as a free body. Then
    /// the roll of every trunk released and not yet at rest is damped
    /// ([`ROLL_DAMPING_PER_S`]): a trunk settles along the way it fell, and lies still. What
    /// came to rest: a `trunk_landed` for each, in the order of the trunks' ids.
    pub(crate) fn settle_fellings(&mut self) -> Vec<EventKind> {
        self.release_lying();
        self.settle_rolls()
    }

    /// Releases the felled trunks that lean past [`RELEASE_DEG`].
    fn release_lying(&mut self) {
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
                self.release_hinge(trunk, plant);
            }
        }
    }

    /// Damps the spin about their own axis of the trunks released and not yet at rest, for no
    /// longer than [`SETTLING_TICKS`] after their release, and watches each until it sleeps:
    /// the tick a trunk that moved since its release first sleeps, it came to rest, and
    /// `trunk_landed` says so, once, while its stump is still in the world. A trunk that is
    /// gone, no body any longer, or whose stump went, leaves the list unsaid. In the order of
    /// their ids, so the damping is the same on every run. The events too, each made from what
    /// the list keeps: no walk of the world.
    fn settle_rolls(&mut self) -> Vec<EventKind> {
        let mut landed: Vec<Settling> = Vec::new();
        if !self.settling.is_empty() {
            let share = ROLL_DAMPING_PER_S * DT / (1.0 + ROLL_DAMPING_PER_S * DT);
            let settling = std::mem::take(&mut self.settling);
            let mut kept = Vec::with_capacity(settling.len());
            for mut s in settling {
                let trunk = s.trunk;
                let Some(axis) = self
                    .world
                    .entity(trunk)
                    .map(|e| e.orientation().turn([0.0, 1.0, 0.0]))
                else {
                    continue;
                };
                // No answer: no body any longer (the entity's `body` was taken off).
                let Ok(resting) = self.physics.is_sleeping(trunk) else {
                    continue;
                };
                s.moved |= !resting;
                if resting {
                    if s.moved && self.world.entity(s.plant).is_some() {
                        landed.push(s);
                    }
                    continue;
                }
                if s.ticks < SETTLING_TICKS {
                    let velocity = self.physics.velocity(trunk).unwrap_or(Velocity::ZERO);
                    // Its spin about its own axis, and the way it rolls for it: the horizontal
                    // direction at right angles to the axis. Both are damped together, or the
                    // ground's grip would spin it up again from its slide.
                    let along = velocity.angular[0] * axis[0]
                        + velocity.angular[1] * axis[1]
                        + velocity.angular[2] * axis[2];
                    let roll = [along * axis[0], along * axis[1], along * axis[2]];
                    let flat = axis[0].phypot(axis[2]);
                    let rolling = if flat > 1e-9 {
                        [-axis[2] / flat, 0.0, axis[0] / flat]
                    } else {
                        [0.0; 3]
                    };
                    let rolling_speed =
                        velocity.linear[0] * rolling[0] + velocity.linear[2] * rolling[2];
                    let share = if along.abs() < ROLL_STICK_RADPS {
                        1.0
                    } else {
                        share
                    };
                    let damped = Velocity {
                        linear: [
                            velocity.linear[0] - rolling[0] * rolling_speed * share,
                            velocity.linear[1],
                            velocity.linear[2] - rolling[2] * rolling_speed * share,
                        ],
                        angular: [
                            velocity.angular[0] - roll[0] * share,
                            velocity.angular[1] - roll[1] * share,
                            velocity.angular[2] - roll[2] * share,
                        ],
                    };
                    if damped.is_finite() {
                        let given = self.physics.slow_down(trunk, damped);
                        if let Err(why) = given {
                            self.problem(format!(
                                "the roll of the released trunk {trunk} could not be damped: {why}"
                            ));
                        }
                    }
                }
                s.ticks = s.ticks.saturating_add(1);
                kept.push(s);
            }
            self.settling = kept;
        }
        landed.sort_unstable_by_key(|s| s.trunk);
        landed
            .into_iter()
            .map(|s| EventKind::TrunkLanded {
                target: s.plant,
                trunk: s.trunk,
            })
            .collect()
    }

    /// Fells the standing plant `plant` of the running world so its trunk falls towards
    /// `direction_deg`: [`fell`] on a copy of the world, taken over as a change touching the
    /// plant and the trunk it makes, so the hinge is made at once and the trunk falls from the
    /// next tick. `plant_felled` is said with the next events, naming nobody. The trunk it
    /// made. What [`fell`] refuses is the error, and nothing is said.
    pub fn fell(&mut self, plant: EntityId, direction_deg: f64) -> Result<EntityId, SimError> {
        let species = Arc::clone(&self.plants);
        let mut next = self.world.clone();
        let trunk = fell(&mut next, plant, direction_deg, &species)?;
        self.replace_world(next)?;
        if let Some(kind) = felled_event(&self.world, plant, None) {
            self.raise(kind);
        }
        Ok(trunk)
    }

    /// Fells the plants damage brought down: among `at_stake` (the entities a round hit or
    /// a change brought to no health, in the order of their ids), those with a `health`
    /// component at 0 that are not felled yet, each the way the round that used up its health
    /// was going ([`Sim::note_felling_direction`]), else the way the plant faces. One change
    /// for all. A plant without a trunk (a shrub at health 0) is left as it is; what else
    /// could not be felled is a sentence in `problems`. `shooters` names, by entity at stake,
    /// the shooter of the last round that hit it this tick: the one that cut each tree, for
    /// the `plant_felled` the tick says for it. The events, in the order of the plants' ids.
    pub(crate) fn fell_damaged(
        &mut self,
        at_stake: &[EntityId],
        shooters: &BTreeMap<EntityId, EntityId>,
    ) -> Vec<EventKind> {
        let species = Arc::clone(&self.plants);
        let directions = std::mem::take(&mut self.fell_directions);
        let brought_down: Vec<(EntityId, f64, String)> = at_stake
            .iter()
            .filter_map(|&id| self.world.entity(id))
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
            return Vec::new();
        }
        let mut next = self.world.clone();
        let mut felled: Vec<(EntityId, EntityId)> = Vec::with_capacity(brought_down.len());
        for (plant, direction_deg, name) in brought_down {
            match fell(&mut next, plant, direction_deg, &species) {
                Ok(trunk) => felled.push((plant, trunk)),
                Err(why) => self.problem(format!(
                    "the plant {plant} (\"{name}\") was not felled: {why}"
                )),
            }
        }
        if let Err(why) = self.replace_world(next) {
            self.problem(format!(
                "a plant brought down by damage was not felled: {why}"
            ));
            return Vec::new();
        }
        felled
            .into_iter()
            .filter_map(|(plant, _)| {
                felled_event(&self.world, plant, shooters.get(&plant).copied())
            })
            .collect()
    }

    /// Remembers the way a round was going when it hit the plant `plant`, for the felling
    /// damage brings about: the horizontal direction of the round's velocity, as a yaw.
    pub(crate) fn note_felling_direction(&mut self, plant: EntityId, velocity: [f64; 3]) {
        if let Some(yaw) = yaw_of(velocity[0], velocity[2]) {
            self.fell_directions.insert(plant, yaw);
        }
    }
}
