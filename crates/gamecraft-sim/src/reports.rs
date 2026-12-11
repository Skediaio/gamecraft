//! What was seen, said as a report (`docs/design/ai.md`, *Teams*, *Reporting what was seen*).
//!
//! The tick a member of a team, or a behaviour on its own, with the AI numbers **sees an
//! enemy by its own eyes and has noticed it** (its own knowledge of it at
//! [`crate::ai::REACT_KNOWLEDGE`]: before that it has not noticed it) **that nobody of its
//! team reported in this contact**, it says once what it sees, as a [`EventKind::Report`]:
//! everything of it is what the simulation already kept ([`crate::ai`], *Knowledge*) and
//! never a decision, so it is in no hash. The facts are the simulation's; the words are not
//! built here: the session gives the event a key and arguments of the language files
//! (`docs/design/locale.md`), and a pack's HUD, radio or script shows them or does not.
//!
//! - **Who**: the member that reports, [`EventKind::Report::entity`]: of the members that
//!   see a not yet reported enemy, having noticed it, the lowest id ([`raise`] walks them in
//!   id order, and one report covers every enemy its reporter is the first to tell of).
//! - **What and how many**: the enemy it reports, the nearest of those it is the first to tell
//!   of ([`EventKind::Report::enemy`]; the others are this report's too, so each enemy is
//!   reported once a contact), and how many enemies it sees now (`count`).
//! - **Where**: where it sees that enemy, its chest (`position`); from the reporter to it a
//!   compass **bearing**, clockwise from north ([`bearing_deg`]: 0 north, 90 east), and the
//!   horizontal **distance** in metres; and the **named place** the enemy stands in: the
//!   smallest `zone` entity that has a name and holds the point ([`the_place`]). A zone is
//!   the world's own way of naming a place, so no radius of "near" is invented; in the open
//!   there is none.
//! - **When**: the tick of the event.
//!
//! A contact that is lost arms the reports again, as it does `contact`: what was said is
//! kept beside the contact's own report in [`crate::teams`] ([`Said`]), at most
//! [`REPORTED_MAX`] enemies of it. A told knowledge alone never reports: `seen` is set by
//! perception only, so the reporter is an eye-witness.
//!
//! # Reported again
//!
//! Once a contact was said, it is **reported again when it changed** (2026-12-11), and never
//! more often than the team's numbers allow, so a reader is not flooded ([`raise`]). The
//! numbers are data of the `team` component ([`gamecraft_world::ReportRule`]), with the
//! engine's defaults for a behaviour on its own:
//!
//! - **Moved**: an enemy that was reported in this contact is seen again `report_moved_m` or
//!   farther from where it was reported last ([`Again::Moved`]): where it is now, by the
//!   first member by id that sees it there. A move is measured from the report before it,
//!   never from the first place.
//! - **Count**: a member sees a number of enemies that differs from the `count` it said last
//!   (a member that said nothing yet: from the team's last report; [`Again::Count`]): said
//!   about the nearest enemy it sees. Judged per member, so two members with a different view
//!   do not answer each other for ever.
//! - **Down**: an enemy that was reported in this contact went down, and the team's
//!   `report_down` is on ([`Again::Down`]): said by the member that saw it go down, else the
//!   first by id with the numbers, where it lies. Nothing more is said about that enemy.
//!
//! What keeps the noise bounded: a member says at most one report a tick; a repeat is said
//! only when the team's last report is `report_every_s` old, at most one a tick, and only
//! what still holds then (an enemy that moved and moved back, or a count that rose and fell
//! back, says nothing); a move is said once per place and a down once; and a **new** enemy
//! (one nobody reported in this contact) is news: it is said at once, whatever the clock,
//! and starts the clock over. So a member says at most one report a tick, a repeat comes
//! never in the tick of news, and besides its news a team says at most one repeat every
//! `report_every_s`, however many members and enemies there are. The event says which it is
//! in `again` ([`EventKind::Report::again`]; `None` for a first sighting, left out of its
//! JSON, so that JSON is as it was).

use std::collections::BTreeMap;

use gamecraft_math::{Portable, rad_to_deg, wrap_deg};
use gamecraft_world::{Entity, EntityId, ReportRule, World, ZoneShape};

use crate::ai::REACT_KNOWLEDGE;
use crate::behaviour::Brain;
use crate::events::{Again, EventKind};

