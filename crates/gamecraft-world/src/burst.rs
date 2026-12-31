//! A **burst** ([`Burst`], `docs/design/burst.md`): what goes off at a point, as data. The
//! pressure of a charge ([`Pressure`], a published law), the fragments it throws
//! ([`Fragments`], each a round of its own), what is seen and heard of it, and the two things
//! that carry one: the fuze of an item ([`Fuze`]) and the card of a round
//! ([`crate::Ammo::burst`]). What a round that does not burst raises where it hits
//! ([`Impact`]) is here too, for it says the same thing by surface. What happens when one goes
//! off is the simulation's (`gamecraft_sim::burst`).

use std::collections::BTreeMap;

use gamecraft_math::Portable;
use serde::{Deserialize, Serialize};

use crate::error::Ctx;
use crate::{Launcher, WorldError};

/// Most fragments one burst throws.
pub const BURST_FRAGMENTS_MAX: u32 = 512;
/// The heaviest charge a burst's pressure is measured of, kilograms of TNT.
pub const BURST_CHARGE_MAX_KG: f64 = 10_000.0;
/// The farthest a burst's pressure reaches, metres ([`Pressure::end_m`]).
pub const BURST_END_MAX_M: f64 = 1000.0;
/// The longest a fuze runs, seconds.
pub const FUZE_MAX_S: f64 = 3600.0;
/// The farthest a round's fuze arms from the muzzle, metres.
pub const ARM_MAX_M: f64 = 10_000.0;
/// Most surfaces a burst or an impact names ([`BySurface`]).
pub const BY_SURFACE_MAX: usize = 64;
/// The name a [`BySurface`] table gives the body of a character, which is of no material.
pub const SURFACE_BODY: &str = "body";
/// The pressure of the air the published law is a multiple of, kilopascals (sea level).
pub const AMBIENT_KPA: f64 = 101.325;
/// The least scaled distance the law is asked at, m/kg^(1/3): the fit is of measurements from
/// about here on, and nothing of a body is nearer the middle of a charge.
pub const SCALED_DISTANCE_MIN: f64 = 0.05;

/// What goes off at a point. Either half may be left out: pressure alone, fragments alone, or
/// neither (a flash and a bang).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Burst {
    /// The pressure of the charge; left out, it hurts and pushes nothing by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<Pressure>,
    /// The fragments it throws; left out, it throws none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fragments: Option<Fragments>,
    /// The effect preset raised at the point, by id (`docs/design/effects.md`); `none` or left
    /// out raises nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// How it sounds; left out, it is silent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<BurstSound>,
    /// Another effect and another sound event for the surface it went off on.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub by_surface: BySurface,
}

/// What a surface changes, by the name of its material; [`SURFACE_BODY`] for a character.
pub type BySurface = BTreeMap<String, SurfaceSays>;

/// The effect and the sound event of one surface, in the place of the burst's or the impact's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SurfaceSays {
    /// The effect preset there, by id; `none` raises nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// The pack's sound event there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_event: Option<String>,
}

/// How a burst sounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BurstSound {
    /// Its level at 1 m, decibels, 0 to 200.
    pub level_db: f64,
    /// The pack's sound event the window plays; left out, the window's own sample.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// Whether characters with a `behaviour` hear it. Default true.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub ai_hears: bool,
}

/// What a round raises where it hits, by its card ([`crate::Ammo::impact`]), in the place of
/// the engine's own dust or sparks and its impact sound. The marks stay the material's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Impact {
    /// The effect preset, by id; `none` raises nothing; left out, the engine's choice stands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// The pack's sound event; left out, the window's choice stands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_event: Option<String>,
    /// Another of either for one surface.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub by_surface: BySurface,
}

/// The pressure of a charge and what it costs a body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pressure {
    /// The charge, kilograms of TNT that give the same pressure, above 0 and at most 10000.
    pub charge_kg: f64,
    /// The health a body loses at `full_kpa` and over it, wholly in sight of the burst, 0 to
    /// 1e6. Default 100, a whole health.
    #[serde(default = "full_damage")]
    pub damage: f64,
    /// The peak overpressure under which nothing is lost, kilopascals. Default 207 (30 psi,
    /// where the published damage to lungs begins).
    #[serde(default = "none_kpa")]
    pub none_kpa: f64,
    /// The peak overpressure from which all of `damage` is lost, above `none_kpa`. Default 1379
    /// (200 psi, where a short blast is published as nearly always deadly).
    #[serde(default = "full_kpa")]
    pub full_kpa: f64,
    /// Beyond this distance the pressure does nothing and pushes nothing, metres, above 0 and
    /// at most 1000: what bounds the bodies a burst looks at.
    pub end_m: f64,
}

