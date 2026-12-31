//! Falls: what a landing costs (`docs/design/falls.md`). A character that lands after a
//! fall, and has a `health`:
//!
//! - **On the ground, and in water too shallow to soften the fall** (not deeper than
//!   [`crate::water::WADE_MAX_DEPTH_M`]), at `v` metres per second downwards (the speed at the
//!   end of the tick its feet reach the ground):
//!   - up to [`FALL_SAFE_MPS`]: nothing; a jump lands there;
//!   - from there up to [`FALL_FATAL_MPS`]: it loses [`FALL_DAMAGE_PER_MPS`] * (`v` -
//!     [`FALL_SAFE_MPS`]) health, at most what it has, as a hit takes it
//!     ([`crate::combat`]): `armor` does not count, a vest stops no landing. The line reaches
//!     a full default health (100) at [`FALL_DOWN_MPS`]: a character with that health is down
//!     there, one with more stays up until its health is used up;
//!   - from [`FALL_FATAL_MPS`]: it is down at once, whatever its health.
//! - **In water deep enough to swim in**, by `u`, the speed at the end of the tick its feet
//!   crossed the surface going down ([`Landing`]): up to [`WATER_SAFE_ENTRY_MPS`] nothing (a
//!   drop of about 13 m); from there the same line, by the speed over that one; from
//!   [`WATER_FATAL_ENTRY_MPS`] down at once, whatever its health. A character that floats
//!   lands on the surface and one that does not on the bed under it; the water it fell
//!   through is what the landing is by either way.
//!
//! A body with hit zones takes the loss on its legs ([`Legs`]), and the boots it wears over
//! them are the one armour a landing meets.
//!
//! A landing that cost health is a `fall` event ([`crate::EventKind::Fall`]); a fall that uses
//! up the health is a `down` event too, as the hit that does is. The health is in the state
//! hash already, and the speed a body is falling into deep water with only while anybody is,
//! so a world in which nobody is hurt by a landing, and every world without deep water,
//! hashes as it did.

use gamecraft_world::{Entity, Health, HitZone, Limb, Plate};

use crate::DT;

/// The vertical impact speed, metres per second, up to which a landing hurts nobody: a drop
/// of about 1.8 m (`v^2 / (2 g)`), a table, a wall, any jump.
pub const FALL_SAFE_MPS: f64 = 6.0;
/// The vertical impact speed at which a landing takes a full default health (100): a
/// character in full default health is downed. A drop of about 6.7 m, two storeys.
pub const FALL_DOWN_MPS: f64 = 11.5;
/// From this vertical impact speed on a landing downs at once, whatever the character's
/// health: a drop of about 13 m, four storeys.
pub const FALL_FATAL_MPS: f64 = 16.0;
/// The health a landing takes per metre per second over [`FALL_SAFE_MPS`]: a full default
/// health (100) over the span from [`FALL_SAFE_MPS`] to [`FALL_DOWN_MPS`].
pub const FALL_DAMAGE_PER_MPS: f64 = 100.0 / (FALL_DOWN_MPS - FALL_SAFE_MPS);
/// The speed of entry into deep water, metres per second downwards (the speed at the end of
/// the tick the feet crossed the surface), up to which a fall into it hurts nobody: a drop of
/// about 13 m, as high as the fall that downs on the ground. Water closes over a body about
/// as fast as a fall that kills it on land (`docs/design/falls.md`, *In water*).
pub const WATER_SAFE_ENTRY_MPS: f64 = 16.0;
/// From this speed of entry into deep water, metres per second downwards, a fall downs at
/// once, whatever the character's health: about 100 ft/s, the speed over which a feet-first
/// fall into water is as likely to kill as not (`docs/design/falls.md`, *In water*). A drop
/// of about 47 m.
pub const WATER_FATAL_ENTRY_MPS: f64 = 30.5;

/// The health a landing at `speed_mps` downwards takes from a character whose health is
/// `current` (above 0): the health lost, at most `current`; nothing at or below
/// [`FALL_SAFE_MPS`].
pub(crate) fn lost(current: f64, speed_mps: f64) -> f64 {
    by_line(current, speed_mps, FALL_SAFE_MPS, FALL_FATAL_MPS)
}

/// What a landing in deep water takes from a character whose health is `current` (above 0),
/// by the speed `entry_mps` it entered the water with: the health lost, at most `current`;
/// nothing at or below [`WATER_SAFE_ENTRY_MPS`], all of it from [`WATER_FATAL_ENTRY_MPS`].
pub(crate) fn lost_in_water(current: f64, entry_mps: f64) -> f64 {
    by_line(
        current,
        entry_mps,
        WATER_SAFE_ENTRY_MPS,
        WATER_FATAL_ENTRY_MPS,
    )
}