/// The step the words of a report round a distance to, metres: a soldier says three hundred
/// metres, not 284.7 ([`rounded_distance_m`]). The event itself carries the distance as it
/// is.
pub const DISTANCE_STEP_M: f64 = 10.0;
/// Most enemies a contact remembers as reported ([`raise`]): a contact that lasts for hours
/// and an enemy replaced again and again would grow the set for ever; beyond it the lowest
/// id (the oldest enemy) is forgotten first, and may be reported again.
pub const REPORTED_MAX: usize = 64;
/// The width of one of the eight points of the compass, degrees ([`direction`]).
pub const SECTOR_DEG: f64 = 45.0;
/// Half of a sector: where the next point of the compass begins ([`direction`]).
pub const SECTOR_HALF_DEG: f64 = 22.5;
/// The eight points of the compass, clockwise from north: the neutral names a report's
/// direction takes ([`direction`]) and the words' keys end with (`report.sighting.<name>`,
/// `docs/design/locale.md`).
pub const DIRECTIONS: [&str; 8] = [
    "north",
    "north_east",
    "east",
    "south_east",
    "south",
    "south_west",
    "west",
    "north_west",
];

/// A compass bearing from `from` to `to`, clockwise from north (0 north, 90 east, 180
/// south), in degrees 0 to 360: the same convention as the map's ruler
/// (`gamecraft_project::map::bearing`). `None` when either point holds a number that is not
/// finite (a NaN position is nobody's); 0 where the two coincide horizontally.
pub fn bearing_deg(from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    if !from.iter().chain(to.iter()).all(|v| v.is_finite()) {
        return None;
    }
    // North is -Z and east is +X, so the bearing is the angle of (east, north) = (dx, -dz).
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    if dx == 0.0 && dz == 0.0 {
        // The arc tangent of (0, -0) is half a turn: a point on itself is no direction.
        return Some(0.0);
    }
    Some(wrap_deg(rad_to_deg(dx.patan2(-dz))))
}

/// The horizontal distance between two points, metres; `None` when either holds a number
/// that is not finite.
pub fn distance_m(from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    if !from.iter().chain(to.iter()).all(|v| v.is_finite()) {
        return None;
    }
    Some((to[0] - from[0]).phypot(to[2] - from[2]))
}

/// The point of the compass a bearing lies in, one of [`DIRECTIONS`]: each is
/// [`SECTOR_DEG`] wide and centred on its own bearing (north is 337.5 to 22.5). A bearing
/// that is not finite is north.
pub fn direction(bearing: f64) -> &'static str {
    let north = || DIRECTIONS.first().copied().unwrap_or("north");
    if !bearing.is_finite() {
        return north();
    }
    let sector = ((wrap_deg(bearing) + SECTOR_HALF_DEG) / SECTOR_DEG).floor();
    if sector >= 0.0 && sector < DIRECTIONS.len() as f64 {
        DIRECTIONS
            .get(sector as usize)
            .copied()
            .unwrap_or_else(north)
    } else {
        north()
    }
}

/// A distance as the words of a report say it: rounded to [`DISTANCE_STEP_M`], and never
/// less than one step (an enemy at arm's length is "10 m", not "0 m"). A distance that is
/// not finite or negative reads 0.
pub fn rounded_distance_m(distance_m: f64) -> f64 {
    distance_arg(distance_m) as f64
}

/// The distance argument of a report's words, whole metres ([`rounded_distance_m`]): a
/// multiple of [`DISTANCE_STEP_M`], never less than one step, at most what fits; a distance
/// that is not finite or negative reads 0.
pub fn distance_arg(distance_m: f64) -> u64 {
    if !distance_m.is_finite() || distance_m < 0.0 {
        return 0;
    }
    let cap = u64::MAX / (DISTANCE_STEP_M as u64);
    let steps = ((distance_m / DISTANCE_STEP_M).round() as u64).clamp(1, cap);
    steps.saturating_mul(DISTANCE_STEP_M as u64)
}

/// Whether the `zone` of `zone` holds the point `at`: horizontally in its footprint (a
/// circle, or a box turned by the entity's yaw; the sizes take the entity's scale) and
/// vertically between the zone's base and its top. The same zone as a character is inside
/// ([`crate::events::inside`]), judged for a point.
pub fn holds(zone: &Entity, at: [f64; 3]) -> bool {
    let Some(z) = zone.zone() else {
        return false;
    };
    let s = zone.scale;
    let [px, py, pz] = zone.position;
    if ![
        px, py, pz, s.x, s.y, s.z, at[0], at[1], at[2], z.radius_m, z.size[0], z.size[1],
    ]
    .iter()
    .all(|v| v.is_finite())
    {
        return false;
    }
    if !(at[1] >= py && at[1] <= py + z.height_m * s.y) {
        return false;
    }
    let (dx, dz) = (at[0] - px, at[2] - pz);
    match z.shape {
        ZoneShape::Circle => {
            let r = z.radius_m * s.middle();
            dx * dx + dz * dz <= r * r
        }
        ZoneShape::Box => {
            // World to local: the inverse of the entity's turn, counter-clockwise from above.
            let (sin, cos) = gamecraft_math::deg_to_rad(zone.rotation_y_deg).psin_cos();
            let lx = dx * cos - dz * sin;
            let lz = dx * sin + dz * cos;
            lx.abs() <= z.size[0] * s.x / 2.0 && lz.abs() <= z.size[1] * s.z / 2.0
        }
    }
}

