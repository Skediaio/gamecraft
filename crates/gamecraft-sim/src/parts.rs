//! The separable parts of a launcher (`docs/design/clips.md`, *Held part states* and *Loose
//! parts*): the state of each held part a running launcher has (the cover, the bolt, the
//! selector; [`gamecraft_world::PartStates`]), and the loose parts it throws, spent cases and
//! an empty magazine, as rigid bodies of their own small physics world.
//!
//! The held parts are plain state, in the state hash, moved by the shots: the cover opens at
//! the first shot and is closed again only by `launcher.part`; the bolt goes back on the shot
//! that empties the magazine and home when the reload ends or `launcher.charge` sends it; the
//! selector starts where the document says and follows the fire mode, and `launcher.part`
//! moves it too.
//!
//! A loose part is a rigid body behind the physics adapter ([`crate::physics`]), in a world of
//! its own that exists only while a part is loose: the ground under where the last part was
//! thrown (a patch of the terrain's triangles), the solids within reach of it, and the parts.
//! It starts at the frame of the socket it comes out of, on the weapon's model where a picture
//! draws it ([`weapon_of`]), as the body's posture has it carried ([`carried`]). A part lives
//! `life_s` and is in the state hash while it does:
//! the same shots give the same parts at the same places. A world whose launchers declare
//! none throws nothing and hashes as it always did.

use crate::combat::{Fired, cone_offset, lower_to_bore};
use crate::physics::{Dynamic, Material, Physics, Pose, Shape, Velocity};
use crate::stance::Posture;
use crate::{DT, SpatialIndex, colliders};
use gamecraft_math::{DMat4, DQuat, DVec3, Portable, Rng, StateHasher, deg_to_rad};
use gamecraft_world::attachments::{self, Shown};
use gamecraft_world::{
    AmmoCase, DROPS_ON, Entity, EntityId, FireMode, HeightField, Launcher, NodePart, Part,
    PartRole, PartStates, World,
};
use std::collections::BTreeMap;

/// The label of the seeded stream a throw draws its spread and its spin from (`Rng::fork`):
/// apart from the dispersion's.
pub const LABEL_THROW: u64 = 0x7C40_7A07_0000_0001;
/// The high bit of the body number of a loose part: no entity has such an id, and the parts
/// sort after every solid of their world.
pub const LOOSE_BIT: u64 = 1 << 62;
/// How far around a thrown part the solids of the world are colliders of its world, metres.
pub const REACH_M: f64 = 6.0;
/// Half the width of the ground patch under a thrown part, in cells of the height field.
pub const PATCH_CELLS: usize = 8;
/// Coulomb friction of a loose part.
const FRICTION: f64 = 0.6;
/// Restitution of a loose part: brass on a floor gives a little.
const RESTITUTION: f64 = 0.2;
/// The spin of a dropped magazine, revolutions per second: it tumbles as it falls out.
const DROP_SPIN_RPS: f64 = 1.5;
/// The speed a dropped magazine leaves the weapon at, metres per second, downwards: it falls
/// out of the well.
const DROP_SPEED_MPS: f64 = 0.5;
/// Most solids a thrown part's world holds: what it can meet within reach.
const MAX_REACH_SOLIDS: usize = 256;
/// Most draws the axis of a spin takes: a rejection sampling that ends, whatever comes.
const MAX_AXIS_DRAWS: usize = 32;
/// The mark of the loose parts in the state hash.
const HASH_MARK_LOOSE: u64 = 0x1005_E0A8_7000_0001;
/// The body number of the ground patch of the loose parts' world.
const GROUND: u64 = 0;

/// One loose part of a launcher, as the picture draws it and the state hash takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Loose {
    /// Numbers the parts of a run from 1.
    pub id: u64,
    /// The entity whose launcher threw it.
    pub entity: EntityId,
    /// The asset of that entity's model: the part is a node of it.
    pub asset: String,
    /// The node, by base name.
    pub node: String,
    /// The tick it was thrown in.
    pub born_tick: u64,
    /// The last tick it is in the world.
    pub until_tick: u64,
    /// Where the node's frame is: its origin and its turn, as the body stands.
    pub pose: Pose,
    /// How fast it moves.
    pub velocity: Velocity,
    /// At rest, and not stepped until something touches it.
    pub sleeping: bool,
    /// The node of the launcher's model this part stands for, by base name: while the part
    /// is loose that node draws nothing ([`crate::Sim::out_nodes`]). A spent case stands for
    /// the launcher's `ejects.node`, from whatever asset it is drawn; the magazine dropped on
    /// a reload stands for none (the reload says so).
    pub stands_for: Option<String>,
    /// The socket it came out of and where that was at the shot ([`Outlet`]): what the
    /// picture takes to hand the part over from the drawn weapon's port in the first person
    /// (`docs/design/clips.md`, *Loose parts*). Not hashed: it follows from the shot.
    pub outlet: Outlet,
    /// The magazine item the part stands for: when the part rests or its life ends, the item
    /// is put on the ground there ([`Rested`]). `None` for a part that is only a picture.
    pub item: Option<EntityId>,
}

