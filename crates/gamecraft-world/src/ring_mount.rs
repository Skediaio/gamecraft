//! A ring mount (`docs/design/physics.md`, *A ring mount*): the weapon a gunner traverses
//! and fires from a seat of a vehicle. It is data of the seat it belongs to
//! ([`crate::Seat::mount`]): the nodes of the vehicle's model that turn (the ring and the
//! cradle on it), where the cradle's axis and the muzzle are in the entity's own frame, the
//! launcher it fires (a launcher as every other is, [`crate::Launcher`]), the limits it moves
//! within and how fast. What the simulation keeps of it (the bearing and the elevation it is
//! at, where it is going, its magazine) is [`gamecraft_sim`]'s; the geometry here is what
//! both the simulation and the picture read, so the muzzle the round leaves is the muzzle the
//! picture draws.

use crate::WorldError;
use crate::combat::Launcher;
use crate::error::Ctx;
use crate::limits::{
    MAX_COORDINATE_M, MOUNT_ELEVATION_DEG, MOUNT_ELEVATION_MAX_DEFAULT_DEG,
    MOUNT_ELEVATION_MIN_DEFAULT_DEG, MOUNT_ELEVATION_RATE_DEFAULT_DEG_S, MOUNT_RATE_MAX_DEG_S,
    MOUNT_SECTOR_DEG, MOUNT_TRAVERSE_RATE_DEFAULT_DEG_S,
};
use gamecraft_math::{Orientation, Portable, rad_to_deg, wrap_deg, wrap_deg_signed, yaw_of};
use serde::{Deserialize, Serialize};

/// A ring mount: a weapon on a ring a gunner traverses and a cradle that raises and lowers
/// it, on a seat of a vehicle (`docs/design/physics.md`, *A ring mount*).
///
/// The ring turns about the vehicle's own +y through its `ring_axis` (left out: through the
/// `trunnion`); the cradle turns about the ring's own +x through the `trunnion`, which the ring
/// carries round with it. The `bearing` is the ring's turn in the entity's own frame
/// (0: the weapon points the vehicle's way, -z; positive to the left, as a yaw) and the
/// `elevation` the cradle's, up from level. `muzzle` is where a round leaves at a bearing of
/// 0 and an elevation of 0, in the entity's own frame as the model rests; it turns with the
/// cradle. The bore is the cradle's forward.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RingMount {
    /// The name of the ring's node in the vehicle's model: the part that turns with the
    /// bearing about the ring's axis ([`Self::axis`]), with the triangles of every node under
    /// it that no other part moves; its origin in the file may be anywhere. Required.
    pub ring: String,
    /// The name of the cradle's node in the vehicle's model: the part that turns with the
    /// elevation about the `trunnion`, the weapon among its nodes; its origin in the file may be
    /// anywhere. Required.
    pub cradle: String,
    /// The cradle's pivot: the cradle turns about the ring's +x through it, in the entity's
    /// own frame (metres from its base along its own axes), and the ring turns about the
    /// vehicle's +y through it too unless `ring_axis` says where the ring's own axis is.
    /// Required.
    pub trunnion: [f64; 3],
    /// Where a round leaves the weapon at a bearing of 0 and an elevation of 0, in the
    /// entity's own frame: the muzzle node of the cradle as the model rests. Required.
    pub muzzle: [f64; 3],
    /// A point on the axis the ring turns about, in the entity's own frame (since
    /// 2026-12-22): the ring turns about the vehicle's +y through it, and only its x and z
    /// count. The centre of a roof hatch's ring, the origin of the `ring` node where the file
    /// puts it there, when the weapon stands on a pintle ahead of it. Left out: the
    /// `trunnion`, a weapon on the ring's own axis. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring_axis: Option<[f64; 3]>,
    /// What it fires, a launcher as every other is (`docs/design/ballistics.md`): its rate,
    /// its magazine, its reloads, its zero, its rounds. Its `recoil`, `rest`, `parts`,
    /// `ejects` and `drops` are not read for a mount: the cradle takes the kick, and nothing is
    /// thrown.
    /// Required.
    pub launcher: Launcher,
    /// The sector the ring moves in, degrees `[from, to]` in the entity's own frame: `to`
    /// greater than `from`, both -360 to 360 and at most a turn apart (the front arc of a
    /// roof ring is [-120, 120], the rear arc [100, 260]). Left out or null: the ring goes
    /// round. The mount's rest, bearing 0, is where the model points; a sector that does not
    /// hold it has the mount swing to the end nearest its rest when its gunner first sits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traverse: Option<[f64; 2]>,
    /// How far the cradle lowers and raises the weapon, degrees up from level `[min, max]`,
    /// each -89 to 89 and `min` at most `max`. Left out: [-10, 60]. Written only when not
    /// the default.
    #[serde(
        default = "default_elevation",
        skip_serializing_if = "is_default_elevation"
    )]
    pub elevation: [f64; 2],
    /// How fast the ring turns, degrees per second. Above 0 to [`MOUNT_RATE_MAX_DEG_S`].
    /// Left out: 30 (a ring turned by hand). Written only when not the default.
    #[serde(
        default = "default_traverse_rate",
        skip_serializing_if = "is_default_traverse_rate"
    )]
    pub traverse_deg_s: f64,
    /// How fast the cradle raises and lowers the weapon, degrees per second. Above 0 to
    /// [`MOUNT_RATE_MAX_DEG_S`]. Left out: 20. Written only when not the default.
    #[serde(
        default = "default_elevation_rate",
        skip_serializing_if = "is_default_elevation_rate"
    )]
    pub elevation_deg_s: f64,
}

