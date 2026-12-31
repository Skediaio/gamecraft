//! The marks a round leaves where it hits or goes through something (`docs/design/ballistics.md`,
//! *Impact marks*): a hole and a puff of dust at the entry, and at the exit where it went
//! through, and a scuff where it glanced off (*As built: a scuff where a round glanced off*). A
//! picture-only effect: the simulation and its state hash do not change, and nothing of it is
//! written to the world document. The ring is derived from the `hit`, `penetrate` and `ricochet`
//! events of the steps, as a picture needs them (where, which way the surface faces, what it is
//! made of, how wide the round is, in which tick); a host draws them with an age worked out from
//! the simulation's tick, never from a clock of its own, so the same tick gives the same
//! picture.
//!
//! **A mark stays on what it hit** (*As built: marks on characters and rigid bodies*,
//! 2026-12-11). The ground keeps its marks as points of the world. Anything else can move or
//! turn while the world plays: a character, a rigid body, a wall a command moves. So a mark
//! that hit an entity is kept in that entity's own frame at the hit ([`Anchor`]): a
//! character's in the frame of the capsule the simulation says its body is
//! ([`gamecraft_sim::BodySpot`]: how far up it, and which way and how far off its axis), so
//! that it follows the body through a move, a turn, a change of stance and lying down; any
//! other entity's from its base in its own axes, so that a tumbling crate carries its holes.
//! What is gone takes its marks with it, and a tree that is felled takes those of its trunk down.
//! [`anchored`] reads the frame at the hit from the simulation, and a host asks
//! [`ImpactMark::in_world`] where each mark is now, every frame, with the entity as the world
//! has it and the body as it stands.
//!
//! Left out: dust on a character (the engine's burst there shows the hit, [`crate::effects`])
//! and a skip off water (its surface keeps no mark; the `splash` is what shows). A mark whose
//! point or normal is not finite, or whose normal has no direction, is dropped, and so is a
//! scuff whose path has no direction along its surface.

use std::collections::VecDeque;

use gamecraft_sim::{DT, EventKind, Posture, Sim, zones::Frame};
use gamecraft_world::{Entity, EntityId};

/// How far a mark may float ahead of the skin of the body it stays on, metres: a round that
/// stopped in what a character wears ahead of its capsule leaves its mark there, and a round
/// that met a body which dropped within its tick leaves it as near the lying body as this.
pub const MAX_AHEAD_M: f64 = 0.25;

/// Most marks kept: the oldest is dropped for a new one beyond this. A thousand-shot firefight
/// leaves the last 256 holes; each is an instance, so the cost is bounded.
pub const MARKS_MAX: usize = 256;
/// The diameter, millimetres, of a round whose launcher names none (or one the simulation
/// has already forgotten: it hit in the tick it was fired): a rifle round of 7.62 mm.
pub const DEFAULT_CALIBRE_MM: f64 = 7.62;
/// The calibre of a mark is held within these bounds, millimetres: a hostile number does not
/// draw a hole as big as a house.
pub const CALIBRE_RANGE_MM: (f64, f64) = (1.0, 120.0);
/// How far off the capsule of a character's body, metres, the point of a hit may lie and still
/// be the body's own: a point of its surface lies within a rounding of it, and what a round met
/// ahead of the body (the collider of something it wears) lies further than this.
pub const FRAME_TOLERANCE_M: f64 = 0.02;

/// What a mark stays on when what it hit can move or turn: where it lies in that thing's own
/// frame at the hit. Nothing of the world and never hashed: a host resolves it against the
/// world it draws ([`Anchor::in_world`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// In an entity's own frame, from its base along its axes: a rigid body, a shape or a
    /// model's collider. `normal` is the way out of the surface there, in the same axes, and
    /// `along` the way a scuff is long, a unit vector in them.
    Entity {
        /// The entity.
        entity: EntityId,
        /// The point from the entity's base, metres.
        point: [f64; 3],
        /// The way out of the surface, in the entity's axes.
        normal: [f64; 3],
        /// For a scuff, the way it is long, in the entity's axes; `None` for a hole.
        along: Option<[f64; 3]>,
    },
    /// On a character's body, in the frame of the capsule the simulation says it is
    /// ([`gamecraft_sim::zones::Frame`]), with `along` the way a scuff is long in the frame's
    /// axes. A mark on a body raises no dust.
    Body {
        /// The character.
        entity: EntityId,
        /// Where on the body.
        spot: gamecraft_sim::BodySpot,
        /// For a scuff, the way it is long, in the frame's axes; `None` for a hole.
        along: Option<[f64; 3]>,
    },
}

/// A mark where it is now, in the world: what a host draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Where, world metres.
    pub point: [f64; 3],
    /// The unit normal of the surface there, pointing to the side the mark shows on.
    pub normal: [f64; 3],
    /// For a scuff, a unit direction in the surface it is long along; `None` for a hole.
    pub along: Option<[f64; 3]>,
}

/// A mark as a picture has it, placed as the simulation stands
/// ([`ImpactMark::picture`]): everything the renderer needs and nothing of the simulation,
/// so a host that draws through a trait hands these over and never the ring.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedMark {
    /// Where, world metres.
    pub point: [f64; 3],
    /// The unit normal of the surface there, pointing to the side the mark shows on.
    pub normal: [f64; 3],
    /// For a scuff, a unit direction in the surface it is long along; `None` for a hole.
    pub along: Option<[f64; 3]>,
    /// The material the surface is made of, as it names it; `None` for the ground or a
    /// surface without one.
    pub material: Option<String>,
    /// The round's diameter, millimetres.
    pub calibre_mm: f64,
    /// Whether this is where a round came out of what it went through.
    pub exit: bool,
    /// Seconds since the hit, by the simulation's tick.
    pub age_s: f64,
    /// Whether the mark is on a character's body: it raises no dust (a wound is another
    /// topic).
    pub on_body: bool,
    /// Whether the mark stays on something that can move or turn (an entity's frame or a
    /// body) rather than on the ground: a picture counts these ([`crate::marks`]).
    pub follows: bool,
}

/// How a host has what a mark stays on in the picture it draws, between two ticks: where its
/// base is, how it is turned and (a character) how its body stands ([`ImpactMark::in_world_shown`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// The base, world metres.
    pub position: [f64; 3],
    /// The facing, degrees.
    pub yaw_deg: f64,
    /// How the body stands; `None`: standing tall.
    pub posture: Option<Posture>,
}