/// The footprint of the `zone` of `zone`, square metres: what decides which of two named
/// zones that hold a point is the place (the smaller: the porch, not the yard, not the
/// range). `None` without a `zone`, or for sizes that are not finite.
pub fn area_m2(zone: &Entity) -> Option<f64> {
    let z = zone.zone()?;
    let s = zone.scale;
    let area = match z.shape {
        ZoneShape::Circle => {
            let r = z.radius_m * s.middle();
            core::f64::consts::PI * r * r
        }
        ZoneShape::Box => z.size[0] * s.x * z.size[1] * s.z,
    };
    area.is_finite().then_some(area)
}

/// The named place the point `at` is in: among the entities of `world` with a `zone` that
/// have a name and hold the point ([`holds`]), the one with the smallest footprint
/// ([`area_m2`]); on a tie the lower id. `None` in the open: a zone without a name is no
/// place. Walks the entities of the world, so it is asked when a report is said (once per
/// enemy per contact), never per tick.
pub fn the_place(world: &World, at: [f64; 3]) -> Option<EntityId> {
    let mut best: Option<(f64, EntityId)> = None;
    for zone in world.entities().filter(|e| e.zone().is_some()) {
        if zone.name.trim().is_empty() || !holds(zone, at) {
            continue;
        }
        let Some(area) = area_m2(zone) else {
            continue;
        };
        let better = best.is_none_or(|(a, id)| area < a || (area == a && zone.id < id));
        if better {
            best = Some((area, zone.id));
        }
    }
    best.map(|(_, id)| id)
}

/// What is said of one enemy of a contact: where it was reported last, and whether it was
/// reported down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Of {
    /// Where it was reported last (its chest): a move is measured from here.
    pub at: [f64; 3],
    /// It was reported down: nothing more is said of it.
    pub down: bool,
}

/// What a team, or a behaviour on its own, said of its contact: a report of the state, never
/// a decision, so it is in no hash.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Said {
    /// Every enemy reported in this contact, by id, and where each was reported last: at
    /// most [`REPORTED_MAX`]; beyond it the lowest id is forgotten first, and may be
    /// reported again.
    pub reported: BTreeMap<EntityId, Of>,
    /// The tick of the team's last report: a repeat waits for the rule's time from it.
    /// `None` until the first.
    pub last_tick: Option<u64>,
    /// The `count` of the team's last report: how many enemies its reporter saw then.
    pub last_count: Option<u32>,
    /// The count each member said last, by id: a count is judged against what the member
    /// itself reported, so two members with a different view do not answer each other for
    /// ever (a member that said nothing yet is judged against the team's last report).
    pub counts: BTreeMap<EntityId, u32>,
}

impl Said {
    /// Notes that `member` said it sees `count` enemies.
    pub(crate) fn said_count(&mut self, member: EntityId, count: u32) {
        self.counts.insert(member, count);
    }

    /// The count `member` is judged against: what it said last, else the team's last report.
    fn baseline(&self, member: EntityId) -> Option<u32> {
        self.counts.get(&member).copied().or(self.last_count)
    }

    /// Notes that `enemy` was reported at `at` (its chest), and whether it was down
    /// already (a body first reported is not reported down after it): a move is measured
    /// from there from now on.
    pub(crate) fn note(&mut self, enemy: EntityId, at: [f64; 3], down: bool) {
        if self.reported.len() >= REPORTED_MAX && !self.reported.contains_key(&enemy) {
            let lowest = self.reported.keys().next().copied();
            if let Some(lowest) = lowest {
                self.reported.remove(&lowest);
            }
        }
        self.reported.insert(enemy, Of { at, down });
    }

    /// Whether a repeat may be said at `tick`: the last report is `every_ticks` old, and
    /// there was one (the first sighting is news and never waits).
    fn due(&self, tick: u64, every_ticks: u64) -> bool {
        self.last_tick
            .is_some_and(|last| tick.saturating_sub(last) >= every_ticks)
    }
}

/// The least time between two reports, in whole ticks (at least one).
fn every_ticks_of(seconds: f64) -> u64 {
    let ticks = (seconds * f64::from(crate::TICK_HZ)).round();
    if ticks.is_finite() && ticks >= 1.0 {
        (ticks as u64).min((u64::MAX as f64) as u64)
    } else {
        1
    }
}

/// How many enemies `ai` sees now: the entries it sees, less those of an enemy that is down
/// or gone (its entry is dropped the tick after, and a casualty is nobody's sighting).
pub(crate) fn seen_count(ai: &crate::ai::Ai, world: &World) -> u32 {
    ai.knowledge
        .iter()
        .filter(|(enemy, k)| k.seen && world.entity(**enemy).is_some_and(|e| !e.is_down()))
        .count()
        .min(u32::MAX as usize) as u32
}