/// The limits of a mount's movement, as a sentence names them: the sector the bearing is
/// kept within (left out: the whole circle) and the elevation's ends.
impl RingMount {
    /// The orientation of the cradle in the entity's own frame: turned by the `bearing_deg`
    /// about +y, then raised by the `elevation_deg` about its own +x.
    pub fn orientation(bearing_deg: f64, elevation_deg: f64) -> Orientation {
        Orientation {
            yaw_deg: bearing_deg,
            pitch_deg: elevation_deg,
            roll_deg: 0.0,
        }
    }

    /// The bore's unit direction at `bearing_deg` and `elevation_deg`: the cradle's forward
    /// (-z of the entity at rest), in the entity's own frame.
    pub fn bore_at(&self, bearing_deg: f64, elevation_deg: f64) -> [f64; 3] {
        Self::orientation(bearing_deg, elevation_deg).turn([0.0, 0.0, -1.0])
    }

    /// Where a round leaves at `bearing_deg` and `elevation_deg`: the `muzzle` raised with
    /// the cradle about the `trunnion`, then carried with the ring about its axis, in the
    /// entity's own frame.
    pub fn muzzle_at(&self, bearing_deg: f64, elevation_deg: f64) -> [f64; 3] {
        self.carried(bearing_deg, elevation_deg, self.muzzle)
    }

    /// Where a point that hangs under the cradle is at `bearing_deg` and `elevation_deg`: the
    /// `point` of the entity's own frame as the model rests, raised with the cradle about the
    /// `trunnion`, then carried with the ring about its axis, as [`Self::muzzle_at`] carries
    /// the muzzle (the same products in the same order). What the picture draws under the
    /// `cradle` node is there, and so is a zone that hangs under it
    /// ([`crate::VehicleZone::on`]). A point under the ring alone is [`Self::on_ring`].
    pub fn carried(&self, bearing_deg: f64, elevation_deg: f64, point: [f64; 3]) -> [f64; 3] {
        let [tx, ty, tz] = self.trunnion;
        let ahead = [point[0] - tx, point[1] - ty, point[2] - tz];
        if self.ring_axis.is_none() {
            // The ring's axis through the trunnion: one turn, bit for bit as before
            // `ring_axis` was read, so a world without it keeps its hashes.
            let [x, y, z] = Self::orientation(bearing_deg, elevation_deg).turn(ahead);
            return [tx + x, ty + y, tz + z];
        }
        let [x, y, z] = Self::orientation(0.0, elevation_deg).turn(ahead);
        self.on_ring(bearing_deg, [tx + x, ty + y, tz + z])
    }

    /// A point on the axis the ring turns about: the `ring_axis`, else the `trunnion`.
    pub fn axis(&self) -> [f64; 3] {
        self.ring_axis.unwrap_or(self.trunnion)
    }