/// The health a landing at `speed_mps` takes over `safe_mps`, by [`FALL_DAMAGE_PER_MPS`]: at
/// most `current`, and all of it from `fatal_mps`. A speed that is not a number takes
/// nothing (the movement never lands at one).
fn by_line(current: f64, speed_mps: f64, safe_mps: f64, fatal_mps: f64) -> f64 {
    if !(speed_mps.is_finite() && speed_mps > safe_mps) {
        return 0.0;
    }
    if speed_mps >= fatal_mps {
        return current;
    }
    (FALL_DAMAGE_PER_MPS * (speed_mps - safe_mps)).min(current)
}

/// A landing after a fall, as the step of a character hands it to the rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Landing {
    /// The vertical speed at the end of the tick the feet reached the ground, metres per
    /// second downwards: the bed under shallow water as much as dry ground.
    pub speed_mps: f64,
    /// The speed the body entered deep water with, metres per second downwards, when it lands
    /// in water deep enough to swim in: what the landing is by, whoever lands where. `None`
    /// for every other landing.
    pub entry_mps: Option<f64>,
}

/// What a landing costs a body: what [`cost`] says of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cost {
    /// The speed the landing is by, metres per second downwards: that of the entry in deep
    /// water, else that of the landing.
    pub speed_mps: f64,
    /// Whether it downs at once, whatever the health: from the fatal speed on.
    pub at_once: bool,
    /// The health it takes, 0 when nobody feels it.
    pub lost: f64,
}

/// What `landing` costs a body with `health` that wears `boots` over its legs or not. In deep
/// water the rule is by the speed the body entered it with and all of it goes from the
/// water's fatal speed; on the ground, and in water too shallow to soften the fall, by the
/// speed of the landing. The `armor` of the health comes off once, as off a round, when a leg
/// wears a boot; for no other landing, and from the fatal speed on for none. The one rule: a
/// landing takes by it (`Sim::landed`), and a behaviour looks down an edge by it
/// ([`would_hurt`]).
pub(crate) fn cost(health: &Health, boots: bool, landing: Landing) -> Cost {
    let (speed_mps, fatal_mps, line) = match landing.entry_mps {
        Some(entry_mps) => (
            entry_mps,
            WATER_FATAL_ENTRY_MPS,
            lost_in_water(health.current, entry_mps),
        ),
        None => (
            landing.speed_mps,
            FALL_FATAL_MPS,
            lost(health.current, landing.speed_mps),
        ),
    };
    let at_once = speed_mps >= fatal_mps;
    let armor = if boots && !at_once { health.armor } else { 0.0 };
    Cost {
        speed_mps,
        at_once,
        lost: (line - armor).max(0.0),
    }
}

/// Whether `entity` wears a boot over one of its `legs`.
pub(crate) fn wears_boots(entity: &Entity, legs: Option<&Legs>) -> bool {
    match (entity.plates(), legs) {
        (Some(worn), Some(legs)) => worn.plates.iter().any(|plate| is_boot(plate, legs)),
        _ => false,
    }
}

/// Whether `landing` would take health from `entity` ([`cost`]): never from one without a
/// `health`, or one that is down.
pub(crate) fn would_hurt(entity: &Entity, landing: Landing) -> bool {
    let Some(health) = entity.health().filter(|health| !health.is_down()) else {
        return false;
    };
    let legs = entity
        .has_zones()
        .then(|| entity.zones())
        .and_then(|zones| legs(&zones));
    cost(health, wears_boots(entity, legs.as_ref()), landing).lost > 0.0
}

/// The speed, metres per second downwards, at the end of the tick in which a body that leaves
/// an edge at rest has fallen `drop_m` under `gravity_mps2`, and how many ticks it fell: the
/// movement's own sum (the velocity first, then the place), so after `n` ticks it is
/// `g dt^2 n (n + 1) / 2` down at `n g dt`. Nothing for a drop that is not above 0 or not a
/// number.
pub(crate) fn fallen(drop_m: f64, gravity_mps2: f64) -> (f64, f64) {
    let a_tick = gravity_mps2 * DT;
    let ticks = (((1.0 + 8.0 * drop_m / (a_tick * DT)).sqrt() - 1.0) / 2.0).ceil();
    if drop_m > 0.0 && ticks.is_finite() && a_tick.is_finite() {
        (ticks * a_tick, ticks)
    } else {
        (0.0, 0.0)
    }
}