/// A loose part that stood for an item and is over: where the item goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rested {
    /// The item.
    pub item: EntityId,
    /// Where the part lay, world metres.
    pub position: [f64; 3],
}

/// Where a loose part came out of its weapon, as the simulation had it at the shot.
#[derive(Clone, Debug, PartialEq)]
pub struct Outlet {
    /// The socket, by name without the `socket_` prefix (`ejects.socket`, `drops.socket`).
    pub socket: String,
    /// The socket's frame in the world at the shot: on the weapon as the body carries it in
    /// its posture ([`carried`]), where a picture draws it.
    pub pose: Pose,
}

/// What a launcher threw in a tick, as [`crate::Sim::shoot`] noted it: thrown once the
/// shooter is no longer borrowed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Thrown {
    /// The launcher.
    pub entity: EntityId,
    /// The tick: what the part is stamped with.
    pub tick: u64,
    /// A spent case (every shot), else the empty magazine.
    pub case: bool,
    /// The launcher's shot number: what the throw's draw is numbered by.
    pub number: u64,
    /// How fast the weapon moves, metres per second: the part starts with it.
    pub carrying: [f64; 3],
    /// The case asset of the round the shot fired, when it has one: the part is its node
    /// (`node`, else the launcher's `ejects.node`) of that asset, not of the weapon's model.
    pub case_of: Option<AmmoCase>,
    /// The magazine item this part stands for, taken out of the world while it flies and put
    /// on the ground where the part rests (`crate::kit`); `None` for any other part.
    pub item: Option<EntityId>,
    /// The posture of the body that threw it, at the shot: where it carried its weapon
    /// ([`carried`]).
    pub posture: Posture,
}

/// What a launcher did in a tick that throws a part: a spent case on a shot, the empty
/// magazine on the shot that started a reload, as [`Thrown`] takes them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ThrowOf {
    /// The launcher.
    pub entity: EntityId,
    /// The tick: what the part is stamped with.
    pub tick: u64,
    /// What it did.
    pub fired: Fired,
    /// Whether it declares `ejects` and `drops`.
    pub ejects: bool,
    pub drops: bool,
    /// The launcher's shot number: what the throw's draw is numbered by.
    pub number: u64,
    /// How fast the weapon moves, metres per second: the part starts with it.
    pub carrying: [f64; 3],
    /// The case asset of the round the shot fired, when it has one ([`Thrown::case_of`]).
    pub case_of: Option<AmmoCase>,
    /// The posture of the body that fired, at the shot: where it carried its weapon
    /// ([`carried`]).
    pub posture: Posture,
}

/// A held part as a picture draws it: the node, by base name, and the clip whose last pose the
/// part holds; `None` for a state that is data only, which draws the node as it rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartClip {
    /// The node, by base name.
    pub node: String,
    /// The clip whose last pose the part holds, by name; `None` for a state without one.
    pub clip: Option<String>,
}

/// The parts a launcher throws for what it did: the case of a shot, the magazine of the shot
/// that started a reload (`docs/design/clips.md`, *Loose parts*).
pub(crate) fn thrown(shot: ThrowOf) -> impl Iterator<Item = Thrown> {
    fn part(shot: &ThrowOf, case: bool) -> Thrown {
        Thrown {
            entity: shot.entity,
            tick: shot.tick,
            case,
            number: shot.number,
            carrying: shot.carrying,
            // Only the case of a shot is the round's; a magazine dropped is the launcher's own.
            case_of: shot.case_of.clone().filter(|_| case),
            item: None,
            posture: shot.posture,
        }
    }
    let case = shot.ejects.then(|| part(&shot, true));
    let magazine = (shot.drops && shot.fired.reloads()).then(|| part(&shot, false));
    case.into_iter().chain(magazine)
}

/// Moves the held parts of a launcher for what it did in a tick, in `states`: the cover opens
/// at a shot, the bolt goes back at the shot that empties the magazine. It stays back until
/// `launcher.charge` sends it home ([`crate::Sim::charge`]): the reload that follows does not
/// move it. A part the launcher does not declare has no entry, and is left alone.
pub(crate) fn on_shot(states: &mut PartStates, fired: Fired) {
    if fired.fires()
        && let Some(open) = states.get_mut(&PartRole::Cover)
        && open.as_str() == Part::CLOSED
    {
        *open = Part::OPEN.to_string();
    }
    if let Some(bolt) = states.get_mut(&PartRole::Bolt)
        && fired.reloads()
    {
        *bolt = Part::BACK.to_string();
    }
}

