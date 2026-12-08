//! The queries of a running world on the physics (`docs/design/physics.md`, *Queries*): what a
//! ray, a swept shape or a placed shape meets of the bodies, the characters and the solids, and
//! what touches a body after a step. The simulation picks the candidates (its spatial index,
//! every rigid body and every character) in id order, asks the adapter for one collider at a
//! time ([`crate::physics`]) and keeps the first hit: the lowest id wins a tie, so the same
//! world and the same question give the same answer everywhere. A body is asked at the pose it
//! has at this moment, a character as the capsule where it stands, a solid as the collider the
//! physics holds for it or, in a world nothing moves in yet, as the document gives it.
//!
//! A query names the layers it is on the way a `collision` component does (`layers` of the
//! command): it meets a collider when the collider is on one of those layers, whatever the
//! collider lets through (a query is not a body: nothing is pushed out of its way).

use crate::Sim;
use crate::SimError;
use crate::colliders::{self, Fixed};
use crate::events::EventKind;
use crate::physics::{self, Groups, Pose, Probe, Standing, Strike, on_layers};
use gamecraft_world::layers::LayerTable;
use gamecraft_world::{Body, Entity, EntityId};
use std::collections::BTreeSet;

/// What a query met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Met {
    /// The ground.
    Terrain,
    /// A solid: the fixed collider of a `shape` with `solid` or of a `model` (the entity).
    Solid(EntityId),
    /// A rigid body (the entity), at the pose of the tick.
    Body(EntityId),
    /// The capsule of a character (the entity), where it stands in the tick.
    Character(EntityId),
}

impl Met {
    /// The name the commands use: `terrain`, `solid`, `body` or `character`.
    pub fn name(&self) -> &'static str {
        match self {
            Met::Terrain => "terrain",
            Met::Solid(_) => "solid",
            Met::Body(_) => "body",
            Met::Character(_) => "character",
        }
    }

    /// The entity, `None` for the terrain.
    pub fn entity(&self) -> Option<EntityId> {
        match self {
            Met::Terrain => None,
            Met::Solid(id) | Met::Body(id) | Met::Character(id) => Some(*id),
        }
    }
}

/// The first thing a ray or a sweep met.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryHit {
    /// What it met.
    pub met: Met,
    /// How far along: metres along a ray; for a sweep, the share of the way from where the
    /// shape starts (0) to where it ends (1).
    pub at: f64,
    /// The point met, metres on the world axes.
    pub point: [f64; 3],
    /// The surface normal there, out of what was met, a unit vector.
    pub normal: [f64; 3],
    /// The ray or the shape started inside what it met, or on its surface: `at` is 0.
    pub inside: bool,
    /// The attachment of the entity whose collider was met, by its path (the socket names,
    /// from the entity's model down: `["rail_top", "top"]`), when it was one of the
    /// attachments that declare a collider; `None` for the entity's own collider, a
    /// character's capsule and the terrain.
    pub attachment: Option<Vec<String>>,
}

/// A collider that touches a body after a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The other entity, a body or a solid; `None` for the terrain.
    pub other: Option<EntityId>,
    /// How far the two overlap, metres: the deepest contact between them (0 for what merely
    /// touches).
    pub depth_m: f64,
    /// The normal impulse the solver applied between the two in that step, over all their
    /// contacts: newton-seconds.
    pub impulse_ns: f64,
    /// Where they meet most, metres on the world axes.
    pub point: [f64; 3],
    /// The direction the body is pushed there, in the world: away from the other (a unit
    /// vector; up for a body resting on flat ground).
    pub normal: [f64; 3],
}

/// A character's capsule as the queries see it: its feet (the entity's position in the
/// running world), its radius and the height its posture gives it; `None` for an entity that
/// is not a character the simulation has a body for, or at a place that is not finite.
fn capsule_of(sim: &Sim, id: EntityId) -> Option<([f64; 3], f64, f64)> {
    let entity = sim.world().entity(id)?;
    let character = entity.character()?;
    let body = sim.body(id)?;
    let height = body.posture.collider_height(character);
    (entity.position.iter().all(|v| v.is_finite()) && height.is_finite() && height > 0.0)
        .then_some((entity.position, character.radius_m, height))
}