/// Where the loss of a landing goes on a body with hit zones ([`legs`]): the zones of its
/// legs, by limb.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Legs {
    /// Each zone that is a leg's, in the order of the body: its name, its limb and the share
    /// of the loss it takes, by the zone's `damage` (alike when none says any); the shares
    /// add up to 1.
    pub zones: Vec<(String, Limb, f64)>,
    /// The zone that takes most of the loss, the first of the body among equals: the `down`
    /// of a fall that uses up the health names it.
    pub most: String,
}

/// The legs of a body with `zones` ([`Legs`]): `None` when no zone of the body is a leg's,
/// and the loss is what it always was, on no zone in particular.
pub(crate) fn legs(zones: &[HitZone]) -> Option<Legs> {
    let mut found: Vec<(&HitZone, Limb, f64)> = Vec::new();
    for zone in zones {
        if let Some(limb @ (Limb::LegLeft | Limb::LegRight)) = zone.limb {
            let weight = if zone.damage.is_finite() && zone.damage > 0.0 {
                zone.damage
            } else {
                0.0
            };
            found.push((zone, limb, weight));
        }
    }
    if found.is_empty() {
        return None;
    }
    let total = found.iter().fold(0.0, |sum, (_, _, weight)| sum + weight);
    let by_damage = total.is_finite() && total > 0.0;
    let even = 1.0 / found.len() as f64;
    let mut most = String::new();
    let mut best = f64::NEG_INFINITY;
    let mut taken = Vec::with_capacity(found.len());
    for (zone, limb, weight) in found {
        let share = if by_damage { weight / total } else { even };
        if share > best {
            best = share;
            most = zone.name.clone();
        }
        taken.push((zone.name.clone(), limb, share));
    }
    Some(Legs { zones: taken, most })
}