/// Puts the selector lever of the launcher `id` at the state of the fire mode `mode`, in the
/// held parts of the running world: when the launcher declares the lever with a state of that
/// name and the simulation keeps its parts. `false` when nothing moved: no selector declared,
/// no state of that mode, the lever not kept, or already there (then no clip is played either).
pub(crate) fn follow_selector(
    held: &mut BTreeMap<EntityId, PartStates>,
    id: EntityId,
    launcher: &Launcher,
    mode: FireMode,
) -> bool {
    let Some((_, states)) = launcher.part(PartRole::Selector) else {
        return false;
    };
    if !states.contains_key(mode.name()) {
        return false;
    }
    let Some(held) = held.get_mut(&id) else {
        return false;
    };
    if held
        .get(&PartRole::Selector)
        .is_some_and(|state| state == mode.name())
    {
        return false;
    }
    held.insert(PartRole::Selector, mode.name().to_string());
    true
}

/// The world of the loose parts: nothing at all while none is loose.
#[derive(Clone, Debug, Default)]
pub(crate) struct LooseWorld {
    /// The physics of the parts, made when the first is thrown and dropped with the last.
    physics: Option<Physics>,
    /// The parts, in id order.
    parts: Vec<Loose>,
    /// The id of the next part.
    next_id: u64,
    /// Where the ground patch stands, in cells of the height field.
    patch: Option<(isize, isize)>,
    /// The solids within reach that are colliders of the world.
    solids: Vec<EntityId>,
    /// Whether a refusal of the physics was said: once for a run, not once a shot.
    said: bool,
    /// Items whose part was taken out to make room, waiting to land ([`LooseWorld::step`]).
    pending_rest: Vec<Rested>,
}

impl LooseWorld {
    /// Whether nothing is loose.
    pub(crate) fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The id the next part gets: a part was thrown when it moved.
    pub(crate) fn next_id(&self) -> u64 {
        self.next_id
    }

    /// The loose parts, in id order.
    pub(crate) fn parts(&self) -> &[Loose] {
        &self.parts
    }