/// The fragments a burst throws, each a projectile with these numbers, as a launcher says them
/// ([`Launcher`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fragments {
    /// How many, 0 to 512, in directions drawn evenly over the sphere.
    pub count: u32,
    /// The mass of one, kilograms.
    pub mass_kg: f64,
    /// The speed it leaves at, metres per second.
    pub speed_mps: f64,
    /// Its drag, as a round's ([`Launcher::ballistic_coefficient`]): a tumbling chip of metal
    /// has a low one.
    pub ballistic_coefficient: f64,
    /// Damage per joule ([`Launcher::damage_per_joule`]). Default 0.05.
    #[serde(default = "damage_per_joule")]
    pub damage_per_joule: f64,
    /// Its diameter, millimetres ([`Launcher::diameter_mm`]): with it a fragment goes through
    /// what its energy lets it; without it, it stops at the first thing it meets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
    /// How well it gets through hard materials ([`Launcher::penetrator`]). Default 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub penetrator: f64,
    /// How far it goes through tissue ([`Launcher::tissue_depth_m`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tissue_depth_m: Option<f64>,
    /// Its penetration of armour ([`Launcher::penetration_mm`]), with `penetration_ref_mps`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penetration_mm: Option<f64>,
    /// The speed `penetration_mm` is given at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penetration_ref_mps: Option<f64>,
    /// How long one flies at most, seconds ([`Launcher::max_flight_s`]). Default 2.
    #[serde(default = "flight_s")]
    pub max_flight_s: f64,
}

/// The fuze of an item ([`crate::Item::fuze`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fuze {
    /// Seconds from the release to the burst, `[least, most]`, each 0 to 3600: the item draws
    /// its own between them from the world's seed.
    pub after_s: [f64; 2],
    /// Whether a drop starts it too, not only a throw. Default false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_drop: bool,
    /// What goes off.
    pub burst: Burst,
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    value.to_bits() == 1.0f64.to_bits()
}

fn full_damage() -> f64 {
    100.0
}

fn none_kpa() -> f64 {
    207.0
}

fn full_kpa() -> f64 {
    1379.0
}

fn damage_per_joule() -> f64 {
    0.05
}

fn flight_s() -> f64 {
    2.0
}

impl Pressure {
    /// The scaled distance `R / W^(1/3)` of `distance_m` from the charge, m/kg^(1/3), at least
    /// [`SCALED_DISTANCE_MIN`].
    fn scaled(&self, distance_m: f64) -> f64 {
        let z = distance_m / self.charge_kg.pcbrt();
        if z.is_finite() {
            z.max(SCALED_DISTANCE_MIN)
        } else {
            f64::MAX.sqrt().sqrt()
        }
    }

    /// The peak overpressure of the charge at `distance_m` in free air, kilopascals: the fit of
    /// Kinney and Graham, *Explosive Shocks in Air* (2nd ed., 1985), for a chemical explosion.
    pub fn peak_kpa(&self, distance_m: f64) -> f64 {
        let z = self.scaled(distance_m);
        let term = |over: f64| (1.0 + (z / over) * (z / over)).sqrt();
        let kpa = AMBIENT_KPA * 808.0 * (1.0 + (z / 4.5) * (z / 4.5))
            / (term(0.048) * term(0.32) * term(1.35));
        if kpa.is_finite() { kpa.max(0.0) } else { 0.0 }
    }