/// Where one round entered (or came out of) something.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactMark {
    /// The tick of the hit.
    pub tick: u64,
    /// Where it hit, world metres at the hit: where the mark is now only for the ground's
    /// ([`ImpactMark::in_world`] says where the others are).
    pub point: [f64; 3],
    /// The unit normal of the surface at the hit, pointing to the side the mark shows on.
    pub normal: [f64; 3],
    /// The material the surface is made of, as it names it; `None` for the ground or a
    /// surface without one.
    pub material: Option<String>,
    /// The round's diameter, millimetres.
    pub calibre_mm: f64,
    /// Whether this is where a round came out of what it went through.
    pub exit: bool,
    /// For a scuff, the mark of a round that glanced off: the unit direction, lying in the
    /// surface, the round went on along (the scuff is drawn long that way). `None` for a hole.
    pub along: Option<[f64; 3]>,
    /// What the mark stays on: `None` for the ground, whose marks stay where they hit.
    pub on: Option<Anchor>,
}

impl ImpactMark {
    /// Whether this is a scuff (a round glanced off) and not a hole.
    pub fn is_scuff(&self) -> bool {
        self.along.is_some()
    }

    /// Whether the mark is on a character's body: it raises no dust (a wound is another
    /// topic).
    pub fn on_body(&self) -> bool {
        matches!(self.on, Some(Anchor::Body { .. }))
    }

    /// Whether the mark stays on the entity `id`, on its body or on something it wears.
    pub fn stays_on(&self, id: EntityId) -> bool {
        match &self.on {
            Some(Anchor::Entity { entity, .. } | Anchor::Body { entity, .. }) => *entity == id,
            None => false,
        }
    }

    /// Seconds since the hit at simulation tick `now`; 0 for a mark of a later tick.
    pub fn age_s(&self, now: u64) -> f64 {
        now.saturating_sub(self.tick) as f64 * DT
    }

    /// Where the mark is now, in the world ([`Placed`]): the ground's where it hit; one on an
    /// entity where that entity is, as `entity` has it in the world that is drawn (`None`
    /// when it is gone: the mark is nowhere and is not drawn), and one on a character's body
    /// as its posture `posture` puts it (`None`: standing tall, as a host that says nothing
    /// of a body draws it). `None` when a number is not finite or a way has no direction.
    pub fn in_world<'a>(
        &self,
        entity: impl Fn(EntityId) -> Option<&'a Entity>,
        posture: impl Fn(EntityId) -> Option<&'a Posture>,
        seated: impl Fn(EntityId) -> Option<gamecraft_sim::SeatedPlace>,
    ) -> Option<Placed> {
        match &self.on {
            Some(on) => {
                let on = on.after_felling(&entity)?;
                let e = entity(on.entity())?;
                on.on(e, e.position, e.rotation_y_deg, posture(e.id), seated(e.id))
            }
            None => placed(self.point, self.normal, self.along),
        }
    }

    /// Where the mark is now in a picture drawn between two ticks: as [`Self::in_world`], with
    /// `pose` saying how what it stays on is shown (`None`: as the world has it), which is how
    /// a character walks smoothly in the window. `None` when the entity is gone or a number
    /// is not finite.
    pub fn in_world_shown<'a>(
        &self,
        entity: impl Fn(EntityId) -> Option<&'a Entity>,
        pose: impl Fn(EntityId) -> Option<Shown>,
        seated: impl Fn(EntityId) -> Option<gamecraft_sim::SeatedPlace>,
    ) -> Option<Placed> {
        match &self.on {
            Some(on) => {
                let on = on.after_felling(&entity)?;
                let e = entity(on.entity())?;
                match pose(e.id) {
                    Some(shown) => on.on(
                        e,
                        shown.position,
                        shown.yaw_deg,
                        shown.posture.as_ref(),
                        seated(e.id),
                    ),
                    None => on.on(e, e.position, e.rotation_y_deg, None, seated(e.id)),
                }
            }
            None => placed(self.point, self.normal, self.along),
        }
    }

    /// The mark placed as `placed` has it ([`Self::in_world`]), at simulation tick `now`.
    pub fn picture(&self, placed: Placed, now: u64) -> PlacedMark {
        PlacedMark {
            point: placed.point,
            normal: placed.normal,
            along: placed.along,
            material: self.material.clone(),
            calibre_mm: self.calibre_mm,
            exit: self.exit,
            age_s: self.age_s(now),
            on_body: self.on_body(),
            follows: self.on.is_some(),
        }
    }
}

impl Anchor {
    /// The entity the mark stays on.
    pub fn entity(&self) -> EntityId {
        match *self {
            Anchor::Entity { entity, .. } | Anchor::Body { entity, .. } => entity,
        }
    }

    /// The anchor as the world stands: a mark over the stump of a tree that was felled since is
    /// on its trunk, which is an entity of its own and leans or lies; any other is as it was.
    /// `None` when that trunk is gone.
    fn after_felling<'a>(&self, entity: impl Fn(EntityId) -> Option<&'a Entity>) -> Option<Anchor> {
        let Anchor::Entity {
            entity: id,
            point,
            normal,
            along,
        } = *self
        else {
            return Some(*self);
        };
        let plant = entity(id)?;
        let Some(felled) = plant.plant().and_then(|p| p.felled) else {
            return Some(*self);
        };
        let stump_m = plant.shape().map_or(0.0, |s| s.size[1] * plant.scale.y);
        // The trunk was made upright in the axes of the world, on the stump, and leaned from
        // there (`gamecraft_sim::felling::fell`): its own axes were the world's while it stood.
        let stood = plant.orientation();
        let [x, y, z] = stood.turn(point);
        if y <= stump_m + FRAME_TOLERANCE_M {
            return Some(*self);
        }
        Some(Anchor::Entity {
            entity: felled.trunk?,
            point: [x, y - stump_m, z],
            normal: stood.turn(normal),
            along: along.map(|way| stood.turn(way)),
        })
    }

    /// Where the mark is now ([`Placed`]) on `e`, the entity as the world that is drawn has
    /// it, shown with its base at `position` and turned `yaw_deg` (its own when no pose says
    /// otherwise), and for a body with how `posture` puts it (`None`: standing tall), or in a
    /// seat, where `seated` has it ([`gamecraft_sim::SeatedPlace`], as the simulation gives it;
    /// its base is `position` here). `None` when a body cannot be measured, or a number is not
    /// finite or a way has no direction.
    pub fn on(
        &self,
        e: &Entity,
        position: [f64; 3],
        yaw_deg: f64,
        posture: Option<&Posture>,
        seated: Option<gamecraft_sim::SeatedPlace>,
    ) -> Option<Placed> {
        match *self {
            Anchor::Entity {
                point,
                normal,
                along,
                ..
            } => {
                let turn = gamecraft_math::Orientation {
                    yaw_deg,
                    ..e.orientation()
                };
                let local = turn.turn(point);
                placed(
                    [
                        position[0] + local[0],
                        position[1] + local[1],
                        position[2] + local[2],
                    ],
                    turn.turn(normal),
                    along.map(|way| turn.turn(way)),
                )
            }
            Anchor::Body { spot, along, .. } => {
                let character = e.character()?;
                let standing = Posture::default();
                let posture = posture.unwrap_or(&standing);
                // A body in a seat is read where the seat has it, up or down; one on foot lies
                // when it is down.
                let place = match seated {
                    Some(seat) => gamecraft_sim::BodyPlace::Seated(gamecraft_sim::SeatedPlace {
                        base: position,
                        down: e.is_down(),
                        ..seat
                    }),
                    None => gamecraft_sim::BodyPlace::on_foot(e.is_down()),
                };
                let frame = Frame::of_body(position, yaw_deg, character, posture, place)?;
                let (point, normal) = frame.place(&spot)?;
                let along = along.map(|way| frame.to_world(way));
                if along.is_some_and(|way| way.is_none()) {
                    return None;
                }
                placed(point, normal, along.flatten())
            }
        }
    }
}