    /// Where `point`, a point the ring carries given as the model rests (the entity's own
    /// frame), is at `bearing_deg`: turned about the vehicle's +y through the ring's axis.
    pub fn on_ring(&self, bearing_deg: f64, point: [f64; 3]) -> [f64; 3] {
        let [ax, _, az] = self.axis();
        let turned =
            Self::orientation(bearing_deg, 0.0).turn([point[0] - ax, point[1], point[2] - az]);
        [ax + turned[0], turned[1], az + turned[2]]
    }

    /// The bearing (degrees, -180 to 180) and the elevation (degrees, -90 to 90) whose bore
    /// is the unit direction `local` in the entity's own frame; `None` when `local` is not
    /// finite or has no horizontal part (straight up or down: no bearing points there).
    pub fn angles_towards(local: [f64; 3]) -> Option<(f64, f64)> {
        if !local.iter().all(|c| c.is_finite()) {
            return None;
        }
        let bearing = yaw_of(local[0], local[2])?;
        let elevation = rad_to_deg(local[1].patan2(local[0].phypot(local[2])));
        Some((wrap_deg_signed(bearing), elevation))
    }

    /// The ends of the sector the ring moves in, as the document gives them; a ring that
    /// goes round has (-180, 180).
    pub fn traverse_limits(&self) -> (f64, f64) {
        match self.traverse {
            Some([from, to]) => (from, to),
            None => (-180.0, 180.0),
        }
    }

    /// The lowest and the highest elevation the cradle reaches.
    pub fn elevation_limits(&self) -> (f64, f64) {
        (self.elevation[0], self.elevation[1])
    }

    /// Where `bearing_deg` lies in the sector `[from, to]` the ring moves in: its distance
    /// from `from`, 0 to the sector's width; a bearing outside it is at the end nearest it.
    /// A ring that goes round has no sector: 0.
    fn offset_in_sector(&self, bearing_deg: f64) -> f64 {
        let Some([from, to]) = self.traverse else {
            return 0.0;
        };
        let width = to - from;
        let mut d = wrap_deg(bearing_deg - from);
        if d > width {
            d = if d - width < 360.0 - d { width } else { 0.0 };
        }
        d
    }

    /// The bearing a ring that goes round is at after one step of at most `step_deg` towards
    /// `target_deg`, the shortest way round.
    fn traverse_free(bearing_deg: f64, target_deg: f64, step_deg: f64) -> f64 {
        let delta = wrap_deg_signed(target_deg - bearing_deg);
        wrap_deg_signed(bearing_deg + delta.clamp(-step_deg, step_deg))
    }

    /// The bearing the ring is at after one tick: from `bearing_deg` towards `target_deg` by
    /// at most `step_deg` (its rate over the tick): the shortest way round for a ring that
    /// goes round; within a sector along the sector's own arc, whatever its width; and a ring
    /// that stands outside its sector (its rest, in one that does not hold it) swings along
    /// the circle to the end of the sector nearest it. The target is first brought into the
    /// sector.
    pub fn step_bearing(&self, bearing_deg: f64, target_deg: f64, step_deg: f64) -> f64 {
        if !bearing_deg.is_finite() || !target_deg.is_finite() || !step_deg.is_finite() {
            return 0.0;
        }
        let step = step_deg.max(0.0);
        let Some([from, to]) = self.traverse else {
            return Self::traverse_free(bearing_deg, target_deg, step);
        };
        let width = to - from;
        // The bearing as a turn from the sector's start, 0 to a full turn: inside from 0 to
        // the sector's width. Outside it, the nearest end is the start, a full turn round,
        // or the end, whichever is closer; a tie goes to the start, as in
        // [`Self::offset_in_sector`].
        let turn = wrap_deg(bearing_deg - from);
        let goal = if turn <= width {
            self.offset_in_sector(target_deg)
        } else if turn - width < 360.0 - turn {
            width
        } else {
            360.0
        };
        wrap_deg_signed(from + turn + (goal - turn).clamp(-step, step))
    }