    /// How long the overpressure lasts at `distance_m`, seconds: the fit of the same source.
    /// Asked no nearer than a scaled distance of 0.2, under which the fit shoots up.
    pub fn duration_s(&self, distance_m: f64) -> f64 {
        let z = self.scaled(distance_m).clamp(0.2, 1.0e3);
        let power = |x: f64, n: i32| (0..n).fold(1.0, |p, _| p * x);
        let ms = 980.0 * (1.0 + power(z / 0.54, 10))
            / ((1.0 + power(z / 0.02, 3))
                * (1.0 + power(z / 0.74, 6))
                * (1.0 + (z / 6.9) * (z / 6.9)).sqrt());
        let s = ms * self.charge_kg.pcbrt() / 1000.0;
        if s.is_finite() { s.max(0.0) } else { 0.0 }
    }

    /// The impulse of the pressure on a square metre that faces the charge at `distance_m`,
    /// pascal-seconds: half the peak times the duration (a triangle). 0 beyond
    /// [`Pressure::end_m`].
    pub fn impulse_pa_s(&self, distance_m: f64) -> f64 {
        if distance_m > self.end_m {
            return 0.0;
        }
        // The peak no nearer than where the duration is asked, so the two are of one place.
        let nearest = 0.2 * self.charge_kg.pcbrt();
        0.5 * 1000.0
            * self.peak_kpa(distance_m.max(nearest))
            * self.duration_s(distance_m.max(nearest))
    }

    /// The health a body wholly in sight loses at `distance_m`: nothing under `none_kpa` and
    /// beyond `end_m`, all of `damage` from `full_kpa` on, in a straight line between.
    pub fn damage_at(&self, distance_m: f64) -> f64 {
        if distance_m.is_nan() || distance_m > self.end_m {
            return 0.0;
        }
        let share = (self.peak_kpa(distance_m) - self.none_kpa) / (self.full_kpa - self.none_kpa);
        if share.is_finite() {
            self.damage * share.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        above(
            ctx,
            format!("{at}.charge_kg"),
            self.charge_kg,
            BURST_CHARGE_MAX_KG,
            " kilograms",
        )?;
        ctx.range(format!("{at}.damage"), self.damage, 0.0, 1.0e6, "")?;
        ctx.range(
            format!("{at}.none_kpa"),
            self.none_kpa,
            0.0,
            1.0e6,
            " kilopascals",
        )?;
        ctx.range(
            format!("{at}.full_kpa"),
            self.full_kpa,
            0.0,
            1.0e6,
            " kilopascals",
        )?;
        if self.full_kpa <= self.none_kpa {
            return Err(ctx.invalid(
                format!("{at}.full_kpa"),
                self.full_kpa,
                format!("it must be above `none_kpa`, {}", self.none_kpa),
            ));
        }
        above(
            ctx,
            format!("{at}.end_m"),
            self.end_m,
            BURST_END_MAX_M,
            " metres",
        )
    }
}

impl Fragments {
    /// The launcher whose shot one fragment is: what validates its numbers.
    fn as_launcher(&self) -> Launcher {
        Launcher {
            muzzle_velocity_mps: self.speed_mps,
            mass_kg: self.mass_kg,
            ballistic_coefficient: self.ballistic_coefficient,
            damage_per_joule: self.damage_per_joule,
            diameter_mm: self.diameter_mm,
            penetrator: self.penetrator,
            tissue_depth_m: self.tissue_depth_m,
            penetration_mm: self.penetration_mm,
            penetration_ref_mps: self.penetration_ref_mps,
            max_flight_s: self.max_flight_s,
            ..Launcher::default()
        }
    }

    fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        if self.count > BURST_FRAGMENTS_MAX {
            return Err(ctx.invalid(
                format!("{at}.count"),
                self.count,
                format!("it must be a whole number from 0 to {BURST_FRAGMENTS_MAX}"),
            ));
        }
        let named = |text: String| {
            text.replace("launcher.muzzle_velocity_mps", &format!("{at}.speed_mps"))
                .replace("launcher.", &format!("{at}."))
        };
        self.as_launcher()
            .validate(ctx)
            .map_err(|error| match error {
                WorldError::Invalid {
                    entity,
                    field,
                    value,
                    expected,
                } => WorldError::Invalid {
                    entity,
                    field: named(field),
                    value,
                    expected: named(expected),
                },
                other => other,
            })
    }
}

impl BurstSound {
    fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        ctx.range(
            format!("{at}.level_db"),
            self.level_db,
            0.0,
            200.0,
            " decibels",
        )?;
        label(ctx, format!("{at}.event"), self.event.as_deref())
    }
}