/// Whether `plate` is a boot for a landing: armour over a zone that is a leg's ([`Legs`]),
/// worn from the zone's lower end up, as a boot is from the ankle
/// ([`Plate::worn_from_the_lower_end`]). A landing is taken all round the lower end of the
/// zone, from no side in particular: a side cut away at the bottom, by its band
/// ([`Plate::bands`]), keeps a plate from being a boot.
pub(crate) fn is_boot(plate: &Plate, legs: &Legs) -> bool {
    plate.worn_from_the_lower_end() && legs.zones.iter().any(|(name, _, _)| name == &plate.zone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{PlateBand, PlateFacing, PlateSides};

    #[test]
    fn nobody_feels_a_landing_at_or_below_the_safe_speed() {
        assert_eq!(lost(100.0, 0.0), 0.0);
        assert_eq!(lost(100.0, FALL_SAFE_MPS), 0.0);
        // A speed that is not finite is not a fall (the movement never lands at one).
        assert_eq!(lost(100.0, f64::NAN), 0.0);
        assert_eq!(lost(100.0, f64::INFINITY), 0.0);
    }

    #[test]
    fn the_damage_grows_linearly_to_a_full_health_at_the_down_speed() {
        let half = (FALL_SAFE_MPS + FALL_DOWN_MPS) / 2.0;
        assert!((lost(100.0, half) - 50.0).abs() < 1e-9);
        assert!((lost(100.0, FALL_DOWN_MPS) - 100.0).abs() < 1e-9);
        // Never more than the character has.
        assert_eq!(lost(30.0, FALL_DOWN_MPS), 30.0);
        // Linear beyond the down speed, for a character with more health than that: 150 at
        // one and a half times the span from the safe to the down speed (under the fatal speed).
        let beyond = FALL_SAFE_MPS + 1.5 * (FALL_DOWN_MPS - FALL_SAFE_MPS);
        assert!(beyond < FALL_FATAL_MPS);
        assert!((lost(1000.0, beyond) - 150.0).abs() < 1e-9);
    }

    #[test]
    fn from_the_fatal_speed_all_of_it() {
        let just_under = f64::from_bits(FALL_FATAL_MPS.to_bits() - 1);
        assert!(lost(1000.0, just_under) < 1000.0);
        assert_eq!(lost(1000.0, FALL_FATAL_MPS), 1000.0);
        assert_eq!(lost(1000.0, 100.0), 1000.0);
    }

    #[test]
    fn water_takes_nothing_up_to_its_safe_entry_speed_and_all_from_its_fatal_one() {
        assert_eq!(lost_in_water(100.0, 0.0), 0.0);
        assert_eq!(lost_in_water(100.0, WATER_SAFE_ENTRY_MPS), 0.0);
        assert_eq!(lost_in_water(100.0, f64::NAN), 0.0);
        assert_eq!(lost_in_water(100.0, f64::NEG_INFINITY), 0.0);
        // Ordered at compile time, and the water's safe speed is the ground's fatal one.
        const _: () = assert!(
            FALL_SAFE_MPS < FALL_FATAL_MPS
                && FALL_FATAL_MPS <= WATER_SAFE_ENTRY_MPS
                && WATER_SAFE_ENTRY_MPS < WATER_FATAL_ENTRY_MPS
        );
        assert_eq!(lost_in_water(100.0, WATER_FATAL_ENTRY_MPS), 100.0);
        assert_eq!(lost_in_water(1000.0, f64::INFINITY), 0.0);
        // The same line as on the ground, over the water's safe speed: half of it at the
        // middle of the span, a full default health 5.5 m/s over the safe speed.
        let middle = (WATER_SAFE_ENTRY_MPS + WATER_FATAL_ENTRY_MPS) / 2.0;
        assert!((lost_in_water(1000.0, middle) - FALL_DAMAGE_PER_MPS * 7.25).abs() < 1e-9);
        let down = WATER_SAFE_ENTRY_MPS + (FALL_DOWN_MPS - FALL_SAFE_MPS);
        assert!((lost_in_water(100.0, down) - 100.0).abs() < 1e-9);
        assert_eq!(lost_in_water(30.0, down), 30.0, "never more than it has");
    }

    #[test]
    fn a_fall_is_as_long_and_as_fast_as_the_movement_makes_it() {
        for drop_m in [0.01, 0.36, 1.0, 1.8, 1.84, 6.0, 13.0, 100.0] {
            let (mut down, mut speed, mut ticks) = (0.0, 0.0, 0.0);
            while down < drop_m {
                speed += crate::GRAVITY_MPS2 * DT;
                down += speed * DT;
                ticks += 1.0;
            }
            let (v, n) = fallen(drop_m, crate::GRAVITY_MPS2);
            assert_eq!(n, ticks, "{drop_m} m");
            assert!((v - speed).abs() < 1e-9, "{drop_m} m: {v} {speed}");
        }
        for nothing in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(fallen(nothing, crate::GRAVITY_MPS2), (0.0, 0.0));
        }
        assert_eq!(fallen(1.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn the_constants_match_their_drops() {
        let drop_of = |v: f64| v * v / (2.0 * crate::GRAVITY_MPS2);
        assert!((drop_of(WATER_SAFE_ENTRY_MPS) - 13.0).abs() < 0.1);
        assert!((drop_of(WATER_FATAL_ENTRY_MPS) - 47.4).abs() < 0.1);
    }

    #[test]
    fn the_default_legs_split_a_landing_alike_and_a_zone_that_counts_more_takes_more() {
        let alike = legs(&HitZone::defaults()).expect("the defaults have legs");
        assert_eq!(alike.most, "leg_left", "the first of the body among equals");
        assert_eq!(alike.zones.len(), 2);
        assert_eq!(
            (alike.zones[0].0.as_str(), alike.zones[0].1),
            ("leg_left", Limb::LegLeft)
        );
        assert_eq!(
            (alike.zones[1].0.as_str(), alike.zones[1].1),
            ("leg_right", Limb::LegRight)
        );
        let sum: f64 = alike.zones.iter().map(|(_, _, share)| share).sum();
        assert!((sum - 1.0).abs() < 1e-12);
        assert_eq!(alike.zones[0].2, alike.zones[1].2);
        // The right leg counts three times the left: a quarter and three quarters, and the
        // `down` names the right.
        let mut zones = HitZone::defaults();
        for zone in zones.iter_mut() {
            match zone.name.as_str() {
                "leg_left" => zone.damage = 0.3,
                "leg_right" => zone.damage = 0.9,
                _ => {}
            }
        }
        let weighted = legs(&zones).expect("legs");
        assert_eq!(weighted.most, "leg_right");
        assert!((weighted.zones[0].2 - 0.25).abs() < 1e-12);
        assert!((weighted.zones[1].2 - 0.75).abs() < 1e-12);
        // A body whose legs count nothing splits alike; one without a leg's zone has none.
        let mut mute = HitZone::defaults();
        for zone in mute.iter_mut().filter(|z| z.limb.is_some()) {
            zone.damage = 0.0;
        }
        assert_eq!(legs(&mute), Some(alike.clone()));
        let no_legs: Vec<HitZone> = HitZone::defaults()
            .into_iter()
            .filter(|zone| zone.limb.is_none())
            .collect();
        assert!(legs(&no_legs).is_none());
        assert!(legs(&[]).is_none());
    }

    #[test]
    fn a_boot_is_armour_over_a_leg_from_its_lower_end_up() {
        let legs = legs(&HitZone::defaults()).expect("the defaults have legs");
        let boot = Plate {
            zone: "leg_right".into(),
            ..Plate::default()
        };
        assert!(is_boot(&boot, &legs));
        // A shin guard from halfway up the zone is no boot for a landing.
        let guard = Plate {
            zone: "leg_right".into(),
            from: 0.5,
            ..Plate::default()
        };
        assert!(!is_boot(&guard, &legs));
        let vest = Plate {
            zone: "thorax".into(),
            ..Plate::default()
        };
        assert!(!is_boot(&vest, &legs), "a vest is not worn over a leg");
    }

    /// A plate over the right leg, on the sides `facing`, from `from` of the zone up, with a
    /// band per side: each a side, and the `from` and the `to` it leaves out or sets.
    fn over_right_leg(
        facing: impl Into<PlateSides>,
        from: f64,
        bands: &[(PlateFacing, Option<f64>, Option<f64>)],
    ) -> Plate {
        Plate {
            zone: "leg_right".into(),
            facing: facing.into(),
            from,
            bands: bands
                .iter()
                .map(|(side, from, to)| {
                    (
                        *side,
                        PlateBand {
                            from: *from,
                            to: *to,
                        },
                    )
                })
                .collect(),
            ..Plate::default()
        }
    }

    #[test]
    fn a_boot_is_worn_from_the_lower_end_on_every_side_it_lies_on() {
        let legs = legs(&HitZone::defaults()).expect("the defaults have legs");
        // Without a band per side, as it always was: from the zone's lower end up, on the
        // front alone or all round, and not from halfway up the zone.
        assert!(is_boot(
            &over_right_leg(PlateFacing::Front, 0.0, &[]),
            &legs
        ));
        assert!(is_boot(&over_right_leg(PlateFacing::All, 0.0, &[]), &legs));
        assert!(!is_boot(
            &over_right_leg(PlateFacing::Front, 0.5, &[]),
            &legs
        ));
        assert!(!is_boot(&over_right_leg(PlateFacing::All, 0.5, &[]), &legs));
        // A landing is taken all round the lower end of the zone: a side cut away at the
        // bottom, here the front over the lower 40 % of the zone, keeps a plate all round from
        // being a boot; where a side ends, at the top, is nothing to a landing.
        let cut_away = (PlateFacing::Front, Some(0.4), None);
        let lower_at_the_top = (PlateFacing::Front, None, Some(0.8));
        assert!(!is_boot(
            &over_right_leg(PlateFacing::All, 0.0, &[cut_away]),
            &legs
        ));
        assert!(is_boot(
            &over_right_leg(PlateFacing::All, 0.0, &[lower_at_the_top]),
            &legs
        ));
        // On the front and the back, from halfway up the zone by its own band: a boot when
        // both sides are brought down to the lower end by their bands, and one side that
        // stays halfway up (a shin guard there) keeps it from being one.
        let front_and_back = [PlateFacing::Front, PlateFacing::Back];
        let down = |side| (side, Some(0.0), None);
        assert!(is_boot(
            &over_right_leg(
                front_and_back,
                0.5,
                &[down(PlateFacing::Front), down(PlateFacing::Back)]
            ),
            &legs
        ));
        assert!(!is_boot(
            &over_right_leg(front_and_back, 0.5, &[down(PlateFacing::Front)]),
            &legs
        ));
        assert!(!is_boot(
            &over_right_leg(front_and_back, 0.0, &[(PlateFacing::Back, Some(0.5), None)]),
            &legs
        ));
        // All round, the sole is landed on too, by the plate's own band: bare while that
        // starts higher up, though every side is brought down to the lower end by its band.
        let every_side = PlateFacing::SIDES.map(down);
        assert!(!is_boot(
            &over_right_leg(PlateFacing::All, 0.4, &every_side),
            &legs
        ));
        // A plate over a zone that is not a leg's is no boot, whatever its sides say.
        let mut vest = over_right_leg(PlateFacing::All, 0.0, &[]);
        vest.zone = "thorax".into();
        assert!(!is_boot(&vest, &legs));
    }
}
