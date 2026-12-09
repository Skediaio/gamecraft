//! The marks a round leaves where it hits or goes through something (`docs/design/ballistics.md`,
//! *Impact marks*): a hole and a puff of dust at the entry, and at the exit where it went
//! through, and a scuff where it glanced off (*As built: a scuff where a round glanced off*). A
//! picture-only effect: the simulation and its state hash do not change, and
//! nothing of it is written to the world document. The ring is derived from the `hit`,
//! `penetrate` and `ricochet` events of the steps, as a picture needs them (where, which way the surface
//! faces, what it is made of, how wide the round is, in which tick); a host draws them with
//! an age worked out from the simulation's tick, never from a clock of its own, so the same
//! tick gives the same picture.
//!
//! Left out: marks on characters (a wound is another topic; a body is not a material) and on
//! rigid bodies (they move, and a mark would stay behind in the air), and a skip off water (its
//! surface keeps no mark; the `splash` is what shows). A mark whose point or normal is not
//! finite, or whose normal has no direction, is dropped, and so is a scuff whose path has no
//! direction along its surface.

use std::collections::VecDeque;

use gamecraft_sim::{DT, EventKind};
use gamecraft_world::EntityId;

/// Most marks kept: the oldest is dropped for a new one beyond this. A thousand-shot firefight
/// leaves the last 256 holes; each is an instance, so the cost is bounded.
pub const MARKS_MAX: usize = 256;
/// The diameter, millimetres, of a round whose launcher names none (or one the simulation
/// has already forgotten: it hit in the tick it was fired): a rifle round of 7.62 mm.
pub const DEFAULT_CALIBRE_MM: f64 = 7.62;
/// The calibre of a mark is held within these bounds, millimetres: a hostile number does not
/// draw a hole as big as a house.
pub const CALIBRE_RANGE_MM: (f64, f64) = (1.0, 120.0);

/// Where one round entered (or came out of) a surface.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactMark {
    /// The tick of the hit.
    pub tick: u64,
    /// Where, world metres.
    pub point: [f64; 3],
    /// The unit normal of the surface at the point, pointing to the side the mark shows on.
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
}

impl ImpactMark {
    /// Whether this is a scuff (a round glanced off) and not a hole.
    pub fn is_scuff(&self) -> bool {
        self.along.is_some()
    }

    /// Seconds since the hit at simulation tick `now`; 0 for a mark of a later tick.
    pub fn age_s(&self, now: u64) -> f64 {
        now.saturating_sub(self.tick) as f64 * DT
    }
}