    /// Throws the part of `thrown` from the launcher of `entity`: a spent case out of
    /// `ejects.socket`, along the socket's +X within its cone; the magazine out of
    /// `drops.socket`, dropped; from where the body carried the weapon in its posture at the
    /// shot ([`carried`]). Nothing comes of a launcher that declares neither, whose
    /// model the host did not measure the nodes or the socket of, or whose node has no box:
    /// there is nothing to draw then. A refusal of the physics is a sentence, said by the
    /// simulation once.
    pub(crate) fn throw(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        index: &SpatialIndex,
        entity: &Entity,
        launcher: &Launcher,
        thrown: &Thrown,
    ) -> Option<String> {
        // What it throws and how: a case as `ejects` says it, the magazine as `drops` does
        // when it is dropped on what happened.
        let (e_node, socket, speed_mps, spread_deg, spin_rps, mass_kg, life_s, down) =
            if thrown.case {
                let e = launcher.ejects.as_deref()?;
                (
                    &e.node,
                    &e.socket,
                    e.speed_mps,
                    e.spread_deg,
                    e.spin_rps,
                    e.mass_kg,
                    e.life_s,
                    false,
                )
            } else {
                let d = launcher.drops.as_deref().filter(|d| d.on == DROPS_ON)?;
                (
                    &d.node,
                    &d.socket,
                    DROP_SPEED_MPS,
                    0.0,
                    DROP_SPIN_RPS,
                    d.mass_kg,
                    d.life_s,
                    true,
                )
            };
        // The weapon that has the socket, where a picture draws a body that stands tall; the
        // part is of its model.
        let (weapon, mounted) = weapon_of(world, entity, socket)?;
        if !mounted.to_cols_array().iter().all(|v| v.is_finite()) {
            return None;
        }
        let port: &gamecraft_world::Socket = world.model_sockets(&weapon)?.get(socket)?;
        if !port
            .position
            .iter()
            .chain(&port.rotation)
            .all(|v| v.is_finite())
        {
            return None;
        }
        // Where the body carried it when the part came loose.
        let frame = carried(mounted, entity, &thrown.posture, launcher, port);
        if !frame.to_cols_array().iter().all(|v| v.is_finite()) {
            return None;
        }
        // The launcher's own node, where it rests in the weapon's model: where the part
        // starts from.
        let own: Option<&NodePart> = world.model_nodes(&weapon)?.get(e_node);
        // What is drawn and what collides: the round's own case, when the shot names one and
        // the host measured its asset and the node (`Ammo::case`; the node it names, else
        // the launcher's own); else the launcher's own node of the weapon's model.
        let round_case = thrown.case_of.as_ref().and_then(|case| {
            let node = case.node.as_deref().unwrap_or(e_node);
            let part = world.model_nodes(&case.asset)?.get(node)?;
            Some((case.asset.as_str(), node, part))
        });
        let (asset, node, part): (&str, &str, &NodePart) =
            round_case.unwrap_or((weapon.as_str(), e_node, own?));
        let bounds = part.bounds.as_ref().filter(|b| b.is_valid())?;
        if !part
            .position
            .iter()
            .chain(&part.rotation)
            .all(|v| v.is_finite())
        {
            return None;
        }
        // The node's frame in the world: where the launcher's own node rests in the model,
        // or, for a case of the round's own asset in a model without that node, the port.
        let start = match own {
            Some(own) => DMat4::from_rotation_translation(
                DQuat::from_array(own.rotation),
                DVec3::from_array(own.position),
            ),
            None => DMat4::from_rotation_translation(
                DQuat::from_array(port.rotation),
                DVec3::from_array(port.position),
            ),
        };
        let (scale, turn, _) = frame.to_scale_rotation_translation();
        let node_frame = frame * start;
        let (_, node_turn, node_at) = node_frame.to_scale_rotation_translation();
        let position = node_at.to_array();
        let rotation = normalised(node_turn).to_array();
        // As the throw always took it: a unit turn up to the rounding, and not normalised
        // again here, so the throw's bits are those of every run before the outlet was kept.
        let port_turn = turn * DQuat::from_array(port.rotation);
        let outlet = Pose {
            position: frame
                .transform_point3(DVec3::from_array(port.position))
                .to_array(),
            rotation: normalised(port_turn).to_array(),
        };
        if !position
            .iter()
            .chain(&rotation)
            .chain(turn.to_array().iter())
            .chain(scale.to_array().iter())
            .all(|v| v.is_finite())
        {
            return None;
        }
        // The throw's draw: within the cone around the port's +X (downwards for a drop), and
        // the axis it spins about. Numbered by the launcher's shot, from the world's seed: the
        // same shot throws the same way on every run.
        let mut rng = Rng::new(world.seed)
            .fork(LABEL_THROW)
            .fork(thrown.entity.0)
            .fork(thrown.number);
        let out = if down {
            DVec3::NEG_Y
        } else {
            normalised_vec(port_turn * DVec3::X)
        };
        // The cone's half-angle in radians, as the dispersion's `cone_offset` takes its
        // milli-radians; what it draws is in radians.
        let (dy, dp) = cone_offset(&mut rng, deg_to_rad(spread_deg) * 1e3);
        let up = normalised_vec(turn * DVec3::Y);
        let dir = turn_about(out, dy, dp, up);
        // Within what the physics gives a body: a speed and a turn a tick.
        let spin = (spin_rps * core::f64::consts::TAU).min(crate::physics::MAX_ANGULAR_SPEED_RADPS);
        let angular = unit_axis(&mut rng) * spin;
        let speed_mps = speed_mps.min(crate::physics::MAX_SPEED_MPS);
        if !dir
            .to_array()
            .iter()
            .chain(&angular.to_array())
            .all(|v| v.is_finite())
        {
            return None;
        }
        // The collider: the node's box, where it stands around the node's origin.
        let half = DVec3::from_array(bounds.half());
        let centre = DVec3::from_array(bounds.center());
        let at = (DQuat::from_array(part.rotation).inverse()
            * (centre - DVec3::from_array(part.position)))
        .to_array();
        let shape = Shape::Cuboid {
            half: half.to_array(),
        };
        let ticks = (life_s / DT).round();
        if !(ticks.is_finite() && ticks >= 1.0 && ticks <= u64::MAX as f64) {
            return None;
        }
        let until_tick = thrown.tick.saturating_add(ticks as u64);
        self.make_room(world, heights, index, position);
        let physics = self.physics.as_mut()?;
        let id = self.next_id.max(1);
        // The weapon's own speed and the throw's.
        let linear = dir * speed_mps + DVec3::from_array(thrown.carrying);
        if !linear.to_array().iter().all(|v| v.is_finite()) {
            return None;
        }
        let velocity = Velocity {
            linear: linear.to_array(),
            angular: angular.to_array(),
        };
        let pose = Pose { position, rotation };
        let made = physics.add_dynamic(
            EntityId(LOOSE_BIT | id),
            pose,
            shape,
            at,
            Dynamic { mass_kg, velocity },
            Material {
                friction: FRICTION,
                restitution: RESTITUTION,
            },
        );
        if let Err(why) = made {
            return self.refused(why.to_string(), thrown.entity);
        }
        self.next_id = id.saturating_add(1);
        // The most there are is the cap: the oldest goes first (an item it stood for lands
        // where it lay).
        while self.parts.len() >= gamecraft_world::limits::LOOSE_PARTS_MAX {
            let oldest = self.parts.first()?;
            let (id, item, position) = (oldest.id, oldest.item, oldest.pose.position);
            self.pending_rest
                .extend(item.map(|item| Rested { item, position }));
            self.take(id);
        }
        self.parts.push(Loose {
            id,
            entity: thrown.entity,
            asset: asset.to_string(),
            node: node.to_string(),
            born_tick: thrown.tick,
            until_tick,
            pose,
            velocity,
            sleeping: false,
            stands_for: (!down).then(|| e_node.to_string()),
            outlet: Outlet {
                socket: socket.to_string(),
                pose: outlet,
            },
            item: thrown.item,
        });
        None
    }