    /// The elevation the cradle is at after one tick: from `elevation_deg` towards
    /// `target_deg` by at most `step_deg`, and never outside its limits.
    pub fn step_elevation(&self, elevation_deg: f64, target_deg: f64, step_deg: f64) -> f64 {
        if !elevation_deg.is_finite() || !target_deg.is_finite() || !step_deg.is_finite() {
            return 0.0;
        }
        let (low, high) = self.elevation_limits();
        let here = elevation_deg.clamp(low, high);
        let step = step_deg.max(0.0);
        (here + (target_deg.clamp(low, high) - here).clamp(-step, step)).clamp(low, high)
    }

    /// Whether a bearing is within the sector the ring moves in, and an elevation within
    /// its limits.
    pub fn may_aim_at(&self, bearing_deg: f64, elevation_deg: f64) -> (bool, bool) {
        if !bearing_deg.is_finite() || !elevation_deg.is_finite() {
            return (false, false);
        }
        let Some([from, to]) = self.traverse else {
            let (low, high) = self.elevation_limits();
            return (true, elevation_deg >= low && elevation_deg <= high);
        };
        let d = wrap_deg(bearing_deg - from);
        let (low, high) = self.elevation_limits();
        (
            d <= to - from,
            elevation_deg >= low && elevation_deg <= high,
        )
    }

    /// The bearing within the mount's sector nearest to `bearing_deg`: itself where it may
    /// go, else an end of the sector.
    pub fn bearing_within(&self, bearing_deg: f64) -> f64 {
        let Some([from, _to]) = self.traverse else {
            return wrap_deg_signed(bearing_deg);
        };
        wrap_deg_signed(from + self.offset_in_sector(bearing_deg))
    }

    /// The nearest bearing inside the sector to `bearing_deg` that is outside it: the end
    /// of the sector it is closest to, as a sentence names it.
    pub fn nearest_bearing_end(&self, bearing_deg: f64) -> f64 {
        let (from, to) = self.traverse_limits();
        let d = wrap_deg(bearing_deg - from);
        let width = to - from;
        if d > width && d - width < 360.0 - d {
            to
        } else {
            from
        }
    }