/// The box a query looks in, as the index wants it: a centre on the ground plane and the
/// reach around it.
struct Reach {
    centre: [f64; 2],
    reach: f64,
}

impl Reach {
    /// The box around a probe standing at `at`: within its bounding radius.
    fn standing(probe: &Probe, at: [f64; 3]) -> Result<Reach, SimError> {
        let radius = match *probe {
            Probe::Box { half } => {
                (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt()
            }
            Probe::Ball { radius } => radius,
            Probe::Capsule {
                half_height,
                radius,
            } => half_height + radius,
        };
        for (axis, value) in ["x", "y", "z"].into_iter().zip(at) {
            if !value.is_finite() {
                return Err(SimError::BadInput(format!(
                    "the position of the shape is not a finite number on {axis}; give a point \
                     within the world"
                )));
            }
        }
        Ok(Reach {
            centre: [at[0], at[2]],
            reach: radius,
        })
    }

    /// The box around a probe that moves from `from` to `to`: its box at both ends and on the
    /// way.
    fn swept(probe: &Probe, from: [f64; 3], to: [f64; 3]) -> Result<Reach, SimError> {
        let mut reach = Self::standing(probe, from)?;
        for (axis, (a, b)) in ["x", "y", "z"].into_iter().zip(from.iter().zip(&to)) {
            if !b.is_finite() || a - b > 2.0 * gamecraft_world::limits::MAX_COORDINATE_M {
                return Err(SimError::BadInput(format!(
                    "the end of the sweep is not a finite number on {axis}; give a point \
                     within the world"
                )));
            }
        }
        let half = [to[0] - from[0], to[2] - from[2]].map(|v| v * 0.5);
        reach.centre = [from[0] + half[0], from[2] + half[1]];
        reach.reach += (half[0] * half[0] + half[1] * half[1]).sqrt();
        Ok(reach)
    }
}

impl Sim {
    /// [`QueryHit`] for a strike of the physics on `met`: naming the attachment whose
    /// collider it met, when it was one ([`Sim::attachment_path`]).
    fn hit_of(&self, met: Met, strike: Strike) -> QueryHit {
        QueryHit {
            attachment: self.attachment_path(met.entity(), strike.mounted),
            met,
            at: strike.at,
            point: strike.point,
            normal: strike.normal,
            inside: strike.inside,
        }
    }

    /// The path of the collider mounted number `mounted` on entity `id`: that of the
    /// attachment of its model that declares a collider, counted from 0 in the order the file
    /// lists the attachments, as the physics numbers the colliders it holds for the entity
    /// ([`physics::Strike::mounted`]). `None` without an entity, for the entity's own
    /// collider, and for a model without that attachment.
    pub(crate) fn attachment_path(
        &self,
        id: Option<EntityId>,
        mounted: Option<u16>,
    ) -> Option<Vec<String>> {
        let id = id?;
        let wanted = mounted?;
        let entity = self.world.entity(id)?;
        let model = entity.model()?;
        let mut found = None;
        let mut n: u16 = 0;
        gamecraft_world::visit_colliders(
            entity,
            model,
            self.world.all_model_sockets(),
            &mut |path, _| {
                if n == wanted && found.is_none() {
                    found = Some(path.iter().map(|s| s.to_string()).collect());
                }
                n = n.saturating_add(1);
            },
        );
        found
    }

    /// Whether entity `id` has a dynamic body in the physics of the running world.
    pub fn is_body(&self, id: EntityId) -> bool {
        self.physics.is_dynamic(id) == Some(true)
    }

    /// The collision layers of the running world, by bit.
    pub fn layers(&self) -> &LayerTable {
        &self.layers
    }

    /// The collision layers of an entity's colliders: the layer its `collision` component
    /// names (`default` without one) and the layers that component lets through (every layer
    /// without one).
    pub(crate) fn groups_of(&self, entity: &Entity) -> Groups {
        let masks = self.layers.masks(entity.collision());
        Groups {
            on: masks.on,
            with: masks.with,
        }
    }

    /// The characters of the running world, in id order.
    fn characters(&self) -> Vec<EntityId> {
        self.bodies.keys().copied().collect()
    }