    /// The sentence of a refusal, the first one of a run.
    fn refused(&mut self, why: String, entity: EntityId) -> Option<String> {
        if self.said {
            return None;
        }
        self.said = true;
        Some(format!(
            "a loose part of launcher {entity} was not thrown: {why}"
        ))
    }

    /// Makes the world when there was none, with the ground under `at` and the solids within
    /// reach of it.
    fn make_room(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        index: &SpatialIndex,
        at: [f64; 3],
    ) {
        if self.physics.is_none() {
            self.physics = Some(Physics::new());
            self.patch = None;
            self.solids.clear();
        }
        // The ground patch follows the shooter: a new one where a part is thrown far from the
        // one before. What lies off it falls until its life is over.
        if let Some(cell) = heights.and_then(|h| cell_of(h, at)) {
            let far = self.patch.is_none_or(|p| {
                (cell.0 - p.0).unsigned_abs() > PATCH_CELLS / 2
                    || (cell.1 - p.1).unsigned_abs() > PATCH_CELLS / 2
            });
            if far && let (Some(h), Some(physics)) = (heights, self.physics.as_mut()) {
                let _ = physics.remove(EntityId(LOOSE_BIT | GROUND));
                let (vertices, triangles) = patch(h, cell);
                let made = physics.add_fixed_trimesh(
                    EntityId(LOOSE_BIT | GROUND),
                    &vertices,
                    &triangles,
                    Material {
                        friction: FRICTION,
                        restitution: 0.0,
                    },
                );
                self.patch = made.ok().map(|()| cell);
            }
        }
        // The solids within reach of the part, each once.
        for id in index.near([at[0], at[2]], REACH_M) {
            if self.solids.len() >= MAX_REACH_SOLIDS || self.solids.contains(&id) {
                continue;
            }
            let Some(entity) = world.entity(id) else {
                continue;
            };
            let Some(fixed) = colliders::fixed(world, entity, heights) else {
                continue;
            };
            let Some(physics) = self.physics.as_mut() else {
                return;
            };
            let material = Material {
                friction: colliders::FIXED_FRICTION,
                restitution: 0.0,
            };
            let made = match fixed {
                colliders::Fixed::Shape { pose, shape, at } => {
                    physics.add_fixed(id, pose, shape, at, material)
                }
                colliders::Fixed::Boxes { boxes, own } => {
                    physics.add_fixed_cuboids_mounted(id, &boxes, own, material)
                }
                colliders::Fixed::Hulls { hulls, mounted } => {
                    physics.add_fixed_hulls(id, &hulls, &mounted, material)
                }
                colliders::Fixed::Prism { pose, mesh } => {
                    physics.add_fixed_prism(id, pose, &mesh, material)
                }
                colliders::Fixed::Meshes { meshes, mounted } => {
                    physics.add_fixed_meshes(id, &meshes, &mounted, material)
                }
            };
            if made.is_ok() {
                self.solids.push(id);
            }
        }
    }

    /// Steps the parts one tick and takes out what is over: past its life (`tick` is the tick
    /// that just ended), or no longer at a finite place within the world. The world goes with
    /// the last of them.
    pub(crate) fn step(&mut self, tick: u64) -> Vec<Rested> {
        let mut rested = std::mem::take(&mut self.pending_rest);
        let Some(physics) = self.physics.as_mut() else {
            return rested;
        };
        if physics.has_dynamic() {
            physics.step();
        }
        let mut gone = Vec::new();
        for index in 0..self.parts.len() {
            let Some(id) = self.parts.get(index).map(|p| p.id) else {
                break;
            };
            let body = EntityId(LOOSE_BIT | id);
            let pose = physics.pose(body).ok();
            let mut there = false;
            if let Some(pose) = pose.filter(|p| p.is_finite() && in_the_world(&p.position))
                && let Some(part) = self.parts.get_mut(index)
            {
                part.velocity = physics.velocity(body).unwrap_or(part.velocity);
                part.sleeping = physics.is_sleeping(body).unwrap_or(false);
                part.pose = pose;
                there = true;
            }
            let over = self.parts.get(index).is_some_and(|p| tick >= p.until_tick);
            // A part that stands for an item is over as soon as it lies still.
            let lies = self
                .parts
                .get(index)
                .is_some_and(|p| p.item.is_some() && p.sleeping);
            if over || !there || lies {
                if let Some(part) = self.parts.get(index)
                    && let Some(item) = part.item
                {
                    rested.push(Rested {
                        item,
                        position: part.pose.position,
                    });
                }
                gone.push(id);
            }
        }
        for id in gone {
            self.take(id);
        }
        if self.parts.is_empty() {
            self.clear();
        }
        rested
    }