    /// Its own fields, each within its range, named as the mount of the `index`th seat of
    /// the vehicle `ctx` names.
    pub(crate) fn validate(&self, ctx: Ctx, index: usize) -> Result<(), WorldError> {
        let at = |field: &str| format!("vehicle.seats[{index}].mount.{field}");
        for (field, name) in [("ring", &self.ring), ("cradle", &self.cradle)] {
            ctx.id(at(field), name)?;
            if name.chars().any(char::is_control) {
                return Err(ctx.invalid(
                    at(field),
                    "a control character",
                    "it must be the name of a node of the vehicle's model, such as \"ring\"",
                ));
            }
        }
        if self.ring == self.cradle {
            return Err(ctx.invalid(
                at("cradle"),
                &self.cradle,
                format!(
                    "it must be another node than `ring` ({}): the cradle hangs on the ring and \
                     turns with the elevation while the ring turns with the bearing",
                    self.ring
                ),
            ));
        }
        let axis = self.ring_axis.unwrap_or(self.trunnion);
        for (field, point) in [
            ("trunnion", &self.trunnion),
            ("muzzle", &self.muzzle),
            ("ring_axis", &axis),
        ] {
            for (axis, &v) in point.iter().enumerate() {
                ctx.range(
                    || at(&format!("{field}[{axis}]")),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        let length = (self.muzzle[0] - self.trunnion[0])
            .phypot(self.muzzle[1] - self.trunnion[1])
            .phypot(self.muzzle[2] - self.trunnion[2]);
        if !(length.is_finite() && length > 0.0) {
            return Err(ctx.invalid(
                at("muzzle"),
                format!(
                    "[{}, {}, {}]",
                    self.muzzle[0], self.muzzle[1], self.muzzle[2]
                ),
                format!(
                    "it must be another point than `trunnion` [{}, {}, {}]: a weapon's muzzle is \
                     ahead of its cradle's axis; give at least 0.05 metres between them",
                    self.trunnion[0], self.trunnion[1], self.trunnion[2]
                ),
            ));
        }
        if let Some([from, to]) = self.traverse {
            ctx.range(
                at("traverse[0]"),
                from,
                -MOUNT_SECTOR_DEG,
                MOUNT_SECTOR_DEG,
                " degrees",
            )?;
            ctx.range(
                at("traverse[1]"),
                to,
                -MOUNT_SECTOR_DEG,
                MOUNT_SECTOR_DEG,
                " degrees",
            )?;
            if to <= from {
                return Err(ctx.invalid(
                    at("traverse[1]"),
                    to,
                    format!(
                        "it must be greater than traverse[0] ({from}): the sector runs from its \
                         first end to its second; such as [-120, 120] for the front or [100, \
                         260] for the rear"
                    ),
                ));
            }
            if to - from > MOUNT_SECTOR_DEG {
                return Err(ctx.invalid(
                    at("traverse"),
                    format!("[{from}, {to}]"),
                    format!(
                        "the sector must be at most a turn wide ({MOUNT_SECTOR_DEG} degrees); a \
                         ring that goes round has no `traverse`"
                    ),
                ));
            }
        }
        let [low, high] = self.elevation;
        ctx.range(
            at("elevation[0]"),
            low,
            -MOUNT_ELEVATION_DEG,
            MOUNT_ELEVATION_DEG,
            " degrees",
        )?;
        ctx.range(
            at("elevation[1]"),
            high,
            -MOUNT_ELEVATION_DEG,
            MOUNT_ELEVATION_DEG,
            " degrees",
        )?;
        if low > high {
            return Err(ctx.invalid(
                at("elevation[1]"),
                high,
                format!(
                    "it must be at least elevation[0] ({low}): the cradle lowers to the first and \
                     raises to the second; such as [-10, 60]"
                ),
            ));
        }
        for (field, rate, unit) in [
            ("traverse_deg_s", self.traverse_deg_s, " degrees per second"),
            (
                "elevation_deg_s",
                self.elevation_deg_s,
                " degrees per second",
            ),
        ] {
            ctx.positive(at(field), rate, unit)?;
            ctx.range(at(field), rate, 0.0, MOUNT_RATE_MAX_DEG_S, unit)?;
        }
        self.launcher
            .validate(ctx)
            .map_err(|why| prefixed(why, index, ctx))?;
        Ok(())
    }
}

/// A fault of the mount's launcher, named as the launcher of the `index`th seat's mount.
fn prefixed(why: WorldError, index: usize, ctx: Ctx) -> WorldError {
    match why {
        WorldError::Invalid {
            field,
            value,
            expected,
            ..
        } => ctx.invalid(
            format!("vehicle.seats[{index}].mount.{field}"),
            value,
            expected,
        ),
        other => other,
    }
}

fn default_elevation() -> [f64; 2] {
    [
        MOUNT_ELEVATION_MIN_DEFAULT_DEG,
        MOUNT_ELEVATION_MAX_DEFAULT_DEG,
    ]
}

fn is_default_elevation(v: &[f64; 2]) -> bool {
    *v == default_elevation()
}

fn default_traverse_rate() -> f64 {
    MOUNT_TRAVERSE_RATE_DEFAULT_DEG_S
}

fn is_default_traverse_rate(v: &f64) -> bool {
    *v == MOUNT_TRAVERSE_RATE_DEFAULT_DEG_S
}

fn default_elevation_rate() -> f64 {
    MOUNT_ELEVATION_RATE_DEFAULT_DEG_S
}

fn is_default_elevation_rate(v: &f64) -> bool {
    *v == MOUNT_ELEVATION_RATE_DEFAULT_DEG_S
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{MOUNT_ELEVATION_RATE_DEFAULT_DEG_S, MOUNT_TRAVERSE_RATE_DEFAULT_DEG_S};

    fn mount() -> RingMount {
        serde_json::from_value(serde_json::json!({
            "ring": "ring", "cradle": "cradle",
            "trunnion": [0.0, 2.1, 0.2], "muzzle": [0.0, 2.2, -1.0],
            "launcher": {"muzzle_velocity_mps": 850.0, "magazine": 100, "reload_s": 6.0}
        }))
        .unwrap()
    }

    #[test]
    fn the_muzzle_turns_with_the_cradle_and_the_ring_about_the_trunnion() {
        let m = mount();
        assert_eq!(m.muzzle_at(0.0, 0.0), [0.0, 2.2, -1.0]);
        // Raised: the muzzle comes up over the trunnion (the metre it was ahead becomes a
        // metre up, and the 0.1 it was over the axis comes back).
        let up = m.muzzle_at(0.0, 90.0);
        assert!(
            up[0].abs() < 1e-9 && (up[1] - 3.3).abs() < 1e-9 && (up[2] - 0.3).abs() < 1e-9,
            "{up:?}"
        );
        // Turned to the left: the muzzle swings round the ring's axis through the trunnion.
        let left = m.muzzle_at(90.0, 0.0);
        assert!(
            (left[0] + 1.2).abs() < 1e-9
                && (left[1] - 2.2).abs() < 1e-9
                && (left[2] - 0.2).abs() < 1e-9,
            "{left:?}"
        );
        assert_eq!(m.bore_at(0.0, 0.0), [0.0, 0.0, -1.0]);
        let bore = m.bore_at(90.0, 0.0);
        assert!(
            (bore[0] + 1.0).abs() < 1e-9 && bore[1].abs() < 1e-9,
            "{bore:?}"
        );
    }

    /// A weapon on a pintle ahead of its ring's axis (request 111): the ring turns about its
    /// own axis, so a point of its collar stays on the hatch's ring and the trunnion and the
    /// muzzle go round that axis, at every bearing; the elevation still turns the barrel
    /// about the trunnion.
    #[test]
    fn a_ring_with_its_own_axis_turns_about_it_and_the_cradle_about_the_trunnion() {
        let axis = [0.0, 1.495, 0.1];
        let m: RingMount = serde_json::from_value(serde_json::json!({
            "ring": "ring", "cradle": "cradle",
            "trunnion": [0.0, 1.84, -0.365], "muzzle": [0.0, 1.9, -1.6],
            "ring_axis": axis,
            "launcher": {"muzzle_velocity_mps": 850.0, "magazine": 100, "reload_s": 6.0}
        }))
        .unwrap();
        assert_eq!(m.axis(), axis);
        let from_axis = |p: [f64; 3]| (p[0] - axis[0]).phypot(p[2] - axis[2]);
        // A point of the collar, 0.43 m to the right of the axis on the hatch's ring.
        let collar = [0.43, 1.52, 0.1];
        for bearing in [0.0, 90.0, 113.0, 270.0] {
            let at = m.on_ring(bearing, collar);
            assert!(
                (from_axis(at) - 0.43).abs() < 1e-9 && (at[1] - 1.52).abs() < 1e-12,
                "{bearing}: the collar at {at:?} left the hatch's ring"
            );
            let trunnion = m.on_ring(bearing, m.trunnion);
            assert!(
                (from_axis(trunnion) - 0.465).abs() < 1e-9,
                "{bearing}: the trunnion at {trunnion:?} is not 0.465 m from the axis"
            );
            // Level, the muzzle is the rest's muzzle carried round the ring's axis.
            let muzzle = m.muzzle_at(bearing, 0.0);
            let carried = m.on_ring(bearing, m.muzzle);
            for k in 0..3 {
                assert!(
                    (muzzle[k] - carried[k]).abs() < 1e-9,
                    "{bearing}: {muzzle:?} vs {carried:?}"
                );
            }
            assert!(
                (from_axis(muzzle) - 1.7).abs() < 1e-9,
                "{bearing}: {muzzle:?}"
            );
        }
        // A quarter turn to the left: the gun, ahead of the axis, swings to the left of it.
        let left = m.muzzle_at(90.0, 0.0);
        assert!(
            (left[0] + 1.7).abs() < 1e-9 && (left[2] - 0.1).abs() < 1e-9,
            "{left:?}"
        );
        // Raised at the rest's bearing: about the trunnion, which stays where it is.
        let up = m.muzzle_at(0.0, 90.0);
        assert!(
            up[0].abs() < 1e-9
                && (up[1] - (1.84 + 1.235)).abs() < 1e-9
                && (up[2] - (-0.365 + 0.06)).abs() < 1e-9,
            "{up:?}"
        );
        // Without `ring_axis` the ring turns about the trunnion, as before.
        let mut plain = m.clone();
        plain.ring_axis = None;
        assert_eq!(plain.axis(), plain.trunnion);
        let text = serde_json::to_value(&plain).unwrap();
        assert_eq!(text.get("ring_axis"), None, "not written when left out");
        let turned = plain.muzzle_at(90.0, 0.0);
        assert!(
            (turned[0] + 1.235).abs() < 1e-9 && (turned[2] + 0.365).abs() < 1e-9,
            "{turned:?}"
        );
    }

    #[test]
    fn the_angles_of_a_bore_are_its_bearing_and_elevation() {
        let (bearing, elevation) = RingMount::angles_towards([-0.5, 0.25, -0.5]).unwrap();
        assert!((bearing - 45.0).abs() < 1e-9 && (elevation - 19.471_220_634_49).abs() < 1e-9);
        assert_eq!(RingMount::angles_towards([0.0, 1.0, 0.0]), None);
        assert_eq!(RingMount::angles_towards([f64::NAN, 0.0, -1.0]), None);
    }

    #[test]
    fn a_bearing_outside_the_sector_is_brought_to_its_nearest_end() {
        let mut m = mount();
        assert_eq!(m.bearing_within(170.0), 170.0, "a ring that goes round");
        m.traverse = Some([-120.0, 120.0]);
        assert_eq!(m.bearing_within(90.0), 90.0);
        assert_eq!(m.bearing_within(-90.0), -90.0);
        assert_eq!(m.bearing_within(150.0), 120.0);
        assert_eq!(m.bearing_within(-150.0), -120.0);
        // A rear sector, written with the long way round the compass.
        m.traverse = Some([100.0, 260.0]);
        assert_eq!(m.bearing_within(180.0), 180.0);
        assert_eq!(m.bearing_within(90.0), 100.0);
        assert_eq!(m.bearing_within(-90.0), -100.0);
        assert_eq!(m.bearing_within(0.0), 100.0, "the end nearest the rest");
        assert_eq!(m.may_aim_at(180.0, 0.0), (true, true));
        assert_eq!(m.may_aim_at(-100.0, 0.0), (true, true));
        assert_eq!(m.may_aim_at(10.0, 0.0), (false, true));
        assert_eq!(m.may_aim_at(180.0, 70.0), (true, false));
        assert_eq!(m.nearest_bearing_end(10.0), 100.0);
        assert_eq!(m.nearest_bearing_end(-60.0), 260.0);
        assert_eq!(m.nearest_bearing_end(170.0), 100.0, "inside: the start");
    }

    #[test]
    fn the_ring_and_the_cradle_move_at_their_rates_along_the_sector() {
        let mut m = mount();
        // 30 degrees a second is half a degree a tick: a quarter turn in three seconds.
        let mut bearing = 0.0;
        for _ in 0..179 {
            bearing = m.step_bearing(bearing, 90.0, 0.5);
        }
        assert_eq!(bearing, 89.5);
        assert_eq!(m.step_bearing(bearing, 90.0, 0.5), 90.0);
        assert_eq!(
            m.step_bearing(10.0, 350.0, 0.5),
            9.5,
            "the shortest way round"
        );
        assert_eq!(m.step_bearing(0.0, 180.0, 0.5), 0.5);
        // A wide sector: the way between two of its points runs through the sector, not
        // the short way out of it.
        m.traverse = Some([80.0, 280.0]);
        assert_eq!(m.step_bearing(85.0, -85.0, 5.0), 90.0);
        assert_eq!(m.step_bearing(-85.0, 85.0, 500.0), 85.0, "it arrives");
        // A rest outside the sector swings along the circle to the end nearest it.
        assert_eq!(
            m.step_bearing(10.0, 170.0, 5.0),
            15.0,
            "towards the start, 70 degrees off"
        );
        assert_eq!(m.step_bearing(10.0, 170.0, 500.0), 80.0, "it arrives there");
        assert_eq!(
            m.step_bearing(-60.0, 170.0, 5.0),
            -65.0,
            "towards the end, 20 off: 300 towards 280"
        );
        m.traverse = Some([100.0, 260.0]);
        assert_eq!(
            m.step_bearing(0.0, 180.0, 0.5),
            0.5,
            "a tie goes to the start"
        );
        // Just outside the start: it reaches the sector this tick and goes on from there.
        assert_eq!(m.step_bearing(99.75, 180.0, 0.5), 100.0, "into the sector");
        assert_eq!(m.step_bearing(100.0, 180.0, 0.5), 100.5);
        assert_eq!(m.step_bearing(170.0, 170.0, 5.0), 170.0);
        // The cradle: within its limits, and never past them.
        assert_eq!(m.step_elevation(0.0, 70.0, 20.0 / 60.0), 20.0 / 60.0);
        assert_eq!(m.step_elevation(0.0, 70.0, 100.0), 60.0);
        assert_eq!(m.step_elevation(0.0, -30.0, 100.0), -10.0);
        assert_eq!(m.step_elevation(90.0, 0.0, 1.0), 59.0);
        assert_eq!(m.step_elevation(f64::NAN, 0.0, 1.0), 0.0);
    }

    #[test]
    fn the_mount_is_refused_by_name_with_the_nearest_valid_value() {
        let cases: Vec<(serde_json::Value, &str, &str)> = vec![
            (
                serde_json::json!({"ring": "", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {}}),
                "mount.ring",
                "at least one character",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "ring", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {}}),
                "mount.cradle",
                "another node",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.0, 0.0], "launcher": {}}),
                "mount.muzzle",
                "ahead of its cradle",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {},
                                  "ring_axis": [0.0, 1.0e9, 0.0]}),
                "mount.ring_axis[1]",
                "metres",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {},
                                  "traverse": [-500.0, 120.0]}),
                "mount.traverse[0]",
                "-360 to 360",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {},
                                  "traverse": [-200.0, 200.0]}),
                "mount.traverse",
                "at most a turn",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {},
                                  "elevation": [30.0, -5.0]}),
                "mount.elevation[1]",
                "at least elevation[0]",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {},
                                  "traverse_deg_s": 0.0}),
                "mount.traverse_deg_s",
                "above 0",
            ),
            (
                serde_json::json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
                                  "muzzle": [0.0, 2.1, -1.0], "launcher": {"rate_s": 0.0}}),
                "mount.launcher.rate_s",
                "above 0",
            ),
        ];
        for (value, field, expected) in cases {
            let seat = serde_json::json!({
                "id": "gunner", "role": "gunner", "position": [0.0, 1.0, 0.0],
                "exit": [1.0, 0.0, 0.0], "mount": value
            });
            let mut world = crate::World::new("check", 1);
            let added = world.add_entity(crate::EntityDraft {
                name: "Car".into(),
                components: vec![
                    serde_json::from_value(serde_json::json!({
                        "type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]
                    }))
                    .unwrap(),
                    serde_json::from_value(serde_json::json!({"type": "body"})).unwrap(),
                    serde_json::from_value(serde_json::json!({
                        "type": "vehicle", "wheels": [{"position": [0.8, 0.0, -1.3]}],
                        "seats": [seat]
                    }))
                    .unwrap(),
                ],
                ..crate::EntityDraft::default()
            });
            let why = added
                .err()
                .or_else(|| world.validate().err())
                .expect("the mount should be refused");
            let said = why.to_string();
            assert!(said.contains(field), "{said} does not name {field}");
            assert!(said.contains(expected), "{said} does not say {expected:?}");
        }
        // The defaults are read and only the defaults are left out of the text.
        let text = serde_json::to_value(mount()).unwrap();
        assert_eq!(text.get("traverse"), None);
        assert_eq!(text.get("elevation"), None);
        assert_eq!(text.get("traverse_deg_s"), None);
        assert_eq!(text.get("elevation_deg_s"), None);
        let m = mount();
        assert_eq!(m.elevation, [-10.0, 60.0]);
        assert_eq!(m.traverse_deg_s, MOUNT_TRAVERSE_RATE_DEFAULT_DEG_S);
        assert_eq!(m.elevation_deg_s, MOUNT_ELEVATION_RATE_DEFAULT_DEG_S);
        let rear: RingMount = serde_json::from_value(serde_json::json!({
            "ring": "ring", "cradle": "cradle", "trunnion": [0.0, 2.0, 0.0],
            "muzzle": [0.0, 2.1, -1.0], "launcher": {}, "traverse": null
        }))
        .unwrap();
        assert_eq!(rear.traverse, None);
    }
}