impl Burst {
    /// Checks it; `at` is where it sits (`item.fuze.burst`), so an error names
    /// `item.fuze.burst.pressure.charge_kg`.
    pub fn validate(&self, at: &str) -> Result<(), WorldError> {
        self.check(Ctx::WORLD, at)
    }

    pub(crate) fn check(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        if let Some(pressure) = &self.pressure {
            pressure.validate(ctx, &format!("{at}.pressure"))?;
        }
        if let Some(fragments) = &self.fragments {
            fragments.validate(ctx, &format!("{at}.fragments"))?;
        }
        if let Some(sound) = &self.sound {
            sound.validate(ctx, &format!("{at}.sound"))?;
        }
        label(ctx, format!("{at}.effect"), self.effect.as_deref())?;
        check_surfaces(ctx, at, &self.by_surface)
    }

    /// The effect preset it raises on a surface of `surface` ([`SURFACE_BODY`] for a
    /// character, `None` for a surface that names no material and for the air).
    pub fn effect_on(&self, surface: Option<&str>) -> Option<&str> {
        says(&self.by_surface, surface, |s| s.effect.as_deref()).or(self.effect.as_deref())
    }

    /// The sound event it plays on that surface.
    pub fn sound_event_on(&self, surface: Option<&str>) -> Option<&str> {
        says(&self.by_surface, surface, |s| s.sound_event.as_deref())
            .or_else(|| self.sound.as_ref().and_then(|s| s.event.as_deref()))
    }
}

impl Impact {
    pub(crate) fn check(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        label(ctx, format!("{at}.effect"), self.effect.as_deref())?;
        label(
            ctx,
            format!("{at}.sound_event"),
            self.sound_event.as_deref(),
        )?;
        check_surfaces(ctx, at, &self.by_surface)
    }

    /// The effect preset it raises on that surface; `None`: the engine's choice.
    pub fn effect_on(&self, surface: Option<&str>) -> Option<&str> {
        says(&self.by_surface, surface, |s| s.effect.as_deref()).or(self.effect.as_deref())
    }

    /// The sound event it plays on that surface; `None`: the window's choice.
    pub fn sound_event_on(&self, surface: Option<&str>) -> Option<&str> {
        says(&self.by_surface, surface, |s| s.sound_event.as_deref())
            .or(self.sound_event.as_deref())
    }
}

impl Fuze {
    pub(crate) fn check(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        check_span(
            ctx,
            &format!("{at}.after_s"),
            self.after_s,
            FUZE_MAX_S,
            " seconds",
        )?;
        self.burst.check(ctx, &format!("{at}.burst"))
    }
}

fn says<'a>(
    table: &'a BySurface,
    surface: Option<&str>,
    of: impl Fn(&'a SurfaceSays) -> Option<&'a str>,
) -> Option<&'a str> {
    surface.and_then(|name| table.get(name)).and_then(of)
}

fn check_surfaces(ctx: Ctx, at: &str, table: &BySurface) -> Result<(), WorldError> {
    if table.len() > BY_SURFACE_MAX {
        return Err(ctx.invalid(
            format!("{at}.by_surface"),
            format!("{} surfaces", table.len()),
            format!("it must name at most {BY_SURFACE_MAX}"),
        ));
    }
    for (name, says) in table {
        label(ctx, format!("{at}.by_surface"), Some(name))?;
        label(
            ctx,
            format!("{at}.by_surface.{name}.effect"),
            says.effect.as_deref(),
        )?;
        label(
            ctx,
            format!("{at}.by_surface.{name}.sound_event"),
            says.sound_event.as_deref(),
        )?;
    }
    Ok(())
}

/// A name of 1 to 64 characters without spaces or quotes, when there is one.
fn label(ctx: Ctx, field: String, name: Option<&str>) -> Result<(), WorldError> {
    match name {
        Some(name)
            if name.is_empty()
                || name.len() > 64
                || !name.bytes().all(|b| b.is_ascii_graphic() && b != b'"') =>
        {
            Err(ctx.invalid(
                field,
                format!("{name:?}"),
                "it must be a name of 1 to 64 characters, without spaces",
            ))
        }
        _ => Ok(()),
    }
}