/// The members of `deciding` with the numbers, in id order, with where each stands: the
/// reporters of a repeat.
fn with_numbers<'a>(
    deciding: &'a [EntityId],
    world: &'a World,
    brains: &'a BTreeMap<EntityId, Brain>,
) -> impl Iterator<Item = (EntityId, &'a Entity, &'a crate::ai::Ai)> + 'a {
    deciding.iter().filter_map(|&m| {
        let ai = brains.get(&m).and_then(|b| b.ai.as_ref())?;
        let me = world.entity(m)?;
        Some((m, me, ai))
    })
}

/// The nearest enemy `ai` sees and has noticed, that stands (not down, not gone: a casualty
/// is not a sighting, as in [`seen_count`]) and that `of` accepts, with where it sees it;
/// `None` without one, or where the reporter's own place or the enemy's is not a finite
/// number.
fn nearest(
    me: &Entity,
    ai: &crate::ai::Ai,
    world: &World,
    of: impl Fn(EntityId) -> bool,
) -> Option<(f64, EntityId, [f64; 3])> {
    let mut first_of: Vec<(f64, EntityId, [f64; 3])> = ai
        .knowledge
        .iter()
        .filter(|(enemy, k)| {
            k.seen
                && k.knowledge >= REACT_KNOWLEDGE
                && world.entity(**enemy).is_some_and(|e| !e.is_down())
                && of(**enemy)
        })
        .filter_map(|(enemy, k)| {
            distance_m(me.position, k.last_known).map(|d| (d, *enemy, k.last_known))
        })
        .collect();
    first_of.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    first_of.first().copied()
}

/// Of whom a report is said and when: the team (`None` for a behaviour on its own), the tick
/// of the simulation's step as the teams count it, and the rule the contact is reported again
/// by (the team's numbers, else the engine's defaults).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Speaking {
    pub team: Option<EntityId>,
    pub tick: u64,
    pub rule: ReportRule,
}