    /// Takes part `id` out: of the world and of the list.
    fn take(&mut self, id: u64) {
        if let Some(physics) = self.physics.as_mut() {
            physics.remove(EntityId(LOOSE_BIT | id));
        }
        self.parts.retain(|p| p.id != id);
    }

    /// Forgets everything: nothing is loose.
    pub(crate) fn clear(&mut self) {
        self.physics = None;
        self.parts.clear();
        self.patch = None;
        self.solids.clear();
    }

    /// Feeds the parts to `hasher`: the next id, their number and every body as the physics
    /// writes it, in id order.
    pub(crate) fn write_state(&self, hasher: &mut StateHasher) {
        hasher.write_u64(HASH_MARK_LOOSE);
        hasher.write_u64(self.next_id);
        hasher.write_u64(self.parts.len() as u64);
        if let Some(physics) = &self.physics {
            physics.write_state(hasher);
        }
    }
}

/// The ground patch of `field` around cell `cell`: the samples within [`PATCH_CELLS`] of it
/// on each side, each cell split along the diagonal from (col, row) to (col + 1, row + 1) as
/// the terrain's own collider is, wound to face up.
fn patch(field: &HeightField, cell: (isize, isize)) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let (mut vertices, mut triangles) = (Vec::new(), Vec::new());
    let (cell_m, [x0, z0]) = (field.cell_m(), field.min());
    let (lo_c, lo_r) = (cell.0 - PATCH_CELLS as isize, cell.1 - PATCH_CELLS as isize);
    let side = 2 * PATCH_CELLS + 1;
    // The height of the sample of the patch's (c, r), where the field has it.
    let height = |c: usize, r: usize| -> Option<f64> {
        let (col, row) = (lo_c + c as isize, lo_r + r as isize);
        if col < 0 || row < 0 {
            return None;
        }
        let sample = field.sample(col as usize, row as usize)?;
        (f64::from(sample).is_finite()).then(|| f64::from(sample))
    };
    for r in 0..side {
        for c in 0..side {
            if let Some(y) = height(c, r) {
                vertices.push([
                    x0 + (lo_c + c as isize) as f64 * cell_m,
                    y,
                    z0 + (lo_r + r as isize) as f64 * cell_m,
                ]);
            }
        }
    }
    for r in 0..side.saturating_sub(1) {
        for c in 0..side.saturating_sub(1) {
            // Only a cell whose every sample exists: a hole at the field's border is no cell.
            if height(c, r).is_none()
                || height(c + 1, r).is_none()
                || height(c, r + 1).is_none()
                || height(c + 1, r + 1).is_none()
            {
                continue;
            }
            let at = |c: usize, r: usize| u32::try_from(r * side + c).ok();
            if let (Some(a), Some(b), Some(d), Some(e)) =
                (at(c, r), at(c + 1, r), at(c, r + 1), at(c + 1, r + 1))
            {
                triangles.push([a, e, b]);
                triangles.push([a, d, e]);
            }
        }
    }
    (vertices, triangles)
}

/// The cell of `field` the point `at` is over, as signed numbers (outside the field: where it
/// would be). `None` without a usable cell size or point.
fn cell_of(field: &HeightField, at: [f64; 3]) -> Option<(isize, isize)> {
    let cell = field.cell_m();
    if !(cell.is_finite() && cell > 0.0) || !at[0].is_finite() || !at[2].is_finite() {
        return None;
    }
    let [x0, z0] = field.min();
    let col = ((at[0] - x0) / cell).floor();
    let row = ((at[2] - z0) / cell).floor();
    let col = isize::try_from(col as i128).unwrap_or(isize::MAX);
    let row = isize::try_from(row as i128).unwrap_or(isize::MAX);
    Some((col, row))
}

/// Whether a place is a finite point within the world's coordinate limit.
fn in_the_world(position: &[f64; 3]) -> bool {
    position
        .iter()
        .all(|v| v.is_finite() && v.abs() <= gamecraft_world::limits::MAX_COORDINATE_M)
}

/// The node of a model's visible top round, the round the magazine feeds next, and what the
/// name of a variant of it starts with: `round_top.<ammo id>`, one node per round the
/// magazine may feed, of which the next round's is drawn (`docs/design/clips.md`, *The top
/// round*).
pub const TOP_ROUND: &str = gamecraft_world::TOP_ROUND_NODE;
pub const TOP_ROUND_VARIANT: &str = gamecraft_world::TOP_ROUND_VARIANT_PREFIX;