    /// The entities a query could meet: `found` (what the index holds for the query's box or
    /// ray), the rigid bodies and the characters, each once, in id order. A body is where it
    /// is now, not where the index last put it (one teleported between two steps included),
    /// and the index does not hold a character, which has no footprint.
    fn candidates(&self, found: Vec<EntityId>) -> Vec<EntityId> {
        let mut ids = found;
        ids.extend(self.rigids.iter().copied());
        ids.extend(self.characters());
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Brings every collider of the physics to the layers its entity names now: after a
    /// take-over that changed the world's layers, which gives every layer another bit.
    pub(crate) fn re_layer(&mut self) {
        let fixed: Vec<EntityId> = self.physics.fixed_ids().collect();
        let dynamic: Vec<EntityId> = self.physics.dynamic_ids().collect();
        let characters = self.characters();
        for id in fixed.into_iter().chain(dynamic) {
            if let Some(entity) = self.world.entity(id) {
                let _ = self.physics.set_groups(id, self.groups_of(entity));
            }
        }
        // A capsule takes the character's layers when it is placed; one whose character
        // changed them takes them now.
        for id in characters {
            if let Some(entity) = self.world.entity(id) {
                let groups = self.groups_of(entity);
                if !self.physics.character_has_groups(id, groups)
                    && let Some((feet, radius, height)) = capsule_of(self, id)
                {
                    self.physics
                        .place_character(id, feet, radius, height, groups);
                }
            }
        }
    }

    /// The nearest rigid body or character a ray from `origin` along the unit `dir` meets
    /// within `max_m` metres, on the layers `groups` asks for, at the pose of the tick: the
    /// bodies through the library's own colliders, the characters as their capsules. Solids
    /// and the terrain are not looked at here ([`crate::ray`] answers for the document).
    pub fn raycast_moving(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_m: f64,
        groups: Groups,
    ) -> Option<QueryHit> {
        let candidates = self.candidates(
            self.index
                .ray_candidates(origin, dir, max_m)
                .unwrap_or_default(),
        );
        let mut best: Option<QueryHit> = None;
        for id in candidates {
            let strike = if self.physics.is_dynamic(id) == Some(true) {
                self.physics
                    .ray_against(id, origin, dir, max_m, groups)
                    .map(|strike| (Met::Body(id), strike))
            } else if self.on_layers(id, groups) {
                capsule_of(self, id)
                    .and_then(|(feet, radius, height)| {
                        physics::ray_character(feet, radius, height, origin, dir, max_m)
                    })
                    .map(|strike| (Met::Character(id), strike))
            } else {
                None
            };
            if let Some((met, strike)) = strike
                && best.as_ref().is_none_or(|before| strike.at < before.at)
            {
                best = Some(self.hit_of(met, strike));
            }
        }
        best
    }

    /// Where the `probe` shape, standing at `pose` (its centre) and moving straight to `to`,
    /// first meets something of the running world: a solid collider, a body, a character's
    /// capsule or the terrain, on the layers `groups` asks for. The lowest id wins a tie, and
    /// an entity wins one with the terrain.
    pub fn shape_cast(
        &self,
        probe: &Probe,
        pose: physics::Pose,
        to: [f64; 3],
        groups: Groups,
    ) -> Result<Option<QueryHit>, SimError> {
        let reach = Reach::swept(probe, pose.position, to)?;
        let mut best: Option<QueryHit> = None;
        for id in self.candidates(self.index.near(reach.centre, reach.reach)) {
            let strike = self.cast_at(id, probe, pose, to, groups)?;
            if let Some((met, strike)) = strike
                && best.as_ref().is_none_or(|before| strike.at < before.at)
            {
                best = Some(self.hit_of(met, strike));
            }
        }
        if let Some(strike) = self.sweep_terrain(probe, pose, to, groups)?
            && best.as_ref().is_none_or(|before| strike.at < before.at)
        {
            best = Some(self.hit_of(Met::Terrain, strike));
        }
        Ok(best)
    }

    /// The sweep against entity `id`, when it is something the physics holds: what it is and
    /// where the sweep meets it.
    fn cast_at(
        &self,
        id: EntityId,
        probe: &Probe,
        pose: physics::Pose,
        to: [f64; 3],
        groups: Groups,
    ) -> Result<Option<(Met, Strike)>, SimError> {
        Ok(match self.what(id) {
            Some(met @ Met::Body(_)) => self
                .physics
                .sweep_against(id, probe, pose, to, groups)?
                .map(|strike| (met, strike)),
            Some(met @ Met::Solid(_)) if self.on_layers(id, groups) => self
                .sweep_solid(id, probe, pose, to, groups)?
                .map(|strike| (met, strike)),
            Some(met @ Met::Character(_)) if self.on_layers(id, groups) => capsule_of(self, id)
                .map(|(feet, radius, height)| {
                    physics::sweep_character(feet, radius, height, probe, pose, to)
                })
                .transpose()?
                .flatten()
                .map(|strike| (met, strike)),
            _ => None,
        })
    }

    /// Every entity of the running world whose collider the `probe` shape overlaps where it
    /// stands at `pose` (its centre), on the layers `groups` asks for: solids, bodies and
    /// characters, each once, in id order; and whether it overlaps the terrain.
    pub fn overlap(
        &self,
        probe: &Probe,
        pose: physics::Pose,
        groups: Groups,
    ) -> Result<(Vec<(EntityId, Met)>, bool), SimError> {
        let reach = Reach::standing(probe, pose.position)?;
        let mut out: Vec<(EntityId, Met)> = Vec::new();
        for id in self.candidates(self.index.near(reach.centre, reach.reach)) {
            let over = match self.what(id) {
                Some(Met::Body(_)) => self.physics.overlaps(id, probe, pose, groups)?,
                Some(Met::Solid(_)) if self.on_layers(id, groups) => {
                    self.overlaps_solid(id, probe, pose, groups)?
                }
                Some(Met::Character(_)) if self.on_layers(id, groups) => capsule_of(self, id)
                    .map(|(feet, radius, height)| {
                        physics::overlaps_character(feet, radius, height, probe, pose)
                    })
                    .transpose()?
                    .unwrap_or(false),
                _ => false,
            };
            if over && let Some(met) = self.what(id) {
                out.push((id, met));
            }
        }
        let terrain = self.overlaps_terrain(probe, pose, groups)?.unwrap_or(false);
        Ok((out, terrain))
    }

    /// Whether entity `id`'s colliders are on a layer the query `groups` asks for: read of
    /// the entity's `collision` component, for what the physics holds no groups for (the
    /// capsule of a character the step has not placed yet, a solid it holds no collider for).
    fn on_layers(&self, id: EntityId, groups: Groups) -> bool {
        self.world
            .entity(id)
            .is_some_and(|entity| on_layers(groups, self.groups_of(entity)))
    }

    /// What `id` is to the queries: a body, a solid (one the physics holds a collider for, or
    /// one the document gives), or a character the simulation has a capsule for; `None` for
    /// anything else.
    fn what(&self, id: EntityId) -> Option<Met> {
        let entity = self.world.entity(id)?;
        if self.physics.is_dynamic(id) == Some(true) {
            Some(Met::Body(id))
        } else if entity.character().is_some() {
            capsule_of(self, id).map(|_| Met::Character(id))
        } else if crate::is_solid(&self.world, entity) {
            Some(Met::Solid(id))
        } else {
            None
        }
    }

    /// The solid's colliders as the document gives them: what the physics would hold for it
    /// ([`crate::is_solid`]), for a world it holds none for yet.
    fn standing(&self, id: EntityId) -> Option<Standing> {
        let entity = self.world.entity(id)?;
        match colliders::fixed(&self.world, entity, self.heights.as_deref())? {
            Fixed::Shape { pose, shape, at } => Some(Standing::one(pose, shape, at)),
            Fixed::Boxes { boxes, own } => Some(Standing::boxes(&boxes, own)),
            Fixed::Hulls { hulls, mounted } => Some(Standing::hulls(&hulls, &mounted)),
            Fixed::Meshes { meshes, mounted } => Some(Standing::meshes(&meshes, &mounted)),
            Fixed::Prism { pose, mesh } => Some(Standing::prism(pose, &mesh)),
        }
    }

    /// [`physics::Physics::sweep_against_terrain`]: through the collider the physics holds,
    /// or, in a world it holds none for, through the same shape kept apart.
    fn sweep_terrain(
        &self,
        probe: &Probe,
        pose: Pose,
        to: [f64; 3],
        groups: Groups,
    ) -> Result<Option<Strike>, SimError> {
        if self.physics.has_terrain() {
            return self.physics.sweep_against_terrain(probe, pose, to, groups);
        }
        self.spare_terrain
            .as_ref()
            .map_or(Ok(None), |(_, standing)| {
                self.physics.sweep_standing(standing, probe, pose, to)
            })
    }

    /// [`physics::Physics::overlaps_terrain`], as [`Sim::sweep_terrain`] sweeps it.
    fn overlaps_terrain(
        &self,
        probe: &Probe,
        pose: Pose,
        groups: Groups,
    ) -> Result<Option<bool>, SimError> {
        if self.physics.has_terrain() {
            return self.physics.overlaps_terrain(probe, pose, groups);
        }
        self.spare_terrain
            .as_ref()
            .map_or(Ok(None), |(_, standing)| {
                self.physics
                    .overlaps_standing(standing, probe, pose)
                    .map(Some)
            })
    }

    /// [`physics::Physics::sweep_against`] for a solid: through the collider the physics
    /// holds for it, or through the one the document gives when it holds none.
    fn sweep_solid(
        &self,
        id: EntityId,
        probe: &Probe,
        pose: Pose,
        to: [f64; 3],
        groups: Groups,
    ) -> Result<Option<Strike>, SimError> {
        if self.physics.kind(id) == Some(physics::Kind::Fixed) {
            self.physics.sweep_against(id, probe, pose, to, groups)
        } else {
            self.standing(id).map_or(Ok(None), |standing| {
                self.physics.sweep_standing(&standing, probe, pose, to)
            })
        }
    }

    /// [`physics::Physics::overlaps`] for a solid, as [`Sim::sweep_solid`] sweeps one.
    fn overlaps_solid(
        &self,
        id: EntityId,
        probe: &Probe,
        pose: Pose,
        groups: Groups,
    ) -> Result<bool, SimError> {
        if self.physics.kind(id) == Some(physics::Kind::Fixed) {
            self.physics.overlaps(id, probe, pose, groups)
        } else {
            self.standing(id).map_or(Ok(false), |standing| {
                self.physics.overlaps_standing(&standing, probe, pose)
            })
        }
    }

    /// What touches the body `entity` now, as the last step's solver left it: every other
    /// entity it overlaps, with how far, the impulse and where they meet most, in id order,
    /// and whether it rests on the terrain (last). An error for an entity that is not a
    /// rigid body of the running world.
    pub fn contacts(&self, entity: EntityId) -> Result<Vec<Contact>, SimError> {
        if self.physics.is_dynamic(entity) != Some(true) {
            return Err(SimError::BadInput(format!(
                "entity {entity} is not a rigid body of the running world; `query.contacts` is \
                 for an entity with a `body` component while a simulation runs"
            )));
        }
        let mut out: Vec<Contact> = Vec::new();
        for touch in self.physics.touching() {
            // The push on the entity: `a`'s as it is, or the other way round.
            let (other, normal) = match (touch.a == entity, touch.b) {
                (true, Some(other)) => (other, touch.normal),
                (false, Some(other)) if other == entity => (
                    touch.a,
                    [-touch.normal[0], -touch.normal[1], -touch.normal[2]],
                ),
                (true, None) => {
                    out.push(Contact {
                        other: None,
                        depth_m: touch.depth_m,
                        impulse_ns: touch.impulse_ns,
                        point: touch.point,
                        normal: touch.normal,
                    });
                    continue;
                }
                _ => continue,
            };
            out.push(Contact {
                other: Some(other),
                depth_m: touch.depth_m,
                impulse_ns: touch.impulse_ns,
                point: touch.point,
                normal,
            });
        }
        // By id, the terrain after any entity.
        out.sort_by_key(|contact| (contact.other.is_none(), contact.other.map_or(0, |id| id.0)));
        Ok(out)
    }
}

/// The impulse a contact must carry for the body `id` to raise an event, `None` when it does
/// not ask for them or is no body.
fn threshold_of(world: &gamecraft_world::World, id: EntityId) -> Option<f64> {
    let body: &Body = world.entity(id)?.body()?;
    body.events
        .then(|| body.events_above_impulse_ns_or_default())
}

impl Sim {
    /// The `contact` events of the tick that just stepped: for every pair that touches now and
    /// did not touch after the tick before, each body of the pair whose component asks for
    /// events raises one, when the impulse of the contact is at least what it asks for. What
    /// touches now is remembered for the next tick. Nothing is gathered while no body asks
    /// for events.
    pub(crate) fn contact_hits(&mut self) {
        if !self
            .rigids
            .iter()
            .any(|id| self.world.entity(*id).is_some_and(asks_contacts))
        {
            self.touching_before = None;
            return;
        }
        let touching = self.physics.touching();
        // What each body that touches asks for, read before anything is raised.
        let asking: Vec<(Option<f64>, Option<f64>)> = touching
            .iter()
            .map(|touch| {
                (
                    threshold_of(&self.world, touch.a),
                    touch.b.and_then(|b| threshold_of(&self.world, b)),
                )
            })
            .collect();
        let before = self.touching_before.take();
        let tick = self.tick.saturating_add(1);
        let mut now: BTreeSet<(EntityId, Option<EntityId>)> = BTreeSet::new();
        for (touch, (a_asks, b_asks)) in touching.iter().zip(asking) {
            if a_asks.is_none() && b_asks.is_none() {
                continue;
            }
            now.insert((touch.a, touch.b));
            if before
                .as_ref()
                .is_some_and(|before| before.contains(&(touch.a, touch.b)))
            {
                continue;
            }
            // One event for each body of the pair that asks for them: the terrain never
            // does. The normal is the push on the body that asks.
            let (away, asks_b) = (
                [-touch.normal[0], -touch.normal[1], -touch.normal[2]],
                touch.b.and(b_asks),
            );
            if let Some(above) = a_asks
                && touch.impulse_ns >= above
            {
                self.push_event(
                    tick,
                    EventKind::BodyHit {
                        who: touch.a,
                        target: touch.b,
                        point: touch.point,
                        normal: touch.normal,
                        depth_m: touch.depth_m,
                        impulse_ns: touch.impulse_ns,
                    },
                );
            }
            if let (Some(source), Some(above)) = (touch.b, asks_b)
                && touch.impulse_ns >= above
            {
                self.push_event(
                    tick,
                    EventKind::BodyHit {
                        who: source,
                        target: Some(touch.a),
                        point: touch.point,
                        normal: away,
                        depth_m: touch.depth_m,
                        impulse_ns: touch.impulse_ns,
                    },
                );
            }
        }
        self.touching_before = Some(now);
    }
}

/// The layers a query names: `None` for every layer; `Some` for the layers of the world
/// `layers` with those names, and an error naming the first the world does not have.
pub fn query_groups(layers: &LayerTable, names: Option<&[String]>) -> Result<Groups, SimError> {
    let Some(names) = names else {
        return Ok(Groups::EVERYWHERE);
    };
    if names.is_empty() {
        return Err(SimError::BadInput(
            "`layers` is empty; name a layer of the world (physics.set lists them), or leave \
             it out for every layer"
                .to_string(),
        ));
    }
    for name in names {
        if layers.bit(name).is_none() {
            return Err(SimError::BadInput(no_layer(name, layers)));
        }
    }
    Ok(Groups {
        on: layers.mask(names),
        with: u32::MAX,
    })
}

/// The sentence for a layer the world does not have.
pub fn no_layer(name: &str, layers: &LayerTable) -> String {
    let names: Vec<&str> = layers.names().iter().map(String::as_str).collect();
    let known = if names.len() <= 1 {
        "the world has only `default`; name the others in `physics.layers` (physics.set)"
            .to_string()
    } else {
        format!("the world's layers are: {}", names.join(", "))
    };
    format!("no layer has that name (`{name}`); {known}")
}

/// Whether the `body` of `entity` asks for contact events.
pub(crate) fn asks_contacts(entity: &Entity) -> bool {
    entity.body().is_some_and(|body| body.events)
}
