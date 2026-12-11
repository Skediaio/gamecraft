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
//! A contact that is lost arms the reports again, as it does `contact`: the enemies reported
//! are kept beside the contact's report in [`crate::teams`], at most [`REPORTED_MAX`] of
//! them. A told knowledge alone never reports: `seen` is set by perception only, so the
//! reporter is an eye-witness.

use std::collections::BTreeMap;

use gamecraft_math::{Portable, rad_to_deg, wrap_deg};
use gamecraft_world::{Entity, EntityId, World, ZoneShape};

use crate::ai::REACT_KNOWLEDGE;
use crate::behaviour::Brain;
use crate::events::EventKind;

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

/// Notes in `reported` that `enemy` was reported in the contact: at most [`REPORTED_MAX`] are
/// kept; beyond it the lowest id is forgotten first, and may be reported again.
pub fn note_reported(reported: &mut std::collections::BTreeSet<EntityId>, enemy: EntityId) {
    if reported.len() >= REPORTED_MAX && !reported.contains(&enemy) {
        let lowest = reported.iter().next().copied();
        if let Some(lowest) = lowest {
            reported.remove(&lowest);
        }
    }
    reported.insert(enemy);
}

/// Says the reports of one contact ([`crate::teams`], the module docs): for every member
/// that decides, in id order, the enemies it **sees by its own eyes** and **has noticed**
/// (knowledge at [`REACT_KNOWLEDGE`]) that are not in `reported` yet; when there are, it
/// says one `report` about the nearest of them (the lowest id on a tie), with how many
/// enemies it sees in all, and they are all noted as reported: each enemy is reported once
/// a contact, and a member says at most one report a tick. A member without the AI numbers
/// says nothing (`Brain::ai`), and so does one whose own place or the enemy's is not a
/// finite number (there is no distance or bearing to say). A member that is only told of an
/// enemy does not see it (`seen` is perception's), so it never reports.
pub(crate) fn raise(
    team: Option<EntityId>,
    deciding: &[EntityId],
    world: &World,
    brains: &BTreeMap<EntityId, Brain>,
    reported: &mut std::collections::BTreeSet<EntityId>,
    raised: &mut Vec<EventKind>,
) {
    for &m in deciding {
        let Some(ai) = brains.get(&m).and_then(|b| b.ai.as_ref()) else {
            continue;
        };
        let Some(me) = world.entity(m) else {
            continue;
        };
        // (distance, enemy, where it sees it): the nearest first, the lowest id on a tie.
        let mut first_of: Vec<(f64, EntityId, [f64; 3])> = ai
            .knowledge
            .iter()
            .filter(|(enemy, k)| {
                k.seen && k.knowledge >= REACT_KNOWLEDGE && !reported.contains(enemy)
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
        let count = ai
            .knowledge
            .values()
            .filter(|k| k.seen)
            .count()
            .min(u32::MAX as usize) as u32;
        raised.push(EventKind::Report {
            team,
            entity: m,
            enemy,
            position,
            count,
            bearing_deg: bearing,
            distance_m: distance,
            place: the_place(world, position),
        });
        for (_, enemy, _) in first_of {
            note_reported(reported, enemy);
        }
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
    fn the_reported_of_a_contact_are_capped() {
        let mut reported = std::collections::BTreeSet::new();
        for i in 1..=REPORTED_MAX as u64 {
            note_reported(&mut reported, EntityId(i));
        }
        assert_eq!(reported.len(), REPORTED_MAX);
        assert!(reported.contains(&EntityId(1)));
        note_reported(&mut reported, EntityId(1));
        assert_eq!(
            reported.len(),
            REPORTED_MAX,
            "one already there is nothing new"
        );
        note_reported(&mut reported, EntityId(REPORTED_MAX as u64 + 1));
        assert_eq!(reported.len(), REPORTED_MAX, "the lowest id went");
        assert!(!reported.contains(&EntityId(1)));
        assert!(reported.contains(&EntityId(REPORTED_MAX as u64 + 1)));
    }
}