/// `placed` when its numbers are a mark: a finite point, a normal with a direction, and a way
/// along with one or none.
fn placed(point: [f64; 3], normal: [f64; 3], along: Option<[f64; 3]>) -> Option<Placed> {
    let normal = unit(normal)?;
    if !point.iter().all(|c| c.is_finite()) {
        return None;
    }
    let along = match along {
        None => None,
        Some(way) => Some(unit(way)?),
    };
    Some(Placed {
        point,
        normal,
        along,
    })
}

/// What a mark of a hit on `target` at `point` stays on, from the simulation as it stands at
/// the end of the tick of the hit: [`Anchor::Body`] for a character, in the frame of the
/// capsule that holds the point as it stands now or as it stood before the tick
/// ([`FRAME_TOLERANCE_M`]; `before`: a leg the round broke in the tick put the body on the
/// ground after the round met it), or else in the frame as it stands now; a body that is down
/// lies on its side, unless it `fell` in the tick of the hit: then the round met it standing;
/// [`Anchor::Entity`]
/// for anything else, the frame of the entity it hit. A round that met a zone of the body
/// under the skin (the point of a hit is where it entered the zone) leaves its mark on the
/// skin over it: nothing under the surface can be seen. `None` when the target is gone, the
/// body cannot be measured, or a number is not finite.
pub fn anchored(
    sim: &Sim,
    before: impl Fn(EntityId) -> Option<Posture>,
    fell: bool,
    target: EntityId,
    point: [f64; 3],
    normal: [f64; 3],
    along: Option<[f64; 3]>,
) -> Option<Anchor> {
    let e = sim.world().entity(target)?;
    if !(point.iter().all(|c| c.is_finite()) && normal.iter().all(|c| c.is_finite())) {
        return None;
    }
    if let Some(character) = e.character() {
        let now = sim.posture(target).copied().unwrap_or_default();
        // A character that went down in the tick stood for every round of it.
        let down = e.is_down() && !fell;
        // In a seat the body is read where the seat has it, up or down.
        let place = sim.body_place_as(target, down);
        let frame_of = |posture: &Posture| {
            Frame::of_body(e.position, e.rotation_y_deg, character, posture, place)
        };
        let standing = frame_of(&now);
        let earlier = before(target).and_then(|posture| frame_of(&posture));
        // The frame whose capsule holds the point, as the body stands or as it stood; a
        // point under the skin (a zone's) is in neither: the body as it stands.
        let frame = standing
            .iter()
            .chain(earlier.iter())
            .find(|frame| frame.holds(point, FRAME_TOLERANCE_M))
            .or(standing.as_ref())?;
        // On the skin when the point is under it, and never further ahead of it than a mark
        // may float.
        let mut spot = frame.spot(point)?;
        let radius = frame.radius();
        spot.radii = if radius > 0.0 {
            (spot.radii * radius).clamp(radius, radius + MAX_AHEAD_M) / radius
        } else {
            1.0
        };
        let along = along.map(|way| frame.to_axes(way));
        if along.is_some_and(|way| way.is_none()) {
            return None;
        }
        return Some(Anchor::Body {
            entity: target,
            spot,
            along: along.flatten(),
        });
    }
    let turn = e.orientation();
    Some(Anchor::Entity {
        entity: target,
        point: turn.unturn([
            point[0] - e.position[0],
            point[1] - e.position[1],
            point[2] - e.position[2],
        ]),
        normal: turn.unturn(normal),
        along: along.map(|way| turn.unturn(way)),
    })
}

/// The recent marks, oldest first, at most [`MARKS_MAX`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkRing {
    marks: VecDeque<ImpactMark>,
}

impl MarkRing {
    /// The marks as a picture has them at simulation tick `now`, placed as [`ImpactMark::in_world`]
    /// places them with `entity` and `posture` as the world that is drawn has them; a mark
    /// that is nowhere (what it stayed on is gone) is left out, and so are those that stay on
    /// `unseen`, the character the picture looks out of ([`ImpactMark::stays_on`]).
    pub fn pictures<'a>(
        &self,
        unseen: Option<EntityId>,
        entity: impl Fn(EntityId) -> Option<&'a Entity>,
        posture: impl Fn(EntityId) -> Option<&'a Posture>,
        seated: impl Fn(EntityId) -> Option<gamecraft_sim::SeatedPlace>,
        now: u64,
    ) -> Vec<PlacedMark> {
        self.marks
            .iter()
            .filter(|m| !unseen.is_some_and(|id| m.stays_on(id)))
            .filter_map(|m| {
                m.in_world(&entity, &posture, &seated)
                    .map(|placed| m.picture(placed, now))
            })
            .collect()
    }
}

/// `v` as a unit vector; `None` when it is not finite or has no direction.
fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let length = v.iter().map(|c| c * c).sum::<f64>().sqrt();
    (v.iter().all(|c| c.is_finite()) && length.is_finite() && length > 1e-9)
        .then(|| v.map(|c| c / length))
}

/// The part of `way` that lies in the surface whose unit normal is `normal`, as a unit vector;
/// `None` when `way` is not finite or runs along the normal (it has no direction in the surface).
fn in_surface(way: [f64; 3], normal: [f64; 3]) -> Option<[f64; 3]> {
    let way = unit(way)?;
    let into: f64 = way.iter().zip(normal).map(|(w, n)| w * n).sum();
    unit([
        way[0] - normal[0] * into,
        way[1] - normal[1] * into,
        way[2] - normal[2] * into,
    ])
}