/// Says what the members of a contact see and, once it was said, what changed of it (the
/// module docs): [`Speaking::rule`] bounds the repeats.
pub(crate) fn raise(
    speaking: &Speaking,
    deciding: &[EntityId],
    world: &World,
    brains: &BTreeMap<EntityId, Brain>,
    said: &mut Said,
    raised: &mut Vec<EventKind>,
) {
    let Speaking { team, tick, rule } = *speaking;
    // News: as many reports as members with an enemy nobody reported in this contact, one a
    // member, about the nearest of them; the tick of the team's last report and the count of
    // the last of them are what a repeat is measured from.
    for (m, me, ai) in with_numbers(deciding, world, brains) {
        let mut first_of: Vec<(f64, EntityId, [f64; 3])> = ai
            .knowledge
            .iter()
            .filter(|(enemy, k)| {
                k.seen && k.knowledge >= REACT_KNOWLEDGE && !said.reported.contains_key(enemy)
            })
            .filter_map(|(enemy, k)| {
                distance_m(me.position, k.last_known).map(|d| (d, *enemy, k.last_known))
            })
            .collect();
        if first_of.is_empty() {
            continue;
        }
        first_of.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some(&(distance, enemy, position)) = first_of.first() else {
            continue;
        };
        let Some(bearing) = bearing_deg(me.position, position) else {
            continue;
        };
        let count = seen_count(ai, world);
        raised.push(EventKind::Report {
            team,
            entity: m,
            enemy,
            position,
            count,
            bearing_deg: bearing,
            distance_m: distance,
            place: the_place(world, position),
            again: None,
        });
        for (_, enemy, position) in first_of {
            let down = world.entity(enemy).is_some_and(Entity::is_down);
            said.note(enemy, position, down);
        }
        said.last_tick = Some(tick);
        said.last_count = Some(count);
        said.said_count(m, count);
    }
    // News was said this tick: its report is the last one, and the clock starts there.
    if said.last_tick.is_none() || !said.due(tick, every_ticks_of(rule.every_s)) {
        return;
    }
    // A repeat, at most one a tick, by what matters most: an enemy down, a move, a count.
    if rule.down {
        let down = said
            .reported
            .iter()
            .find(|(enemy, of)| !of.down && world.entity(**enemy).is_some_and(Entity::is_down))
            .map(|(enemy, _)| *enemy);
        if let Some(enemy) = down {
            // The member that saw it go down (it sees it now, as the tick before ended),
            // else the first by id with the numbers.
            let reporter = with_numbers(deciding, world, brains)
                .find(|(_, _, ai)| ai.knowledge.get(&enemy).is_some_and(|k| k.seen))
                .or_else(|| with_numbers(deciding, world, brains).next());
            if let Some((m, me, ai)) = reporter {
                let lying = world.entity(enemy).map_or([0.0; 3], |e| e.position);
                if let Some((bearing, distance)) =
                    bearing_deg(me.position, lying).zip(distance_m(me.position, lying))
                {
                    let count = seen_count(ai, world);
                    raised.push(EventKind::Report {
                        team,
                        entity: m,
                        enemy,
                        position: lying,
                        count,
                        bearing_deg: bearing,
                        distance_m: distance,
                        place: the_place(world, lying),
                        again: Some(Again::Down),
                    });
                    if let Some(of) = said.reported.get_mut(&enemy) {
                        of.down = true;
                    }
                    said.last_tick = Some(tick);
                    said.last_count = Some(count);
                    said.said_count(m, count);
                    return;
                }
            }
        }
    }
    for (m, me, ai) in with_numbers(deciding, world, brains) {
        // The nearest reported enemy this member sees farther than `moved_m` from where it
        // was reported last, and not one reported down.
        let moved = nearest(me, ai, world, |enemy| {
            said.reported.get(&enemy).is_some_and(|of| {
                !of.down
                    && ai
                        .knowledge
                        .get(&enemy)
                        .and_then(|k| distance_m(of.at, k.last_known))
                        .is_some_and(|d| d >= rule.moved_m)
            })
        });
        let Some((distance, enemy, position)) = moved else {
            continue;
        };
        let Some(bearing) = bearing_deg(me.position, position) else {
            continue;
        };
        let count = seen_count(ai, world);
        raised.push(EventKind::Report {
            team,
            entity: m,
            enemy,
            position,
            count,
            bearing_deg: bearing,
            distance_m: distance,
            place: the_place(world, position),
            again: Some(Again::Moved),
        });
        said.note(enemy, position, false);
        said.last_tick = Some(tick);
        said.last_count = Some(count);
        said.said_count(m, count);
        return;
    }
    // A count that differs from what the member said last (else from the team's last report):
    // said about the nearest enemy seen.
    for (m, me, ai) in with_numbers(deciding, world, brains) {
        let count = seen_count(ai, world);
        if said.baseline(m) == Some(count) {
            continue;
        }
        let Some((distance, enemy, position)) = nearest(me, ai, world, |_| true) else {
            continue;
        };
        let Some(bearing) = bearing_deg(me.position, position) else {
            continue;
        };
        raised.push(EventKind::Report {
            team,
            entity: m,
            enemy,
            position,
            count,
            bearing_deg: bearing,
            distance_m: distance,
            place: the_place(world, position),
            again: Some(Again::Count),
        });
        said.last_tick = Some(tick);
        said.last_count = Some(count);
        said.said_count(m, count);
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Scale, Zone};

    /// A zone entity in `w`: `shape` with `radius_m` or `size`, at (10, 2, -5), turned
    /// `yaw_deg`, 3 m tall, its sizes times `scale`.
    fn zone(
        w: &mut World,
        shape: ZoneShape,
        radius_m: f64,
        size: [f64; 2],
        yaw_deg: f64,
        scale: f64,
    ) -> Entity {
        let id = w
            .add_entity(EntityDraft {
                name: "Yard".into(),
                position: [10.0, 2.0, -5.0],
                rotation_y_deg: yaw_deg,
                components: vec![Component::Zone(Zone {
                    shape,
                    radius_m,
                    size,
                    height_m: 3.0,
                })],
                ..EntityDraft::default()
            })
            .expect("a draft of a valid zone");
        w.entity_mut(id).expect("just added").scale = Scale {
            x: scale,
            y: scale,
            z: scale,
        };
        w.entity(id).cloned().expect("just added")
    }

    #[test]
    fn a_bearing_is_clockwise_from_north() {
        let o = [0.0, 0.0, 0.0];
        // North is -Z, east is +X.
        let near = |a: Option<f64>, want: f64| {
            assert!(
                a.is_some_and(|a| (a - want).abs() < 1e-9),
                "{a:?} is not {want}"
            );
        };
        near(bearing_deg(o, [0.0, 1.0, -40.0]), 0.0);
        near(bearing_deg(o, [40.0, 1.0, 0.0]), 90.0);
        near(bearing_deg(o, [0.0, 1.0, 40.0]), 180.0);
        near(bearing_deg(o, [-40.0, 1.0, 0.0]), 270.0);
        let diagonal = bearing_deg(o, [40.0, 1.0, -40.0]).unwrap_or(0.0);
        assert!((diagonal - 45.0).abs() < 1e-9, "{diagonal}");
        let off = bearing_deg(o, [4.0, 1.0, -40.0]).unwrap_or(0.0);
        assert!((off - (4.0f64.patan2(40.0) * 180.0 / core::f64::consts::PI)).abs() < 1e-9);
        // The height changes nothing; the same point is north; a NaN is nobody's.
        assert_eq!(bearing_deg(o, [0.0, 90.0, -40.0]), Some(0.0));
        assert_eq!(bearing_deg(o, o), Some(0.0));
        assert_eq!(bearing_deg([f64::NAN, 0.0, 0.0], o), None);
        assert_eq!(bearing_deg(o, [0.0, f64::INFINITY, 0.0]), None);
    }

    #[test]
    fn the_distance_is_horizontal() {
        let d = distance_m([0.0, 0.0, 0.0], [3.0, 90.0, -4.0]).unwrap_or(0.0);
        assert!((d - 5.0).abs() < 1e-9, "{d}");
        assert_eq!(distance_m([f64::NAN, 0.0, 0.0], [0.0; 3]), None);
        assert_eq!(distance_m([0.0; 3], [0.0, 0.0, f64::NAN]), None);
    }

    #[test]
    fn a_direction_is_one_of_eight_points_each_centred_on_its_bearing() {
        assert_eq!(direction(0.0), "north");
        assert_eq!(direction(22.4), "north");
        assert_eq!(direction(337.5), "north");
        assert_eq!(direction(359.9), "north");
        assert_eq!(direction(22.5), "north_east");
        assert_eq!(direction(45.0), "north_east");
        assert_eq!(direction(67.4), "north_east");
        assert_eq!(direction(90.0), "east");
        assert_eq!(direction(135.0), "south_east");
        assert_eq!(direction(180.0), "south");
        assert_eq!(direction(225.0), "south_west");
        assert_eq!(direction(270.0), "west");
        assert_eq!(direction(315.0), "north_west");
        // Beyond a turn it is the same bearing; a bearing that is not finite is north.
        assert_eq!(direction(405.0), "north_east");
        assert_eq!(direction(360.0), "north");
        assert_eq!(direction(-90.0), "west");
        assert_eq!(direction(f64::NAN), "north");
        assert_eq!(direction(f64::INFINITY), "north");
        assert_eq!(direction(f64::NEG_INFINITY), "north");
        assert_eq!(DIRECTIONS.len(), 8);
    }

    #[test]
    fn a_distance_is_said_in_steps_of_ten_metres_and_never_as_nothing() {
        assert_eq!(rounded_distance_m(284.7), 280.0);
        assert_eq!(rounded_distance_m(285.0), 290.0);
        assert_eq!(rounded_distance_m(30.0), 30.0);
        assert_eq!(rounded_distance_m(4.0), DISTANCE_STEP_M);
        assert_eq!(rounded_distance_m(0.0), DISTANCE_STEP_M);
        assert_eq!(rounded_distance_m(-3.0), 0.0);
        assert_eq!(rounded_distance_m(f64::NAN), 0.0);
        assert_eq!(distance_arg(284.7), 280);
        assert_eq!(distance_arg(4.0), 10);
        assert_eq!(distance_arg(0.0), 10);
        assert_eq!(distance_arg(-3.0), 0);
        assert_eq!(distance_arg(f64::NAN), 0);
        assert_eq!(distance_arg(f64::MAX), u64::MAX - u64::MAX % 10);
        assert_eq!(distance_arg(1e300), u64::MAX - u64::MAX % 10);
    }

    #[test]
    fn a_zone_holds_a_point_in_its_footprint_and_between_its_base_and_its_top() {
        let mut w = World::new("zones", 5);
        // A circle of 10 m at (10, 2, -5), 3 m tall.
        let circle = zone(&mut w, ZoneShape::Circle, 10.0, [4.0, 4.0], 0.0, 1.0);
        assert!(holds(&circle, [10.0, 2.0, -5.0]), "its centre, on its base");
        assert!(
            holds(&circle, [19.0, 4.9, -5.0]),
            "near its rim, below its top"
        );
        assert!(!holds(&circle, [21.0, 3.0, -5.0]), "outside its radius");
        assert!(!holds(&circle, [10.0, 5.1, -5.0]), "above its top");
        assert!(!holds(&circle, [10.0, 1.9, -5.0]), "below its base");
        assert!(
            !holds(&circle, [f64::NAN, 3.0, -5.0]),
            "a NaN is in no place"
        );
        // Its sizes take the entity's scale: at half, the radius is 5.
        let half = zone(&mut w, ZoneShape::Circle, 10.0, [4.0, 4.0], 0.0, 0.5);
        assert!(holds(&half, [14.0, 2.0, -5.0]));
        assert!(!holds(&half, [16.0, 2.0, -5.0]));
        // A box of 4 x 8, turned 90 degrees: 8 along x and 4 along z in the world.
        let the_box = zone(&mut w, ZoneShape::Box, 10.0, [4.0, 8.0], 90.0, 1.0);
        assert!(holds(&the_box, [13.9, 2.0, -5.0]));
        assert!(!holds(&the_box, [15.0, 2.0, -5.0]));
        assert!(holds(&the_box, [10.0, 3.0, -6.9]));
        assert!(!holds(&the_box, [10.0, 3.0, -8.0]));
        // Turned 45 degrees, a corner points east: the point on the old rim is outside now.
        let turned = zone(&mut w, ZoneShape::Box, 10.0, [4.0, 8.0], 45.0, 1.0);
        assert!(!holds(&turned, [13.9, 2.0, -5.0]));
        assert!(holds(&turned, [11.4, 2.0, -5.0]));
        // An entity without a zone holds nothing.
        let bare = w
            .add_entity(EntityDraft::default())
            .expect("a draft of an entity");
        let bare = w.entity(bare).cloned().expect("just added");
        assert!(!holds(&bare, [0.0; 3]));
        assert!(area_m2(&bare).is_none());
        // The footprint: the circle's and the box's, scaled.
        assert!((area_m2(&circle).unwrap_or(0.0) - core::f64::consts::PI * 100.0).abs() < 1e-9);
        assert!((area_m2(&the_box).unwrap_or(0.0) - 32.0).abs() < 1e-9);
        assert!((area_m2(&half).unwrap_or(0.0) - core::f64::consts::PI * 25.0).abs() < 1e-9);
    }

    #[test]
    fn the_place_is_the_smallest_named_zone_that_holds_the_point() {
        let mut w = World::new("places", 3);
        let add = |w: &mut World, name: &str, radius_m: f64, at: [f64; 3]| {
            w.add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![Component::Zone(Zone {
                    shape: ZoneShape::Circle,
                    radius_m,
                    ..Zone::default()
                })],
                ..EntityDraft::default()
            })
            .expect("a zone")
        };
        let range = add(&mut w, "Range", 200.0, [0.0, 0.0, 0.0]);
        let yard = add(&mut w, "Yard", 10.0, [0.0, 0.0, -30.0]);
        let ring = add(&mut w, "", 5.0, [0.0, 0.0, -30.0]);
        let porch = add(&mut w, "Porch", 3.0, [0.0, 0.0, -29.0]);
        let far = add(&mut w, "Far", 3.0, [0.0, 0.0, 500.0]);
        assert_eq!(
            the_place(&w, [0.3, 1.2, -29.5]),
            Some(porch),
            "the porch, not the yard or the range"
        );
        assert_eq!(
            the_place(&w, [0.0, 1.2, -35.0]),
            Some(yard),
            "the yard, not the range"
        );
        assert_eq!(
            the_place(&w, [0.0, 1.2, -80.0]),
            Some(range),
            "the range alone"
        );
        assert_eq!(the_place(&w, [0.0, 1.2, -300.0]), None, "in the open");
        assert_eq!(the_place(&w, [0.0, 1.2, 502.0]), Some(far));
        // Two zones of one size: the lower id.
        let twin = add(&mut w, "Twin", 3.0, [0.0, 0.0, -29.0]);
        assert!(twin > porch);
        assert_eq!(the_place(&w, [0.0, 1.2, -29.0]), Some(porch));
        // A zone that is gone from the world is skipped.
        let mut gone = w.clone();
        gone.remove_entity(porch);
        assert_eq!(the_place(&gone, [0.0, 1.2, -29.0]), Some(twin));
        let _ = ring;
    }

    #[test]
    fn a_report_said_again_is_in_no_state_hash() {
        use crate::Sim;
        use gamecraft_world::{
            Behaviour, BehaviourMode, Character, Component, EntityDraft, Health, Tags, Terrain,
            TerrainSource,
        };

        /// A lone red guard with the numbers at the origin, facing north, that sees 300 m,
        /// and a blue character 30 m north.
        fn meeting() -> (World, EntityId, EntityId) {
            let mut w = World::new("reports", 23);
            w.terrain = Some(Terrain {
                size_m: 1024.0,
                cell_m: 4.0,
                source: TerrainSource::Flat { height_m: 0.0 },
                ..Terrain::default()
            });
            w.environment.time_of_day_h = 12.0;
            w.environment.wind_speed_mps = 0.0;
            let red = w
                .add_entity(EntityDraft {
                    name: "red".into(),
                    position: [0.0; 3],
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Health(Health::default()),
                        Component::Tags(Tags {
                            tags: vec!["team:red".into()],
                        }),
                        Component::Behaviour(Behaviour {
                            mode: BehaviourMode::Guard,
                            team: "red".into(),
                            reaction_s: 0.0,
                            search_s: 0.0,
                            view_range_m: 300.0,
                            engage_range_m: 200.0,
                            spot_time_s: 0.0,
                            precision: 0.5,
                            ..Behaviour::default()
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
            let blue = w
                .add_entity(EntityDraft {
                    name: "blue".into(),
                    position: [0.0, 0.0, -30.0],
                    rotation_y_deg: 180.0,
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Health(Health::default()),
                        Component::Tags(Tags {
                            tags: vec!["team:blue".into()],
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
            (w, red, blue)
        }

        /// Puts `entity` at `at` in the running world, between two ticks.
        fn move_to(sim: &mut Sim, entity: EntityId, at: [f64; 3]) {
            let mut world = sim.world().clone();
            world.entity_mut(entity).unwrap().position = at;
            sim.replace_world(world).unwrap();
        }

        /// The health of `entity` of the running world to `current`, between two ticks.
        fn hurt(sim: &mut Sim, entity: EntityId, current: f64) {
            let mut world = sim.world().clone();
            let e = world.entity_mut(entity).unwrap();
            let Component::Health(h) = e
                .components
                .iter_mut()
                .find(|c| matches!(c, Component::Health(_)))
                .unwrap()
            else {
                panic!("no health on {entity}");
            };
            h.current = current;
            sim.replace_world(world).unwrap();
        }

        // The same document, stepped twice the same: once as it is, with the repeats said,
        // and once hushed (the clock of every contact set to now after each tick, so no
        // repeat is ever due). What is said of a contact is a report of the state, so the two
        // must hash the same at every tick, move, count and down alike.
        let (w, _red, blue) = meeting();
        let mut said = Sim::new(w).unwrap();
        let (w, _red, blue_hushed) = meeting();
        let mut hushed = Sim::new(w).unwrap();
        assert_eq!(blue, blue_hushed);
        let mut repeats = Vec::new();
        for tick in 1..=1500u64 {
            match tick {
                600 => {
                    // 57 m from where it was reported: a move, by the defaults.
                    move_to(&mut said, blue, [34.0, 0.0, -76.0]);
                    move_to(&mut hushed, blue, [34.0, 0.0, -76.0]);
                }
                1000 => {
                    hurt(&mut said, blue, 0.0);
                    hurt(&mut hushed, blue, 0.0);
                }
                _ => {}
            }
            said.step(1);
            hushed.step(1);
            hushed.contacts.hush(tick);
            repeats.extend(
                said.take_events()
                    .into_iter()
                    .filter_map(|e| match e.kind {
                        EventKind::Report { again, .. } => Some((e.tick, again)),
                        _ => None,
                    })
                    .filter(|(_, again)| again.is_some()),
            );
            let hushed_repeats = hushed
                .take_events()
                .into_iter()
                .filter_map(|e| match e.kind {
                    EventKind::Report { again, .. } => Some(again),
                    _ => None,
                })
                .filter(Option::is_some)
                .count();
            assert_eq!(
                hushed_repeats, 0,
                "hushed, nothing is said again at tick {tick}"
            );
            assert_eq!(said.state_hash(), hushed.state_hash(), "tick {tick}");
        }
        let kinds: Vec<Option<Again>> = repeats.iter().map(|(_, again)| *again).collect();
        assert!(
            kinds.contains(&Some(Again::Moved)) && kinds.contains(&Some(Again::Down)),
            "the run said a move and a down: {repeats:?}"
        );
    }
    #[test]
    fn the_reported_of_a_contact_are_capped_and_a_repeat_waits_for_the_clock() {
        let mut said = Said::default();
        for i in 1..=REPORTED_MAX as u64 {
            said.note(EntityId(i), [i as f64, 0.0, 0.0], false);
        }
        assert_eq!(said.reported.len(), REPORTED_MAX);
        assert!(said.reported.contains_key(&EntityId(1)));
        said.note(EntityId(1), [1.0, 0.0, 0.0], false);
        assert_eq!(
            said.reported.len(),
            REPORTED_MAX,
            "one already there is nothing new"
        );
        assert_eq!(
            said.reported.get(&EntityId(1)).map(|of| of.at),
            Some([1.0, 0.0, 0.0]),
            "and where it was reported last is kept"
        );
        said.note(EntityId(REPORTED_MAX as u64 + 1), [0.0; 3], false);
        assert_eq!(said.reported.len(), REPORTED_MAX, "the lowest id went");
        assert!(!said.reported.contains_key(&EntityId(1)));
        assert!(
            said.reported
                .contains_key(&EntityId(REPORTED_MAX as u64 + 1))
        );
        // A note makes an enemy one not reported down; a down is kept until it is reported
        // again somewhere else.
        // A body first reported is down from the start: nothing more is said of it.
        said.note(EntityId(3), [3.0, 0.0, 0.0], true);
        assert!(said.reported.get(&EntityId(3)).unwrap().down);
        said.note(EntityId(3), [3.0, 0.0, 0.0], false);
        assert!(!said.reported.get(&EntityId(3)).unwrap().down);
        // The clock: nothing is due before the first report; then `every_ticks` after the
        // last one, counted from the tick of the team's last report.
        assert!(!said.due(10_000, 300), "no report yet: the first is news");
        said.last_tick = Some(100);
        assert!(!said.due(399, 300));
        assert!(said.due(400, 300));
        assert!(said.due(1_000_000, 300));
        assert!(!said.due(400, 301));
        assert_eq!(every_ticks_of(5.0), 300);
        assert_eq!(every_ticks_of(2.0), 120);
        assert_eq!(every_ticks_of(0.1), 6);
        assert_eq!(every_ticks_of(0.0), 1, "a tenth of nothing is one tick");
        assert_eq!(every_ticks_of(f64::NAN), 1);
        assert_eq!(every_ticks_of(f64::INFINITY), 1);
        assert_eq!(every_ticks_of(1e300), (u64::MAX as f64) as u64);
    }
}