/// The recent marks, oldest first, at most [`MARKS_MAX`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkRing {
    marks: VecDeque<ImpactMark>,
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
    /// skip off water, which names no material, leaves none). `calibre_mm` is the round's diameter when it is known; `solid` says
    /// whether a target is a surface that stays where it is (not a character, not a rigid
    /// body); the ground (no target) always is. Any other event leaves nothing.
    pub fn note(
        &mut self,
        tick: u64,
        event: &EventKind,
        calibre_mm: Option<f64>,
        solid: impl Fn(EntityId) -> bool,
    ) {
        match event {
            EventKind::Hit {
                target,
                point,
                normal,
                material,
                zone,
                ..
            } => {
                if zone.is_some() || target.is_some_and(|t| !solid(t)) {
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
                if target.is_some_and(|t| !solid(t)) {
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
                });
            }
            EventKind::Penetrate {
                target,
                point,
                exit,
                normal,
                material,
                zone,
                ..
            } => {
                if zone.is_some() || !solid(*target) {
                    return;
                }
                for (point, normal, is_exit) in
                    [(*point, *normal, false), (*exit, normal.map(|c| -c), true)]
                {
                    self.push(ImpactMark {
                        tick,
                        point,
                        normal,
                        material: material.clone(),
                        calibre_mm: calibre(calibre_mm),
                        exit: is_exit,
                        along: None,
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

    fn all(_: EntityId) -> bool {
        true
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
            all,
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
        // The ground counts as a hit's does.
        ring.note(
            10,
            &glance(None, [0.0, 1.0, 0.0], Some("earth"), [0.0, 0.2, -1.0]),
            None,
            all,
        );
        let ground = ring.marks().last().unwrap();
        assert_eq!(ground.along, Some([0.0, 0.0, -1.0]));
        assert_eq!(ground.calibre_mm, DEFAULT_CALIBRE_MM);
    }

    #[test]
    fn a_hit_and_a_penetration_leave_holes_not_scuffs() {
        let mut ring = MarkRing::default();
        ring.note(1, &hit(Some(3), [1.0; 3], [0.0, 1.0, 0.0], None), None, all);
        ring.note(2, &through(5, [0.0, 0.0, 1.0], None), None, all);
        assert_eq!(ring.len(), 3);
        assert!(ring.marks().all(|m| !m.is_scuff()), "{ring:?}");
    }

    #[test]
    fn water_bodies_and_paths_with_no_direction_leave_no_scuff() {
        let mut ring = MarkRing::default();
        let none = |_: EntityId| false;
        let up = [0.0, 1.0, 0.0];
        // A skip off water names no material.
        ring.note(1, &glance(Some(4), up, None, [0.0, 0.1, -1.0]), None, all);
        // A plate on a character, a rigid body: not a surface that stays.
        ring.note(
            1,
            &glance(Some(4), up, Some("steel"), [0.0, 0.1, -1.0]),
            None,
            none,
        );
        // A path straight along the normal has no direction in the surface; hostile numbers.
        for direction in [
            [0.0, 1.0, 0.0],
            [0.0; 3],
            [f64::NAN, 0.0, 1.0],
            [f64::INFINITY, 0.0, 0.0],
        ] {
            ring.note(1, &glance(None, up, Some("steel"), direction), None, all);
        }
        ring.note(
            1,
            &glance(None, [0.0; 3], Some("steel"), [1.0, 0.0, 0.0]),
            None,
            all,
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
                    all,
                );
            } else {
                ring.note(tick, &hit(None, [0.0; 3], up, None), None, all);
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
        ring.note(7, &through(5, [0.0, 0.0, 2.0], None), Some(5.7), all);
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
            all,
        );
        ring.note(
            2,
            &hit(None, [2.0, 0.0, 1.0], [0.0, 1.0, 0.0], None),
            None,
            all,
        );
        assert_eq!(ring.len(), 2);
        assert_eq!(
            ring.marks().next().map(|m| m.calibre_mm),
            Some(DEFAULT_CALIBRE_MM)
        );
    }

    #[test]
    fn characters_and_moving_things_leave_nothing() {
        let mut ring = MarkRing::default();
        let none = |_: EntityId| false;
        ring.note(
            1,
            &hit(Some(3), [1.0; 3], [0.0, 1.0, 0.0], None),
            None,
            none,
        );
        ring.note(1, &through(3, [0.0, 0.0, 1.0], None), None, none);
        // A zone of a body, even when the host called its entity solid.
        ring.note(
            1,
            &hit(Some(3), [1.0; 3], [0.0, 1.0, 0.0], Some("head")),
            None,
            all,
        );
        ring.note(1, &through(3, [0.0, 0.0, 1.0], Some("thorax")), None, all);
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
            ring.note(1, &hit(None, point, normal, None), Some(5.0), all);
        }
        ring.note(1, &through(3, [0.0; 3], None), None, all);
        assert!(ring.is_empty());
        ring.note(
            1,
            &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None),
            Some(f64::NAN),
            all,
        );
        ring.note(
            1,
            &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None),
            Some(1e9),
            all,
        );
        ring.note(
            1,
            &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None),
            Some(-3.0),
            all,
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
            ring.note(tick, &hit(None, [0.0; 3], [0.0, 1.0, 0.0], None), None, all);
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
        };
        assert_eq!(mark.age_s(60), 0.0);
        assert!((mark.age_s(90) - 0.5).abs() < 1e-12);
        assert_eq!(mark.age_s(10), 0.0, "a mark of a later tick is brand new");
    }
}