/// A `[least, most]` of numbers from 0 to `max`, the least first.
pub(crate) fn check_span(
    ctx: Ctx,
    field: &str,
    span: [f64; 2],
    max: f64,
    unit: &str,
) -> Result<(), WorldError> {
    let [least, most] = span;
    ctx.range(format!("{field}[0]"), least, 0.0, max, unit)?;
    ctx.range(format!("{field}[1]"), most, 0.0, max, unit)?;
    if most < least {
        return Err(ctx.invalid(
            format!("{field}[1]"),
            most,
            format!("it is the most, and must be at least the first, {least}"),
        ));
    }
    Ok(())
}

fn above(ctx: Ctx, field: String, value: f64, max: f64, unit: &str) -> Result<(), WorldError> {
    if value.is_finite() && value > 0.0 && value <= max {
        Ok(())
    } else {
        Err(ctx.invalid(
            field,
            value,
            format!("it must be a finite number above 0 and at most {max}{unit}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn charge(charge_kg: f64) -> Pressure {
        serde_json::from_value(serde_json::json!({"charge_kg": charge_kg, "end_m": 50.0})).unwrap()
    }

    #[test]
    fn the_peak_overpressure_follows_the_published_fit() {
        // Worked out from the formula outside the engine, at Z = 1, 2, 5 and 10 m/kg^(1/3), 1 kg.
        for (z, kpa) in [(1.0, 1008.79), (2.0, 207.93), (5.0, 29.238), (10.0, 9.985)] {
            let got = charge(1.0).peak_kpa(z);
            assert!(
                (got - kpa).abs() < 0.001 * kpa,
                "Z {z}: {got} against {kpa}"
            );
        }
        // The scaling law: 8 kg at twice the distance is 1 kg.
        let (one, eight) = (charge(1.0), charge(8.0));
        for r in [0.7, 1.5, 4.0] {
            assert!((one.peak_kpa(r) - eight.peak_kpa(2.0 * r)).abs() < 1e-9 * one.peak_kpa(r));
            let ratio = eight.duration_s(2.0 * r) / one.duration_s(r);
            assert!((ratio - 2.0).abs() < 1e-9, "{ratio}");
        }
    }

    #[test]
    fn the_damage_falls_from_all_to_nothing_and_stops_at_the_end() {
        let p = Pressure {
            end_m: 3.0,
            ..charge(1.0)
        };
        assert_eq!(p.damage_at(0.0), 100.0);
        let mid = p.damage_at(1.0);
        let expected = 100.0 * (p.peak_kpa(1.0) - 207.0) / (1379.0 - 207.0);
        assert!(
            (mid - expected).abs() < 1e-9 && mid > 60.0 && mid < 75.0,
            "{mid}"
        );
        assert_eq!(p.damage_at(2.5), 0.0);
        let wide = Pressure { none_kpa: 1.0, ..p };
        assert!(wide.damage_at(2.999) > 0.0);
        assert_eq!(wide.damage_at(3.001), 0.0);
        assert_eq!(wide.impulse_pa_s(3.001), 0.0);
        let mut last = f64::INFINITY;
        for i in 0..300 {
            let r = f64::from(i) * 0.01;
            let (d, j) = (wide.damage_at(r), wide.impulse_pa_s(r));
            assert!(
                d <= last && d.is_finite() && j.is_finite() && j > 0.0,
                "{r}"
            );
            last = d;
        }
        for hostile in [f64::NAN, f64::INFINITY, -1.0] {
            assert!(wide.damage_at(hostile).is_finite());
            assert!(wide.peak_kpa(hostile).is_finite());
            assert!(wide.duration_s(hostile).is_finite());
        }
    }

    #[test]
    fn an_error_names_the_field_where_it_sits() {
        let refuse = |json: serde_json::Value, names: &str| {
            let burst: Burst = serde_json::from_value(json).unwrap();
            let e = burst.validate("item.fuze.burst").unwrap_err().to_string();
            assert!(e.contains(names), "{e}");
        };
        refuse(
            serde_json::json!({"pressure": {"charge_kg": 0, "end_m": 3}}),
            "item.fuze.burst.pressure.charge_kg",
        );
        refuse(
            serde_json::json!({"pressure": {"charge_kg": 1, "end_m": 3, "full_kpa": 10}}),
            "item.fuze.burst.pressure.full_kpa",
        );
        let chip = |key: &str, value: f64| {
            let mut f = serde_json::json!({"count": 9, "mass_kg": 0.001, "speed_mps": 900,
                "ballistic_coefficient": 20});
            f[key] = serde_json::json!(value);
            serde_json::json!({ "fragments": f })
        };
        refuse(
            chip("speed_mps", -1.0),
            "item.fuze.burst.fragments.speed_mps",
        );
        refuse(chip("mass_kg", 0.0), "item.fuze.burst.fragments.mass_kg");
        let mut many = chip("mass_kg", 0.001);
        many["fragments"]["count"] = serde_json::json!(513);
        refuse(many, "item.fuze.burst.fragments.count");
        refuse(
            serde_json::json!({"effect": "a b"}),
            "item.fuze.burst.effect",
        );
        refuse(
            serde_json::json!({"by_surface": {"steel": {"sound_event": ""}}}),
            "by_surface.steel.sound_event",
        );
        refuse(
            serde_json::json!({"sound": {"level_db": 300}}),
            "item.fuze.burst.sound.level_db",
        );
    }

    #[test]
    fn a_round_and_an_item_name_what_is_wrong_with_theirs() {
        let round = |more: serde_json::Value| {
            let mut card = serde_json::json!({"id": "shell", "name": "a shell",
                "calibre": "wide", "muzzle_velocity_mps": 100, "mass_kg": 0.2,
                "ballistic_coefficient": 500});
            for (key, value) in more.as_object().unwrap() {
                card[key] = value.clone();
            }
            serde_json::from_value::<crate::Ammo>(card)
                .unwrap()
                .validate()
        };
        round(serde_json::json!({"burst": {}, "arm_m": [10, 20]})).unwrap();
        round(serde_json::json!({"impact": {"effect": "dust"}})).unwrap();
        for (more, names) in [
            (serde_json::json!({"arm_m": [10, 20]}), "arm_m"),
            (serde_json::json!({"burst": {}, "arm_m": [20, 10]}), "arm_m"),
            (serde_json::json!({"burst": {}, "arm_m": [-1, 10]}), "arm_m"),
            (serde_json::json!({"burst": {}, "fires": "blank"}), "burst"),
            (serde_json::json!({"impact": {}, "fires": "none"}), "impact"),
        ] {
            let e = round(more).unwrap_err().to_string();
            assert!(e.contains(names), "{e}");
        }
        let item = |more: serde_json::Value| {
            let item: crate::Component = serde_json::from_value(more).unwrap();
            let mut w = crate::World::new("items", 1);
            w.add_entity(crate::EntityDraft {
                name: "Charge".into(),
                components: vec![item],
                ..crate::EntityDraft::default()
            })
        };
        item(serde_json::json!({"type": "item", "fuze": {"after_s": [3, 5], "burst": {}}}))
            .unwrap();
        for (more, names) in [
            (
                serde_json::json!({"type": "item", "fuze": {"after_s": [5, 3], "burst": {}}}),
                "fuze.after_s",
            ),
            (
                serde_json::json!({"type": "item", "stack_max": 5,
                    "fuze": {"after_s": [3, 5], "burst": {}}}),
                "item.stack_max",
            ),
        ] {
            let e = item(more).unwrap_err().to_string();
            assert!(e.contains(names), "{e}");
        }
    }

    #[test]
    fn a_surface_speaks_before_the_burst() {
        let burst: Burst = serde_json::from_value(serde_json::json!({
            "effect": "flash", "sound": {"level_db": 170, "event": "bang"},
            "by_surface": {"steel": {"effect": "sparks"}, "body": {"sound_event": "thud"}}
        }))
        .unwrap();
        assert_eq!(burst.effect_on(None), Some("flash"));
        assert_eq!(burst.effect_on(Some("steel")), Some("sparks"));
        assert_eq!(burst.effect_on(Some("body")), Some("flash"));
        assert_eq!(burst.sound_event_on(Some("body")), Some("thud"));
        assert_eq!(burst.sound_event_on(Some("wood")), Some("bang"));
        let text = serde_json::to_string(&burst).unwrap();
        assert_eq!(serde_json::from_str::<Burst>(&text).unwrap(), burst);
    }
}