/// The model that shows the top round of the launcher of `entity`: its own model when that
/// has a top round (the node or a variant of it), else the first attachment shown on it that
/// has one (a character's rifle in its hand). `None` when no model of the entity has one or
/// the host did not measure it.
pub(crate) fn top_round_model(world: &World, entity: &Entity) -> Option<String> {
    let has_top = |asset: &str| {
        world.model_nodes(asset).is_some_and(|nodes| {
            nodes.contains_key(TOP_ROUND) || nodes.keys().any(|k| k.starts_with(TOP_ROUND_VARIANT))
        })
    };
    let model = entity.model()?;
    if has_top(&model.asset) {
        return Some(model.asset.clone());
    }
    let shown: Vec<Shown> = attachments::shown(model);
    shown
        .iter()
        .find(|a| has_top(&a.asset))
        .map(|a| a.asset.clone())
}

/// The weapon of the launcher of `entity` that has the socket `socket`: its own model when it
/// has the socket, else the first attachment shown on it that has it (a character's rifle in
/// its hand). With the model's frame in the world, where a picture draws a body standing tall
/// at rest: the entity's frame ([`attachments::entity_frame`]) or the attachment's
/// ([`attachments::place`]). Where the body carries it in its posture is [`carried`] on that
/// frame. `None` when no model of the entity has the socket or the host did not measure it.
pub(crate) fn weapon_of(world: &World, entity: &Entity, socket: &str) -> Option<(String, DMat4)> {
    let model = entity.model()?;
    if world
        .model_sockets(&model.asset)
        .is_some_and(|s| s.contains_key(socket))
    {
        return Some((
            model.asset.clone(),
            attachments::entity_frame(entity, model),
        ));
    }
    let shown: Vec<Shown> = attachments::shown(model);
    let on = shown.iter().find(|a| {
        world
            .model_sockets(&a.asset)
            .is_some_and(|s| s.contains_key(socket))
    })?;
    let placed = attachments::place(entity, model, world.all_model_sockets(), &on.path)?;
    Some((on.asset.clone(), DMat4::from_cols_array(&placed.matrix)))
}

/// Where a body carries its weapon in its posture (`docs/decisions.md`, 2026-12-08, *A carried
/// weapon's frame follows the stance*): the frame a body standing tall carries it at
/// ([`weapon_of`]), as the body bends, leans and lies. Every number is the simulation's own or
/// the document's: there is none here to drift from the picture's.
///
/// The weapon keeps its place relative to the body's eyes ([`Posture::eye`]): a body that
/// crouches, or stands on a lower notch, carries it as low as its eyes are, and a lean carries
/// it sideways with them, as a picture's weapon stays in the hands of the body it poses. A
/// body that lies brings the socket `socket` it throws from level with the bore its shot leaves
/// from (the eyes, `sight_height_m` lower with a sight, as [`crate::combat::muzzle`] has it),
/// by the share it lies ([`Posture::lying`]): carried where a hip has it, a lying body's
/// weapon would be under the ground, and the first person's picture lifts it to the height of
/// its sight the same way (`docs/design/held-weapon.md`, *Lying*). The socket and not the
/// model's origin, because a model's origin is wherever its maker put it (on the grip, on the
/// ground under a stand) and the port is a hand's width from the bore of any weapon. The turn
/// is the standing one: nothing the simulation keeps says how the hands hold it.
///
/// A character standing tall and not leaning gets its frame back untouched, bit for bit, and
/// what is not a character (a launcher on a mount) never moves: a world that never bends keeps
/// its hashes.
pub(crate) fn carried(
    mounted: DMat4,
    entity: &Entity,
    posture: &Posture,
    launcher: &Launcher,
    socket: &gamecraft_world::Socket,
) -> DMat4 {
    let Some(character) = entity.character() else {
        return mounted;
    };
    if posture.is_default() {
        return mounted;
    }
    let now = posture.eye(entity.position, entity.rotation_y_deg, character);
    let tall = Posture::default().eye(entity.position, entity.rotation_y_deg, character);
    let moved = DVec3::from_array(now) - DVec3::from_array(tall);
    let mut frame = mounted;
    if moved != DVec3::ZERO {
        frame = DMat4 {
            w_axis: frame.w_axis + moved.extend(0.0),
            ..frame
        };
    }
    let lying = posture.lying();
    if lying > 0.0 {
        let port_y = frame.transform_point3(DVec3::from_array(socket.position)).y;
        let [_, bore_y, _] = lower_to_bore(now, launcher);
        frame = DMat4 {
            w_axis: frame.w_axis + DVec3::new(0.0, (bore_y - port_y) * lying, 0.0).extend(0.0),
            ..frame
        };
    }
    frame
}