fn calibre(mm: Option<f64>) -> f64 {
    match mm {
        Some(mm) if mm.is_finite() && mm > 0.0 => mm.clamp(CALIBRE_RANGE_MM.0, CALIBRE_RANGE_MM.1),
        _ => DEFAULT_CALIBRE_MM,
    }
}

impl MarkRing {
    /// The marks, oldest first.
    pub fn marks(&self) -> impl ExactSizeIterator<Item = &ImpactMark> {
        self.marks.iter()
    }

    /// How many marks there are.
    pub fn len(&self) -> usize {
        self.marks.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Forgets every mark.
    pub fn clear(&mut self) {
        self.marks.clear();
    }

    /// Adds a mark, dropping the oldest beyond [`MARKS_MAX`]; a mark that is not finite or
    /// whose normal has no direction is not added, nor a scuff whose `along` has no direction
    /// in the surface (what is kept of it is its part in the surface, a unit vector).
    pub fn push(&mut self, mut mark: ImpactMark) {
        let Some(normal) = unit(mark.normal) else {
            return;
        };
        if !mark.point.iter().all(|c| c.is_finite()) {
            return;
        }
        mark.normal = normal;
        if let Some(way) = mark.along {
            let Some(along) = in_surface(way, normal) else {
                return;
            };
            mark.along = Some(along);
        }
        mark.calibre_mm = calibre(Some(mark.calibre_mm));
        if self.marks.len() >= MARKS_MAX {
            self.marks.pop_front();
        }
        self.marks.push_back(mark);
    }

    /// Takes in what an event of tick `tick` leaves: a `hit` an entry mark, a `penetrate` an
    /// entry and an exit mark (the exit surface faces away from the entry's: the far side of
    /// the layer), a `ricochet` off a material a scuff along the way the round flies on (a
    /// skip off water, which names no material, leaves none). A character, a rigid body or a
    /// moved shape is marked as anything else is: `stays` says what the mark stays on for the
    /// target it hit ([`anchored`]), and a target it says nothing of (`None`: gone from the
    /// world, or a number that is not finite) leaves nothing. The ground (no target) keeps its
    /// marks as points of the world. `calibre_mm` is the round's diameter when it is known.
    pub fn note(
        &mut self,
        tick: u64,
        event: &EventKind,
        calibre_mm: Option<f64>,
        stays: impl Fn(EntityId, [f64; 3], [f64; 3], Option<[f64; 3]>) -> Option<Anchor>,
    ) {
        match event {
            EventKind::Hit {
                target,
                point,
                normal,
                material,
                ..
            } => {
                let on = target.map(|t| stays(t, *point, *normal, None)).flatten();
                if target.is_some() && on.is_none() {
                    return;
                }
                self.push(ImpactMark {
                    tick,
                    point: *point,
                    normal: *normal,
                    material: material.clone(),
                    calibre_mm: calibre(calibre_mm),
                    exit: false,
                    along: None,
                    on,
                });
            }
            EventKind::Ricochet {
                target,
                point,
                normal,
                material: Some(material),
                direction,
                ..
            } => {
                let on = target
                    .map(|t| stays(t, *point, *normal, Some(*direction)))
                    .flatten();
                if target.is_some() && on.is_none() {
                    return;
                }
                self.push(ImpactMark {
                    tick,
                    point: *point,
                    normal: *normal,
                    material: Some(material.clone()),
                    calibre_mm: calibre(calibre_mm),
                    exit: false,
                    along: Some(*direction),
                    on,
                });
            }
            EventKind::Penetrate {
                target,
                point,
                exit,
                normal,
                material,
                ..
            } => {
                for (point, normal, is_exit) in
                    [(*point, *normal, false), (*exit, normal.map(|c| -c), true)]
                {
                    let Some(on) = stays(*target, point, normal, None) else {
                        continue;
                    };
                    self.push(ImpactMark {
                        tick,
                        point,
                        normal,
                        material: material.clone(),
                        calibre_mm: calibre(calibre_mm),
                        exit: is_exit,
                        along: None,
                        on: Some(on),
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_sim::{Input, Stance};
    use gamecraft_world::{
        Character, Component, EntityDraft, Health, Terrain, TerrainSource, World,
    };

    fn hit(
        target: Option<u64>,
        point: [f64; 3],
        normal: [f64; 3],
        zone: Option<&str>,
    ) -> EventKind {
        EventKind::Hit {
            projectile: 1,
            shooter: EntityId(1),
            target: target.map(EntityId),
            attachment: None,
            point,
            normal,
            speed_mps: 900.0,
            energy_j: 1700.0,
            material: Some("drywall".into()),
            depth_m: None,
            zone: zone.map(str::to_owned),
            plate: None,
            plate_wear: None,
            plate_failed: None,
            medium: None,
            round: None,
            burst: None,
            bursts: false,
        }
    }

    fn through(target: u64, normal: [f64; 3], zone: Option<&str>) -> EventKind {
        EventKind::Penetrate {
            projectile: 1,
            shooter: EntityId(1),
            target: EntityId(target),
            point: [0.0, 1.0, -10.0],
            exit: [0.0, 1.0, -10.012],
            normal,
            material: Some("drywall".into()),
            zone: zone.map(str::to_owned),
            thickness_m: 0.012,
            entry_speed_mps: 900.0,
            entry_energy_j: 1700.0,
            speed_mps: 800.0,
            energy_j: 1300.0,
        }
    }

    fn glance(
        target: Option<u64>,
        normal: [f64; 3],
        material: Option<&str>,
        direction: [f64; 3],
    ) -> EventKind {
        EventKind::Ricochet {
            projectile: 1,
            shooter: EntityId(1),
            target: target.map(EntityId),
            point: [3.0, 1.0, -10.0],
            normal,
            material: material.map(str::to_owned),
            entry_speed_mps: 900.0,
            entry_energy_j: 1700.0,
            speed_mps: 880.0,
            energy_j: 1650.0,
            direction,
        }
    }

    /// Everything is a surface that stays, kept in its entity's frame as the event has it.
    fn stays(
        target: EntityId,
        point: [f64; 3],
        normal: [f64; 3],
        along: Option<[f64; 3]>,
    ) -> Option<Anchor> {
        Some(Anchor::Entity {
            entity: target,
            point,
            normal,
            along,
        })
    }

    /// Where an anchor is on `e` as the world has it, in the posture `posture` gives it.
    fn at(anchor: &Anchor, e: &Entity, posture: Option<&Posture>) -> Option<Placed> {
        anchor.on(e, e.position, e.rotation_y_deg, posture, None)
    }

    /// A mark that stays on `anchor` (what else it says does not matter to where it is).
    fn marked(anchor: &Anchor) -> ImpactMark {
        ImpactMark {
            tick: 0,
            point: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            material: None,
            calibre_mm: 7.62,
            exit: false,
            along: None,
            on: Some(*anchor),
        }
    }

    /// Whether a mark on an anchor is nowhere: the entity it stays on gone from the world.
    fn gone(anchor: &Anchor) -> bool {
        marked(anchor)
            .in_world(|_| None, |_| None, |_| None)
            .is_none()
    }

    /// A flat world with one soldier standing at the origin, in a running simulation.
    fn soldier() -> (Sim, EntityId) {
        let mut world = World::new("marks", 7);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let id = world
            .add_entity(EntityDraft {
                name: "Soldier".into(),
                components: vec![
                    Component::Character(Character::default()),
                    Component::Health(Health::default()),
                ],
                ..EntityDraft::default()
            })
            .expect("a valid entity");
        let mut sim = Sim::new(world).expect("a valid world");
        sim.step(2);
        (sim, id)
    }

    #[test]
    fn a_ricochet_leaves_one_scuff_along_the_path_in_the_surface() {
        let mut ring = MarkRing::default();
        // Off a wall that faces +z, flying on to +x and a little off the wall.
        let away = [0.96, 0.0, 0.28];
        ring.note(
            9,
            &glance(Some(5), [0.0, 0.0, 3.0], Some("sheet_steel"), away),
            Some(5.56),
            stays,
        );
        let marks: Vec<_> = ring.marks().collect();
        assert_eq!(marks.len(), 1, "one scuff, no hole: {marks:?}");
        let scuff = marks[0];
        assert!(scuff.is_scuff() && !scuff.exit);
        assert_eq!(scuff.tick, 9);
        assert_eq!(scuff.point, [3.0, 1.0, -10.0], "at the glancing point");
        assert_eq!(scuff.normal, [0.0, 0.0, 1.0]);
        assert_eq!(scuff.material.as_deref(), Some("sheet_steel"));
        assert_eq!(scuff.calibre_mm, 5.56);
        // Its direction is the path's part in the surface, a unit vector: +x, nothing of z.
        let along = scuff.along.unwrap();
        assert!((along[0] - 1.0).abs() < 1e-12 && along[1] == 0.0 && along[2].abs() < 1e-12);
        // The ground counts as a hit's does, and keeps its mark as a point of the world.
        ring.note(
            10,
            &glance(None, [0.0, 1.0, 0.0], Some("earth"), [0.0, 0.2, -1.0]),
            None,
            stays,
        );
        let ground = ring.marks().last().unwrap();
        assert_eq!(ground.along, Some([0.0, 0.0, -1.0]));
        assert_eq!(ground.calibre_mm, DEFAULT_CALIBRE_MM);
        assert_eq!(ground.on, None);
    }

    #[test]
    fn a_hit_and_a_penetration_leave_holes_not_scuffs() {
        let mut ring = MarkRing::default();
        ring.note(
            1,
            &hit(Some(3), [1.0; 3], [0.0, 1.0, 0.0], None),
            None,
            stays,
        );
        ring.note(2, &through(5, [0.0, 0.0, 1.0], None), None, stays);
        assert_eq!(ring.len(), 3);
        assert!(ring.marks().all(|m| !m.is_scuff()), "{ring:?}");
    }

    #[test]
    fn water_and_ways_with_no_direction_leave_no_scuff() {
        let mut ring = MarkRing::default();
        // A skip off water names no material.
        ring.note(
            1,
            &glance(Some(4), [0.0, 1.0, 0.0], None, [0.0, 0.1, -1.0]),
            None,
            stays,
        );
        // A path straight along the normal has no direction in the surface; hostile numbers.
        let up = [0.0, 1.0, 0.0];
        for direction in [
            [0.0, 1.0, 0.0],
            [0.0; 3],
            [f64::NAN, 0.0, 1.0],
            [f64::INFINITY, 0.0, 0.0],
        ] {
            ring.note(1, &glance(None, up, Some("steel"), direction), None, stays);
        }
        ring.note(
            1,
            &glance(None, [0.0; 3], Some("steel"), [1.0, 0.0, 0.0]),
            None,
            stays,
        );
        assert!(ring.is_empty(), "{ring:?}");
    }

    #[test]
    fn scuffs_share_the_ring_s_limit_and_order_with_the_holes() {
        let mut ring = MarkRing::default();
        let up = [0.0, 1.0, 0.0];
        for tick in 0..(MARKS_MAX as u64 + 10) {
            if tick & 1 == 0 {
                ring.note(
                    tick,
                    &glance(None, up, Some("steel"), [1.0, 0.1, 0.0]),
                    None,
                    stays,
                );
            } else {
                ring.note(tick, &hit(None, [0.0; 3], up, None), None, stays);
            }
        }
        assert_eq!(ring.len(), MARKS_MAX);
        let kept: Vec<(u64, bool)> = ring.marks().map(|m| (m.tick, m.is_scuff())).collect();
        assert_eq!(kept.first(), Some(&(10, true)), "the oldest went first");
        assert_eq!(kept.last(), Some(&(MARKS_MAX as u64 + 9, false)));
        assert!(kept.windows(2).all(|w| w[0].0 + 1 == w[1].0));
        assert!(kept.iter().all(|(tick, scuff)| *scuff == (tick & 1 == 0)));
    }

    #[test]
    fn a_penetration_leaves_an_entry_and_an_exit_facing_away() {
        let mut ring = MarkRing::default();
        ring.note(7, &through(5, [0.0, 0.0, 2.0], None), Some(5.7), stays);
        let marks: Vec<_> = ring.marks().collect();
        assert_eq!(marks.len(), 2);
        assert!(!marks[0].exit && marks[1].exit);
        assert_eq!(marks[0].normal, [0.0, 0.0, 1.0], "a unit normal");
        assert_eq!(marks[1].normal, [0.0, 0.0, -1.0], "the far side");
        assert_eq!(marks[1].point, [0.0, 1.0, -10.012]);
        assert_eq!(marks[0].calibre_mm, 5.7);
        assert_eq!(marks[0].material.as_deref(), Some("drywall"));
    }

    #[test]
    fn a_hit_leaves_one_mark_and_the_ground_counts() {
        let mut ring = MarkRing::default();
        ring.note(
            1,
            &hit(Some(3), [1.0, 1.0, 1.0], [0.0, 1.0, 0.0], None),
            None,
            stays,
        );
        ring.note(
            2,
            &hit(None, [2.0, 0.0, 1.0], [0.0, 1.0, 0.0], None),
            None,
            stays,
        );
        assert_eq!(ring.len(), 2);
        assert_eq!(
            ring.marks().next().map(|m| m.calibre_mm),
            Some(DEFAULT_CALIBRE_MM)
        );
    }

    #[test]
    fn a_character_and_a_rigid_body_leave_marks_that_stay_on_them() {
        // What was left out before (a wound is another topic, and a mark would stay behind in
        // the air): both are marked now, each in the frame of what it hit.
        let mut ring = MarkRing::default();
        let zone = Some("thorax");
        ring.note(
            1,
            &hit(Some(3), [0.0, 1.4, -0.3], [0.0, 0.0, -1.0], zone),
            Some(5.56),
            stays,
        );
        ring.note(1, &through(3, [0.0, 0.0, 1.0], zone), None, stays);
        ring.note(
            1,
            &glance(Some(4), [0.0, 1.0, 0.0], Some("steel"), [0.0, 0.1, -1.0]),
            None,
            stays,
        );
        let marks: Vec<_> = ring.marks().collect();
        assert_eq!(marks.len(), 4, "{marks:?}");
        for m in &marks {
            assert!(
                matches!(
                    m.on,
                    Some(Anchor::Entity { entity, .. }) if entity == EntityId(3) || entity == EntityId(4)
                ),
                "{:?}",
                m.on
            );
        }
        assert_eq!(marks[0].point, [0.0, 1.4, -0.3], "the hit is where it was");
        // A target the host says nothing of (gone from the world) leaves nothing.
        let gone = |_: EntityId, _: [f64; 3], _: [f64; 3], _: Option<[f64; 3]>| None;
        let mut ring = MarkRing::default();
        ring.note(
            1,
            &hit(Some(3), [0.0, 1.4, -0.3], [0.0, 0.0, -1.0], zone),
            None,
            gone,
        );
        ring.note(1, &through(3, [0.0, 0.0, 1.0], zone), None, gone);
        ring.note(
            1,
            &glance(Some(4), [0.0, 1.0, 0.0], Some("steel"), [1.0, 0.1, 0.0]),
            None,
            gone,
        );
        assert!(ring.is_empty(), "{ring:?}");
    }

    #[test]
    fn hostile_numbers_are_skipped_and_a_calibre_is_bounded() {
        let mut ring = MarkRing::default();
        for (point, normal) in [
            ([f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, f64::INFINITY, 0.0], [0.0, 1.0, 0.0]),
            ([0.0; 3], [0.0; 3]),
            ([0.0; 3], [f64::NAN, 0.0, 1.0]),
        ] {
            ring.note(1, &hit(None, point, normal, None), Some(5.0), stays);
        }
        ring.note(1, &through(3, [0.0; 3], None), None, stays);
        assert!(ring.is_empty());
        ring.note(
            1,
            &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None),
            Some(f64::NAN),
            stays,
        );
        ring.note(
            1,
            &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None),
            Some(1e9),
            stays,
        );
        ring.note(
            1,
            &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None),
            Some(-3.0),
            stays,
        );
        let calibres: Vec<f64> = ring.marks().map(|m| m.calibre_mm).collect();
        assert_eq!(
            calibres,
            [DEFAULT_CALIBRE_MM, CALIBRE_RANGE_MM.1, DEFAULT_CALIBRE_MM]
        );
    }

    #[test]
    fn the_ring_is_bounded_ordered_and_drops_the_oldest() {
        let mut ring = MarkRing::default();
        for tick in 0..(MARKS_MAX as u64 + 10) {
            ring.note(
                tick,
                &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None),
                None,
                stays,
            );
        }
        assert_eq!(ring.len(), MARKS_MAX);
        let ticks: Vec<u64> = ring.marks().map(|m| m.tick).collect();
        assert_eq!(ticks.first(), Some(&10));
        assert_eq!(ticks.last(), Some(&(MARKS_MAX as u64 + 9)));
        assert!(ticks.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn an_age_comes_from_ticks() {
        let mark = ImpactMark {
            tick: 60,
            point: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            material: None,
            calibre_mm: 7.62,
            exit: false,
            along: None,
            on: None,
        };
        assert_eq!(mark.age_s(60), 0.0);
        assert!((mark.age_s(90) - 0.5).abs() < 1e-12);
        assert_eq!(mark.age_s(10), 0.0, "a mark of a later tick is brand new");
        assert!(!mark.on_body());
    }

    /// An entity standing at `position`, turned by `yaw`, with what `give` adds.
    fn entity(position: [f64; 3], yaw_deg: f64, give: impl Fn(&mut EntityDraft)) -> Entity {
        let mut draft = EntityDraft {
            position,
            ..EntityDraft::default()
        };
        give(&mut draft);
        let mut world = World::new("frames", 3);
        let id = world.add_entity(draft).expect("a valid entity");
        let e = world.entity_mut(id).expect("it");
        e.rotation_y_deg = yaw_deg;
        world.entity(id).expect("it").clone()
    }

    fn plain(_: &mut EntityDraft) {}

    /// Whether two placed marks are the same to within a rounding of the sines (a half turn
    /// leaves 1e-16 where a zero was).
    fn same(a: Option<Placed>, b: Option<Placed>) -> bool {
        let (Some(a), Some(b)) = (a, b) else {
            return a.is_none() && b.is_none();
        };
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
        near(a.point, b.point)
            && near(a.normal, b.normal)
            && match (a.along, b.along) {
                (Some(x), Some(y)) => near(x, y),
                (None, None) => true,
                _ => false,
            }
    }

    fn soldier_entity(sim: &Sim, id: EntityId) -> Entity {
        sim.world().entity(id).expect("the soldier").clone()
    }

    #[test]
    fn a_mark_in_an_entity_s_frame_follows_its_turn_and_its_move() {
        // A crate at the origin, facing north: a hole on the face that looks south, a hand's
        // width to its right, and a scuff along the way a round went on towards the east.
        let hole = Anchor::Entity {
            entity: EntityId(5),
            point: [0.3, 1.0, 0.1],
            normal: [0.0, 0.0, 1.0],
            along: None,
        };
        let scuff = Anchor::Entity {
            entity: EntityId(5),
            point: [-0.2, 1.0, 0.1],
            normal: [0.0, 0.0, 1.0],
            along: Some([1.0, 0.0, 0.0]),
        };
        let mark = |point, normal, along| {
            Some(Placed {
                point,
                normal,
                along,
            })
        };
        let same_as = entity([0.0; 3], 0.0, plain);
        assert!(same(
            at(&hole, &same_as, None),
            mark([0.3, 1.0, 0.1], [0.0, 0.0, 1.0], None),
        ));
        // Turned a half turn and moved to 10 m north, 2 m up: the face looks south no more
        // (the mark is on the crate's far side from where it stood), 30 cm to the west, and
        // the scuff runs towards the west.
        let turned = entity([0.0, 2.0, -10.0], 180.0, plain);
        assert!(same(
            at(&hole, &turned, None),
            mark([-0.3, 3.0, -10.1], [0.0, 0.0, -1.0], None),
        ));
        assert!(same(
            at(&scuff, &turned, None),
            mark([0.2, 3.0, -10.1], [0.0, 0.0, -1.0], Some([-1.0, 0.0, 0.0])),
        ));
        // Turned 90 degrees: the face looks east.
        let side = entity([0.0; 3], 90.0, plain);
        assert!(same(
            at(&hole, &side, None),
            mark([0.1, 1.0, -0.3], [1.0, 0.0, 0.0], None),
        ));
        // The entity gone: nowhere. A way that is not a number: nowhere.
        assert!(gone(&hole));
        let broken = Anchor::Entity {
            entity: EntityId(5),
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            along: Some([f64::NAN, 0.0, 0.0]),
        };
        assert!(at(&broken, &same_as, None).is_none());
    }

    #[test]
    fn a_mark_on_a_body_follows_its_posture_and_its_facing() {
        let (sim, id) = soldier();
        let standing = sim.world().entity(id).expect("the soldier").clone();
        assert!(standing.position.iter().all(|c| c.abs() < 1e-9));
        // A round met the front of the chest.
        let point = [0.0, 1.4, -0.3];
        let normal = [0.0, 0.0, -1.0];
        let anchor = anchored(&sim, |_| None, false, id, point, normal, None).expect("it stays on");
        assert!(
            matches!(anchor, Anchor::Body { entity, .. } if entity == id),
            "{anchor:?}"
        );
        // Where it hit, as the body stands now.
        let now = at(&anchor, &standing, sim.posture(id)).expect("placed");
        assert!((now.point[1] - 1.4).abs() < 1e-9 && (now.point[2] + 0.3).abs() < 1e-9);
        assert_eq!(now.normal, normal);
        assert!((now.along).is_none());

        // Prone: the same mark is on the chest of the body as it lies, face down: at the
        // ground, the way out of it pointing down.
        let mut sim = sim;
        sim.set_input(
            id,
            Input {
                stance: Stance::Prone,
                ..Input::default()
            },
        )
        .expect("input");
        for _ in 0..180 {
            sim.step(1);
        }
        assert!(sim.posture(id).is_some_and(|p| p.lying() > 0.99));
        let prone = sim.world().entity(id).expect("the soldier").clone();
        let lying = at(&anchor, &prone, sim.posture(id)).expect("placed");
        assert!(lying.point[1].abs() < 0.05, "{:?}", lying.point);
        assert!((lying.normal[1] + 1.0).abs() < 1e-6, "{:?}", lying.normal);
        // It is not where the round hit any more: the body moved on from there.
        assert!((lying.point[1] - 1.4).abs() > 1.0);
        // Drawn as standing tall by a host that says nothing of the body: as it stood.
        let tall = at(&anchor, &prone, None).expect("placed");
        assert!((tall.point[1] - 1.4).abs() < 1e-9, "{:?}", tall.point);
        // A body that cannot be measured (no character left), or is gone: nowhere.
        let mut world = World::new("none", 3);
        let bare = world
            .add_entity(EntityDraft::default())
            .expect("a valid entity");
        let bare = world.entity(bare).expect("it").clone();
        assert!(at(&anchor, &bare, None).is_none());
        assert!(gone(&anchor));

        // Turned: a body facing another way carries the mark round with it.
        let mut turned = standing.clone();
        turned.position = [10.0, 0.0, 5.0];
        turned.rotation_y_deg = 90.0;
        let facing = at(&anchor, &turned, None).expect("placed");
        assert!(
            (facing.point[0] - 9.7).abs() < 1e-9
                && (facing.point[1] - 1.4).abs() < 1e-9
                && (facing.point[2] - 5.0).abs() < 1e-9,
            "{:?}",
            facing.point
        );
        assert!((facing.normal[0] + 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_anchor_of_a_hit_is_the_frame_at_the_hit() {
        let (sim, id) = soldier();
        // On the capsule of the standing body: its own frame.
        let chest = anchored(
            &sim,
            |_| None,
            false,
            id,
            [0.0, 1.4, -0.3],
            [0.0, 0.0, -1.0],
            None,
        )
        .expect("it stays on");
        assert!(matches!(chest, Anchor::Body { .. }), "{chest:?}");
        // Within the tolerance of it (the capsule is what a round reports, to a rounding).
        let near = anchored(
            &sim,
            |_| None,
            false,
            id,
            [0.0, 1.4, -0.315],
            [0.0, 0.0, -1.0],
            None,
        )
        .expect("it stays on");
        assert!(matches!(near, Anchor::Body { .. }), "{near:?}");
        // Ahead of the body (the collider of what it wears): still the body's frame, the mark
        // where the round stopped, 20 cm ahead of the skin.
        let worn = anchored(
            &sim,
            |_| None,
            false,
            id,
            [0.0, 1.4, -0.5],
            [0.0, 0.0, -1.0],
            None,
        )
        .expect("it stays on");
        assert!(matches!(worn, Anchor::Body { .. }), "{worn:?}");
        let standing = soldier_entity(&sim, id);
        let worn_at = at(&worn, &standing, None).expect("placed");
        assert!((worn_at.point[2] + 0.5).abs() < 1e-9, "{:?}", worn_at.point);
        // Under the skin (where a round entered a zone inside the body): the body's frame, and
        // the mark brought out to the skin over it, the way it lies off the axis.
        let under = anchored(
            &sim,
            |_| None,
            false,
            id,
            [0.0, 1.4, -0.1],
            [0.0, 0.5, -0.5],
            None,
        )
        .expect("it stays on");
        assert!(matches!(under, Anchor::Body { .. }), "{under:?}");
        let under_at = at(&under, &standing, None).expect("placed");
        assert!(
            under_at.point[0].abs() < 1e-9
                && (under_at.point[1] - 1.4).abs() < 1e-9
                && (under_at.point[2] + 0.3).abs() < 1e-9,
            "{:?}",
            under_at.point
        );
        assert_eq!(under_at.normal, [0.0, 0.0, -1.0], "square to the body");
        // A scuff's way is kept in the frame's axes: towards the body's right, in front.
        let scuff = anchored(
            &sim,
            |_| None,
            false,
            id,
            [0.0, 1.4, -0.3],
            [0.0, 0.0, -1.0],
            Some([1.0, 0.0, 0.0]),
        )
        .expect("it stays on");
        assert!(
            matches!(
                scuff,
                Anchor::Body {
                    along: Some([0.0, 1.0, 0.0]),
                    ..
                }
            ),
            "{scuff:?}"
        );
        // A target that is gone, or a number that is not one: nothing.
        assert!(
            anchored(
                &sim,
                |_| None,
                false,
                EntityId(99),
                [0.0; 3],
                [0.0, 1.0, 0.0],
                None
            )
            .is_none()
        );
        assert!(
            anchored(
                &sim,
                |_| None,
                false,
                id,
                [f64::NAN, 1.4, -0.3],
                [0.0, 0.0, -1.0],
                None
            )
            .is_none()
        );
        assert!(
            anchored(
                &sim,
                |_| None,
                false,
                id,
                [0.0, 1.4, -0.3],
                [f64::NAN, 0.0, 0.0],
                None
            )
            .is_none()
        );

        // A body that dropped within the tick of the hit (a leg the round broke): the capsule
        // it has now does not hold the point, the one it had before the tick does.
        let mut sim = sim;
        sim.set_input(
            id,
            Input {
                stance: Stance::Prone,
                ..Input::default()
            },
        )
        .expect("input");
        for _ in 0..180 {
            sim.step(1);
        }
        let was = Posture::default();
        let dropped = anchored(
            &sim,
            |_| Some(was),
            false,
            id,
            [0.0, 1.4, -0.3],
            [0.0, 0.0, -1.0],
            None,
        )
        .expect("it stays on");
        assert!(
            matches!(dropped, Anchor::Body { .. }),
            "in the body's frame as it stood"
        );
        // With nothing known of the body before the tick, the body as it lies keeps it: near
        // it, never further than a mark may float ahead of a skin.
        let unknown = anchored(
            &sim,
            |_| None,
            false,
            id,
            [0.0, 1.4, -0.3],
            [0.0, 0.0, -1.0],
            None,
        )
        .expect("it stays on");
        assert!(matches!(unknown, Anchor::Body { .. }), "{unknown:?}");
        let lying = sim.world().entity(id).expect("the soldier").clone();
        let shown = at(&unknown, &lying, sim.posture(id)).expect("placed");
        // A lying body's capsule is 0.18 m thin: the mark is a quarter of a metre above it.
        assert!(
            shown.point[1] > 0.3 && shown.point[1] < 0.7,
            "{:?}",
            shown.point
        );
    }

    #[test]
    fn a_mark_on_a_body_that_is_down_lies_with_it() {
        let (sim, id) = soldier();
        let standing = soldier_entity(&sim, id);
        let mut world = sim.world().clone();
        world
            .entity_mut(id)
            .expect("the soldier")
            .set_component(Component::Health(gamecraft_world::Health {
                current: 0.0,
                ..gamecraft_world::Health::default()
            }));
        let sim = Sim::new(world).expect("a simulation");
        let fallen = soldier_entity(&sim, id);
        assert!(fallen.is_down());
        let (chest, ahead) = ([0.0, 1.4, -0.3], [0.0, 0.0, -1.0]);
        // The round that downed it met it standing, under the skin too (a zone's entry): the
        // hole is on the chest, and the chest is 1.4 m to the left of the feet now.
        for point in [chest, [0.0, 1.4, -0.1]] {
            let anchor = anchored(&sim, |_| None, true, id, point, ahead, None).expect("it stays");
            let up = at(&anchor, &standing, None).expect("placed");
            assert!((up.point[1] - 1.4).abs() < 1e-9 && (up.point[2] + 0.3).abs() < 1e-9);
            let now = at(&anchor, &fallen, None).expect("placed");
            let [x, y, z] = now.point;
            assert!(
                (x + 1.4).abs() < 1e-9 && (y - 0.3).abs() < 1e-9 && (z + 0.3).abs() < 1e-9,
                "{now:?}"
            );
            assert!((now.normal[2] + 1.0).abs() < 1e-9, "{now:?}");
        }
        // A round that met it where it lies: the mark is where it hit, and goes along when the
        // body gets up (its right side was the upper one).
        let top = [-1.4, 0.6, 0.0];
        let anchor =
            anchored(&sim, |_| None, false, id, top, [0.0, 1.0, 0.0], None).expect("it stays");
        let now = at(&anchor, &fallen, None).expect("placed");
        assert!(
            now.point.iter().zip(top).all(|(a, b)| (a - b).abs() < 1e-9),
            "{now:?}"
        );
        let up = at(&anchor, &standing, None).expect("placed");
        assert!(
            (up.point[0] - 0.3).abs() < 1e-9 && (up.point[1] - 1.4).abs() < 1e-9,
            "{up:?}"
        );
    }

    #[test]
    fn the_ground_s_mark_is_where_it_hit_and_hostile_numbers_are_nowhere() {
        let ground = ImpactMark {
            tick: 1,
            point: [1.0, 0.0, 2.0],
            normal: [0.0, 1.0, 0.0],
            material: None,
            calibre_mm: 7.62,
            exit: false,
            along: None,
            on: None,
        };
        assert_eq!(
            ground.in_world(|_| None, |_| None, |_| None),
            Some(Placed {
                point: [1.0, 0.0, 2.0],
                normal: [0.0, 1.0, 0.0],
                along: None,
            })
        );
        for (point, normal, along) in [
            ([f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], None),
            ([0.0; 3], [0.0; 3], None),
            ([0.0; 3], [0.0, 1.0, 0.0], Some([f64::INFINITY, 0.0, 0.0])),
        ] {
            assert!(placed(point, normal, along).is_none());
        }
        // A scuff's way is a unit vector.
        let scuff = ImpactMark {
            along: Some([0.0, 0.0, 3.0]),
            ..ground.clone()
        };
        assert_eq!(
            scuff
                .in_world(|_| None, |_| None, |_| None)
                .and_then(|p| p.along),
            Some([0.0, 0.0, 1.0])
        );
        assert!(scuff.is_scuff() && !scuff.on_body());
    }
}