/// A turn about the unit vector `axis` by `rad`.
fn about_axis(axis: DVec3, rad: f64) -> DQuat {
    let (sin, cos) = (rad * 0.5).psin_cos();
    DQuat::from_xyzw(axis.x * sin, axis.y * sin, axis.z * sin, cos)
}

/// A unit quaternion, whatever its length was; the identity when it is none.
fn normalised(q: DQuat) -> DQuat {
    let length_sq = q.length_squared();
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return DQuat::IDENTITY;
    }
    q * (1.0 / length_sq.sqrt())
}

/// A unit vector, or the vector itself when it has no length.
fn normalised_vec(v: DVec3) -> DVec3 {
    let length_sq = v.length_squared();
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return v;
    }
    v / length_sq.sqrt()
}

/// Where `dir` points after a turn of `yaw_deg` about `up` and `pitch_deg` about the axis
/// right of it: the cone a throw is drawn within.
fn turn_about(dir: DVec3, yaw_deg: f64, pitch_deg: f64, up: DVec3) -> DVec3 {
    let yaw = about_axis(up, deg_to_rad(yaw_deg));
    let right = normalised_vec(dir.cross(up));
    let pitch = about_axis(right, deg_to_rad(pitch_deg));
    normalised_vec(pitch * yaw * dir)
}

/// A unit vector drawn uniformly over the sphere: the axis a part spins about. Straight up
/// when the draws never land in the disc (they do, in principle, within a few).
fn unit_axis(rng: &mut Rng) -> DVec3 {
    for _ in 0..MAX_AXIS_DRAWS {
        let (a, b) = (rng.unit() * 2.0 - 1.0, rng.unit() * 2.0 - 1.0);
        let r_sq = a * a + b * b;
        if r_sq.is_finite() && r_sq < 1.0 {
            return DVec3::new(a, (1.0 - r_sq).sqrt(), b);
        }
    }
    DVec3::Y
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throw within its cone stays within it: a spread of 0 is the socket's +X, and one of
    /// 30 degrees never leaves the cone around it.
    #[test]
    fn a_throw_stays_within_its_cone() {
        let up = DVec3::Y;
        let mut rng = Rng::new(7);
        for _ in 0..2000 {
            let (dy, dp) = cone_offset(&mut rng, deg_to_rad(30.0) * 1e3);
            let dir = turn_about(DVec3::X, dy, dp, up);
            assert!(dir.x >= deg_to_rad(30.0).pcos() - 1e-9, "{dir}");
            assert!((dir.length() - 1.0).abs() < 1e-12);
        }
        let none = turn_about(DVec3::X, 0.0, 0.0, up);
        assert!((none - DVec3::X).length() < 1e-12);
    }

    /// The ground patch has the field's samples, cells split along the diagonal, wound to
    /// face up, and none outside the field: around a cell in the middle it is the cells
    /// within reach, at a corner it is cut to the field.
    #[test]
    fn the_ground_patch_is_the_field_under_it() {
        let mut world = World::new("patch", 1);
        world.terrain = Some(gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        let sim = crate::Sim::new(world).expect("a flat world simulates");
        let field = sim.heights().expect("the flat terrain");
        let full = patch(field, (PATCH_CELLS as isize, PATCH_CELLS as isize));
        assert_eq!(
            full.0.len(),
            (2 * PATCH_CELLS + 1).pow(2),
            "every sample of the patch"
        );
        assert_eq!(full.1.len(), (2 * PATCH_CELLS).pow(2) * 2);
        assert_eq!(
            full.0.first(),
            Some(&[-32.0, 0.0, -32.0]),
            "the field's corner"
        );
        for [a, b, c] in &full.1 {
            let (pa, pb, pc) = (
                full.0[*a as usize],
                full.0[*b as usize],
                full.0[*c as usize],
            );
            let normal = (DVec3::from_array(pb) - DVec3::from_array(pa))
                .cross(DVec3::from_array(pc) - DVec3::from_array(pa));
            assert!(normal.y > 0.0, "faces up: {normal:?}");
        }
        // At the field's corner the patch is cut to what the field has.
        let corner = patch(field, (0, 0));
        assert_eq!(
            corner.0.len(),
            (PATCH_CELLS + 1).pow(2),
            "{:?}",
            corner.0.len()
        );
        assert_eq!(corner.1.len(), PATCH_CELLS.pow(2) * 2);
        assert_eq!(corner.0.first(), Some(&[-32.0, 0.0, -32.0]));
        // The cell of a point: inside, and where an outside point would be.
        assert_eq!(cell_of(field, [0.5, 0.0, -0.5]), Some((32, 31)));
        assert_eq!(cell_of(field, [-32.5, 0.0, 0.0]), Some((-1, 32)));
        assert_eq!(cell_of(field, [f64::NAN, 0.0, 0.0]), None);
    }
}
