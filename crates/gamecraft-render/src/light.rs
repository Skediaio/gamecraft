//! The environment as light: exposure, haze, clouds and wind, in plain numbers (no GPU).
//!
//! The exposure follows VisionCraft's studio (`apps/visioncraft/src/studio.rs`: `auto_ev`,
//! `look_grade`, `haze_extinction`, `MIST_EV`), and the daylight illuminance its sun module
//! (`crates/visioncraft-core/src/sun.rs`: `daylight_lux`, `usno_atmos`, after USNO Circular
//! 171), ported to the inputs GameCraft has (the "natural" look). The world's `light`
//! components become point lights here ([`spots`]), and lamps change the exposure as
//! VisionCraft's studio does it ([`lamp_ev`]). The environment's `exposure` ([`exposure_ev`])
//! and a picture's own are stops on top of the automatic exposure ([`automatic_ev`]), as the
//! studio's exposure compensation and `view.render`'s `exposure_offset_ev` are.
//!
//! The night is here too (`design/clock.md`): the moon as the renderer takes it
//! ([`moon_light`]), the turn of the stars ([`star_rotation`], [`stars`]), and the exposure of a
//! dark night ([`scene_ev`]), which follows the moon and the lamps near the eye, each metered by
//! what it lights ([`lamp_lux`]), and adapts as an eye does ([`adapt_exposure`]).

use gamecraft_math::{DQuat, DVec3, Portable, deg_to_rad, yaw_forward};
use gamecraft_world::{Entity, Environment};
use visioncraft_render as vc;

/// Cloud cover above which the layer is a closed grey overcast.
pub(crate) const OVERCAST_COVER: f64 = 0.85;
/// Stops a photographer opens up in a thick mist (scaled by the mist, 0 to 1). From
/// VisionCraft's `studio.rs` (`MIST_EV`).
const MIST_EV: f64 = 1.0;
/// The night sky's light on open ground (lux) the renderer always adds: its night floor plus
/// starlight. From VisionCraft's `studio.rs` (`NIGHT_SKY_LUX`) and `sun.rs` (`STARLIGHT_LUX`).
const NIGHT_SKY_LUX: f64 = 0.0575 + 0.0005;
/// The height over which the haze's aerosol thins by e, metres (`studio.rs`).
pub(crate) const AEROSOL_HEIGHT_M: f64 = 1200.0;
/// The haze's turbidity: a clear day (Preetham et al. 1999), as VisionCraft's default.
const HAZE_TURBIDITY: f64 = 2.5;
/// How gusty the wind is (VisionCraft's `Wind::gustiness`, 0 to 1).
pub(crate) const WIND_GUSTINESS: f64 = 0.5;
/// Gust patches travelling downwind (VisionCraft's `Wind::gusts`, 0 to 1).
pub(crate) const WIND_GUSTS: f64 = 0.4;

/// USNO Circular 171's clear-sky factor for an apparent altitude in degrees: direct light
/// through the air mass of a curved atmosphere plus scattered light, which carries on below
/// the horizon as twilight. Ported from VisionCraft's `crates/visioncraft-core/src/sun.rs`.
fn usno_atmos(altitude_deg: f64) -> f64 {
    const X: f64 = 753.66156;
    let h = altitude_deg.to_radians();
    let u = h.sin();
    let s = (X * h.cos() / (X + 1.0)).asin();
    let m = X * (s.cos() - u) + s.cos();
    ((-0.21 * m).exp() * u
        + 0.0289 * (-0.042 * m).exp() * (1.0 + (altitude_deg + 90.0) * u / 57.29577951))
        .max(0.0)
}

/// Illuminance (lux) on open level ground from the sun and the clear sky, for the sun's
/// elevation in degrees: about 100 klx at 60 degrees, 760 lux at sunset, 3 lux at -6.
/// Ported from VisionCraft's `crates/visioncraft-core/src/sun.rs`.
pub(crate) fn daylight_lux(elevation_deg: f64) -> f64 {
    133_775.0 * usno_atmos(elevation_deg)
}

/// Automatic exposure (EV100, lower is brighter) for the sun's elevation: noon 15, 13.5 with
/// the sun at 10 degrees; lower, it follows the light on open ground as an incident meter
/// reads it (EV = log2(E / 2.5)), kept darker than the meter's mid grey the less light there
/// is (1 stop at sunset, 2 at the end of civil twilight, about 3.4 on a moonless night), never
/// brighter than EV -2.5. Ported from VisionCraft's `apps/visioncraft/src/studio.rs`
/// (`auto_ev`) without the moon and the garden lamps. The night sky's floor of light is under
/// it ([`NIGHT_SKY_LUX`]), as in the studio. Tests only: the scene's exposure goes through
/// [`scene_ev`].
#[cfg(test)]
pub(crate) fn auto_ev(elevation_deg: f64) -> f64 {
    auto_ev_of(elevation_deg, NIGHT_SKY_LUX)
}

/// [`auto_ev`] with the night sky's floor replaced by `floor_lux`: 0 in a dark night, where
/// the curve falls through the twilight until the rows of the night take over ([`scene_ev`]).
fn auto_ev_of(elevation_deg: f64, floor_lux: f64) -> f64 {
    let e = elevation_deg;
    if !e.is_finite() {
        return 15.0;
    }
    if e >= 45.0 {
        return 15.0;
    }
    if e >= 10.0 {
        return 13.5 + 1.5 * (e - 10.0) / 35.0;
    }
    let lux = daylight_lux(e) + floor_lux;
    let metered = (lux / 2.5).log2();
    // Stops darker than the meter, by log10(lux).
    const DARKER: [(f64, f64); 6] = [
        (-1.5, 3.6),
        (-0.5, 2.6),
        (0.48, 2.0),
        (1.39, 1.5),
        (2.88, 1.0),
        (4.045, 1.39),
    ];
    let (first, last) = (DARKER.first(), DARKER.last());
    let (Some(&(l_min, _)), Some(&(l_max, d_max))) = (first, last) else {
        return metered.max(-2.5);
    };
    let l = lux.log10().clamp(l_min, l_max);
    let darker = DARKER
        .windows(2)
        .find_map(|w| match *w {
            [(l0, d0), (l1, d1)] if l <= l1 => Some(d0 + (d1 - d0) * (l - l0) / (l1 - l0)),
            _ => None,
        })
        .unwrap_or(d_max);
    let ev = metered + darker;
    // Without the floor the curve falls on through the night, to where the rows of a dark
    // night take over (`scene_ev`); with it, it stops at the moonless night's.
    if floor_lux > 0.0 { ev.max(-2.5) } else { ev }
}

/// The "natural" look's daylight lift in stops (a camera meters an average scene to mid grey,
/// brighter than the sky's saturation-based exposure), fading out below 20 degrees of sun.
/// From VisionCraft's `studio.rs` (`look_grade`, `Look::Natural`).
fn natural_lift(elevation_deg: f64) -> f64 {
    1.2 * (elevation_deg / 20.0).clamp(0.0, 1.0)
}

/// The natural look's contrast power and saturation (`studio.rs`, `look_grade`).
pub(crate) const NATURAL_GRADE: (f32, f32) = (1.1, 1.2);

/// The stops a photographer keeps the picture darker when lamps shine: 2 in the blue hour (the
/// sky keeps a deep blue and the lamps glow), 0.8 in full night (the lamps' pools carry the
/// picture), none by day. Ported from VisionCraft's `apps/visioncraft/src/studio.rs`
/// (`auto_ev` with `lamps`).
pub(crate) fn lamp_ev(elevation_deg: f64) -> f64 {
    let e = elevation_deg;
    if !e.is_finite() {
        return 0.0;
    }
    let dusk = ((2.0 - e) / 4.0).clamp(0.0, 1.0);
    let night = ((-e - 9.0) / 3.0).clamp(0.0, 1.0);
    dusk * (2.0 - 1.2 * night)
}

/// EV100 of a night lit by a full moon: the ground reads from here, 54/255 of the display on
/// open ground (VisionCraft's `set_exposure`). An ESTIMATE of what a game shows, not a meter's.
pub(crate) const FULL_MOON_EV: f64 = -3.0;
/// Stops of exposure a stop of the moon's light moves in a dark night: 0.29, so that a quarter
/// moon, an eleventh of the full moon's light at these magnitudes, is a stop darker (EV -4,
/// where its ground still reads, 7/255) and not the three and a half a meter would give. The
/// eye's brightness at these levels is compressed, as is the display's.
const MOON_EV_PER_STOP: f64 = 0.29;
/// The darkest the moon's rows go, from about a quarter moon down to a crescent: below EV -4
/// the stars of the field grow into a grey veil (VisionCraft's `set_exposure`: below -5).
pub(crate) const CRESCENT_EV: f64 = -4.0;
/// EV100 of a moonless dark night: black but for the stars, which show as points from here.
pub(crate) const STARLIT_EV: f64 = -2.5;
/// The exposure at noon ([`auto_ev`]), the brightest a lamp at the eye can ask for.
const NOON_EV: f64 = 15.0;
/// The sun's elevation at the end of civil twilight, degrees: a sky of about 3 lux, in which
/// the first stars show.
const STARS_NONE_DEG: f64 = -6.0;
/// The sun's elevation at the end of astronomical twilight, degrees: the sky about 0.005 lux,
/// every star that is going to show has.
const STARS_FULL_DEG: f64 = -18.0;
/// A point light is metered by the ground it lights this far from it, never nearer to the
/// eye, metres: a lantern in the hand lights the ground a pace or two ahead of it, not the eye
/// (a 60 cd lantern 0.8 m away would be 94 lux at the eye, EV 5, and black out everything but
/// its own pool). A lamp further away is metered by its distance from the eye: the light of
/// what it lights reaches the eye from further off.
pub(crate) const LAMP_METER_NEAR_M: f64 = 2.0;
/// The cosine of the ground's angle to a point light a metre up and two paces away
/// (`LAMP_METER_NEAR_M`), 1 over the square root of 5: the ground faces the sky, not the lamp,
/// so it gets 0.447 of the light a surface facing the lamp would.
pub(crate) const LAMP_METER_GRASS_COS: f64 = 0.447_213_595_499_957_9;
/// The reflectance of the ground a point light is metered on: dark grass and soil (the
/// renderer's ground is 10 to 27 %). An ESTIMATE of what a night's ground is.
pub(crate) const LAMP_METER_GROUND_ALBEDO: f64 = 0.12;
/// A spot is metered by what its beam lights this far along it, metres: a doorway across the
/// street, the far wall of a room. Its beam lights what the eye looks at along it.
pub(crate) const SPOT_METER_M: f64 = 10.0;
/// The reflectance of the surface a spot is metered on, facing its beam: a wall, a road, the
/// side of a vehicle. An ESTIMATE.
pub(crate) const SPOT_METER_ALBEDO: f64 = 0.3;
/// The reflectance of the card a light is metered as, as every row of the exposure is: the
/// photographer's grey card (EV `log2(E / 2.5)` reads a card of 18 % facing the light as mid
/// grey).
const GREY_CARD: f64 = 0.18;

/// The moon as the renderer takes it (`visioncraft_render::sky::Moon`), in plain numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MoonLight {
    /// Unit vector from the ground towards the moon, world axes.
    pub direction: [f64; 3],
    /// Lit fraction of the disc, 0 (new) to 1 (full).
    pub illuminated: f64,
    /// Whether the lit part grows night by night.
    pub waxing: bool,
    /// Illuminance on open ground (lux) at the moon's elevation ([`moon_lux`]).
    pub lux: f64,
}

/// The moon of the world's sky for the renderer ([`Environment::moon`]): `None` below the
/// horizon, or when its numbers are not finite.
pub(crate) fn moon_light(env: &Environment) -> Option<MoonLight> {
    let moon = env.moon();
    let lux = moon_lux(moon.illuminated, moon.elevation_deg);
    let finite = lux > 0.0 && moon.direction.iter().all(|v| v.is_finite());
    (moon.above_horizon && finite).then_some(MoonLight {
        direction: moon.direction,
        illuminated: moon.illuminated,
        waxing: moon.waxing,
        lux,
    })
}

/// Illuminance on open ground (lux) from the moon whose disc is lit `illuminated` (0 new, 1
/// full) at `elevation_deg`: VisionCraft's `sky::moon_illuminance` (the visual magnitude of the
/// moon at its phase as illuminance outside the atmosphere, about 0.27 lux for a full moon)
/// through the same clear air as the sun's light at that elevation (`sky::Sun::from_angles`:
/// Kasten & Young's air mass and the optical depths of a clear day: 0.84 of the zenith at 30
/// degrees, 0.46 at 10, 0.056 at 2), relative to the air at the zenith, so that at the zenith
/// it is `moon_illuminance` itself; nothing at or below the horizon, and 0 for a number that
/// is not one.
pub(crate) fn moon_lux(illuminated: f64, elevation_deg: f64) -> f64 {
    if !(illuminated.is_finite() && elevation_deg.is_finite()) {
        return 0.0;
    }
    let lit = illuminated.clamp(0.0, 1.0);
    let through = |elevation: f32| f64::from(vc::sky::Sun::from_angles(0.0, elevation).illuminance);
    let zenith = through(90.0);
    if zenith <= 0.0 {
        return 0.0;
    }
    f64::from(vc::moon_illuminance(lit as f32)) * through(elevation_deg.clamp(-90.0, 90.0) as f32)
        / zenith
}

/// How bright the star field is drawn, 0 (none) to 1 (all), for the sun's elevation: none down
/// to the end of civil twilight ([`STARS_NONE_DEG`]), all from the end of astronomical twilight
/// ([`STARS_FULL_DEG`]), and a smooth step in between (half at the end of nautical twilight).
/// The exposure hides the rest, as a real sky does.
pub(crate) fn star_brightness(sun_elevation_deg: f64) -> f64 {
    if !sun_elevation_deg.is_finite() {
        return 0.0;
    }
    let t =
        ((STARS_NONE_DEG - sun_elevation_deg) / (STARS_NONE_DEG - STARS_FULL_DEG)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The turn that shows the star field of a place at a moment: the celestial pole (over north,
/// raised by the latitude) shows the field's pole star, and about that pole the field has
/// turned by the local sidereal time, so that a star rises in the east (+X) and sets in the
/// west as the time grows. VisionCraft shows, in a world direction `d`, the field's star at
/// `rotation * d`; so this is a turn of the field's pole onto the celestial pole, then one
/// about the world's up by the sidereal angle. A number that is not one keeps the field as
/// drawn (the identity).
pub(crate) fn star_rotation(latitude_deg: f64, sidereal_deg: f64) -> DQuat {
    if !(latitude_deg.is_finite() && sidereal_deg.is_finite()) {
        return DQuat::IDENTITY;
    }
    let (sin_lat, cos_lat) = deg_to_rad(latitude_deg.clamp(-90.0, 90.0)).psin_cos();
    let pole = DVec3::new(0.0, sin_lat, -cos_lat).normalize_or(DVec3::Y);
    DQuat::from_rotation_y(deg_to_rad(sidereal_deg)) * DQuat::from_rotation_arc(pole, DVec3::Y)
}

/// How the star field is drawn: its brightness (0 none, 1 all) and the turn given it
/// ([`star_rotation`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stars {
    pub brightness: f64,
    pub rotation: DQuat,
}

/// The stars of the world's sky. A world whose clock runs has the sky of its time and place,
/// turned with the local sidereal time and out from civil twilight on ([`star_brightness`]).
/// A world without a clock keeps the field as it was always drawn: fixed to the world axes,
/// brightness 1 (the day sky and the exposure hide it).
pub(crate) fn stars(env: &Environment) -> Stars {
    if !env.clock_runs() {
        return Stars {
            brightness: 1.0,
            rotation: DQuat::IDENTITY,
        };
    }
    Stars {
        brightness: star_brightness(env.sun().elevation_deg),
        rotation: star_rotation(env.latitude_deg, env.sidereal_rotation()),
    }
}

/// The light of the world's lamps at `eye` as the eye reads what they light, in lux on the
/// meter's grey card: what each lamp puts on the surface the eye reads, at the lamp's
/// metering distance, by that surface's angle and reflectance, from no nearer than that
/// distance to the eye:
///
///- a point light ([`Spot::cone`] `None`) lights the ground: a 12 % ground ([`LAMP_METER_GROUND_ALBEDO`])
///  two paces from a lamp a metre up, at the ground's grazing angle ([`LAMP_METER_GRASS_COS`]).
///  A 60 cd lantern in the hand is 15 lux on a card facing it at 2 m, and 4.5 lux as the eye
///  reads the ground there: EV 0.8, where its pool reads and the night beyond is black (by the
///  card's 15 lux, EV 2.6, the pool was two metres wide and the picture black);
///- a spot lights what its beam falls on, facing it ([`SPOT_METER_M`], [`SPOT_METER_ALBEDO`]):
///  its candela along the beam over the square of 10 m, as a 30 % surface reads. A weapon
///  light of 65 lm in an 8 degree cone is 8500 cd, 85 lux at 10 m and 141 as that surface
///  reads: EV 5.8, where the hot spot at 10 m is about mid grey. It is read where its beam
///  lands, 10 m along it: as far ahead of the eye for one carried, and for one standing
///  further off by the eye's distance to that place, as a lit patch takes less of the view.
///
/// A light is counted while what it lights is within its range of the eye. A light whose
/// candela, position or direction, or the eye, is not finite is left out; so is none at all.
pub(crate) fn lamp_lux(spots: &[Spot], eye: DVec3) -> f64 {
    if !eye.is_finite() {
        return 0.0;
    }
    spots
        .iter()
        .filter(|s| s.position.iter().all(|v| v.is_finite()) && s.candela.is_finite())
        .filter_map(|s| {
            let from_lamp = eye - DVec3::from_array(s.position);
            let (distance, near, reaching) = match s.cone {
                Some((direction, _)) => (
                    (from_lamp - DVec3::from_array(direction) * SPOT_METER_M).length(),
                    SPOT_METER_M,
                    SPOT_METER_ALBEDO / GREY_CARD,
                ),
                None => (
                    from_lamp.length(),
                    LAMP_METER_NEAR_M,
                    LAMP_METER_GRASS_COS * LAMP_METER_GROUND_ALBEDO / GREY_CARD,
                ),
            };
            let metered = distance.max(near);
            (metered.is_finite() && metered <= s.range_m)
                .then_some(s.candela.max(0.0) / (metered * metered) * reaching)
        })
        .filter(|lux| lux.is_finite())
        .sum()
}

/// The exposure (EV100) a lamp's light at the eye asks for, in lux ([`lamp_lux`]): what an
/// incident meter reads of it, log2(E / 2.5), at most the noon exposure; without bound (minus
/// infinity) with no light, so that [`scene_ev`] is the scene's own.
pub(crate) fn lamp_meter_ev(lux: f64) -> f64 {
    if !(lux.is_finite() && lux > 0.0) {
        return f64::NEG_INFINITY;
    }
    (lux / 2.5).log2().min(NOON_EV)
}

/// The moon's row of a dark night: [`FULL_MOON_EV`] for the full moon at the zenith, a stop
/// darker at the quarter ([`MOON_EV_PER_STOP`]) and no darker than [`CRESCENT_EV`]; without
/// light, the starlit sky's row.
pub(crate) fn moon_ev_row(lux: f64) -> f64 {
    if !(lux.is_finite() && lux > 0.0) {
        return STARLIT_EV;
    }
    (FULL_MOON_EV + MOON_EV_PER_STOP * (lux / moon_lux(1.0, 90.0)).log2()).max(CRESCENT_EV)
}

/// The exposure (EV100) a scene asks for, before the eye's adaptation and the world's or a
/// picture's stops, for the sun at `sun_elevation_deg`, a mist of 0 to 1 and a moon of `lux`
/// on open ground (`None`: none up):
///
///- By day and in twilight the sun's curve ([`auto_ev`]), less the natural look's lift, and
///  where lamps shine kept darker for their pools as before ([`lamp_ev`]).
///- A world whose night is not dark keeps that curve at night, the sky's floor under it, moon
///  or not: the look it always had, with the moon's light added.
///- A dark night ([`Environment::night_is_dark`]): the sky's floor is gone, the sun's curve
///  falls through the twilight and the night's rows take over where it drops below them, about
///  10 degrees under: the moon's row when the moon is above the horizon ([`moon_ev_row`]), else
///  the starlit sky's ([`STARLIT_EV`]).
///- A lamp's light at the eye ([`lamp_lux`], [`lamp_meter_ev`]) is metered as it is and wins where it
///  is more than the scene's own row; a lamp far away leaves the rows as they are.
///- Mist opens the exposure by [`MIST_EV`] stops, everywhere.
pub(crate) fn scene_ev(
    sun_elevation_deg: f64,
    mist: f64,
    dark: bool,
    lux: Option<f64>,
    lamp_at_eye: f64,
    lamps: bool,
) -> f64 {
    let elevation = sun_elevation_deg;
    let sun = auto_ev_of(elevation, if dark { 0.0 } else { NIGHT_SKY_LUX });
    let night = if dark {
        moon_ev_row(lux.unwrap_or(0.0))
    } else {
        f64::NEG_INFINITY
    };
    let scene = if lamps {
        sun.max(night) + lamp_ev(elevation)
    } else {
        sun.max(night)
    };
    scene.max(lamp_meter_ev(lamp_at_eye)) - natural_lift(elevation) - MIST_EV * mist.clamp(0.0, 1.0)
}

/// The automatic exposure (EV100) of an environment at the moment of its sky, before any
/// stops: [`scene_ev`] for the world's sun, moon and dark night, with the light of the world's
/// lamps at the eye (`lamp_at_eye`, 0 without a metre of it) and `lamps` shining somewhere. A
/// picture's own exposure compensation is taken off it, in place of the world's.
pub(crate) fn automatic_ev(
    env: &Environment,
    moon: Option<&MoonLight>,
    lamp_at_eye: f64,
    lamps: bool,
) -> f64 {
    scene_ev(
        env.sun().elevation_deg,
        env.mist,
        env.night_is_dark(),
        moon.map(|m| m.lux),
        lamp_at_eye,
        lamps,
    )
}

/// The exposure (EV100) for an environment at the moment of its sky, with the light of the
/// world's lamps at the eye (`lamp_at_eye` in lux, 0 without a metre of it): the automatic
/// exposure ([`scene_ev`]) and the environment's `exposure` in stops on top (a stop brighter
/// is an EV lower).
pub(crate) fn exposure_at(
    env: &Environment,
    moon: Option<&MoonLight>,
    lamp_at_eye: f64,
    lamps: bool,
) -> f64 {
    automatic_ev(env, moon, lamp_at_eye, lamps) - env.exposure
}

/// The exposure (EV100) for an environment without a lamp at the eye: [`exposure_at`] with no
/// lamp metered.
pub(crate) fn exposure_ev(env: &Environment, lamps: bool) -> f64 {
    exposure_at(env, moon_light(env).as_ref(), 0.0, lamps)
}

/// The half-life of the eye's adaptation to darkness, seconds of the picture's clock: stepping
/// from a lit room into the night, half the way in 3 s, all of it in about 15. An ESTIMATE:
/// a real eye takes minutes, which a game does not wait for.
pub(crate) const DARK_HALF_LIFE_S: f64 = 3.0;
/// The half-life of the eye's adaptation to light, seconds: out of the dark into the sun, half
/// the way in a quarter of a second. An ESTIMATE.
pub(crate) const LIGHT_HALF_LIFE_S: f64 = 0.25;
/// The longest step of the clock the adaptation counts: after a pause the eye has had its
/// time.
const ADAPT_DT_MAX_S: f64 = 60.0;

/// The exposure (EV100) of a view that was at `ev` and has been in the light of `target` for
/// `dt_s` seconds of the clock: an exponential approach with the half-life of the way it goes,
/// slow into the dark (the EV falls) and fast into the light ([`DARK_HALF_LIFE_S`],
/// [`LIGHT_HALF_LIFE_S`]). A clock that stands still or runs backwards adapts nothing; a view
/// that had no exposure yet takes the target; a number that is not one never spreads.
pub(crate) fn adapt_exposure(ev: f64, target: f64, dt_s: f64) -> f64 {
    if !target.is_finite() {
        return if ev.is_finite() { ev } else { NOON_EV };
    }
    if !ev.is_finite() {
        return target;
    }
    let half_life = if target > ev {
        LIGHT_HALF_LIFE_S
    } else {
        DARK_HALF_LIFE_S
    };
    let dt = if dt_s.is_finite() {
        dt_s.clamp(0.0, ADAPT_DT_MAX_S)
    } else {
        0.0
    };
    let share = 1.0 - (-std::f64::consts::LN_2 * dt / half_life).exp();
    ev + (target - ev) * share
}

/// A lantern carried by a character hangs at this share of its height (about a hand's height).
pub(crate) const HAND_HEIGHT_SHARE: f64 = 0.55;
/// A spot carried by a character (a flashlight) sits at this share of its height: the eyes of
/// a standing figure are at about 93 percent of its height.
pub(crate) const EYE_HEIGHT_SHARE: f64 = 0.93;
/// How far beyond the body's radius a carried lantern hangs, at the right hand, metres: outside
/// the body, so it lights the body and the ground instead of shining from inside it.
const HAND_REACH_M: f64 = 0.15;
/// How far over the top of an entity's shape its light sits, metres: clear of the top face, so
/// the shape's top is lit and the light is not inside it.
const OVER_TOP_M: f64 = 0.25;
/// The height over its base of a light on an entity without a shape or a body, metres.
const BARE_LIGHT_HEIGHT_M: f64 = 1.0;

/// A light ready for the renderer, in plain numbers: a point light, or a spot with its cone.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spot {
    /// Where it shines from, metres.
    pub position: [f64; 3],
    /// Linear RGB.
    pub color: [f32; 3],
    /// Luminous intensity, candela: along the middle of a spot's beam, any way for a point
    /// light. What the exposure meters a lamp by ([`lamp_lux`]).
    pub candela: f64,
    /// Luminous flux, lumens, as the renderer takes it: for a point light the candela over the
    /// full sphere (4 pi), for a spot over its cone ([`spot_of`]).
    pub lumens: f64,
    /// Where it has faded to nothing, metres.
    pub range_m: f64,
    /// A spot: where it points (a unit vector) and the full angle of its cone, degrees. `None`:
    /// a point light, shining every way.
    pub cone: Option<([f64; 3], f64)>,
}

/// Whether the entity's light shines while the world plays, and where a character's look
/// points: the simulation's word over the `light` component's `on` ([`crate::WorldRenderer::set_lamps`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Whether it shines: the simulation's word, `None` the component's own `on`.
    pub on: Option<bool>,
    /// The unit vector of the look of the character carrying it: a spot on a character points
    /// that way. `None`: the entity's facing, level.
    pub look: Option<[f64; 3]>,
}

/// Every `light` component of `world` that is on, in entity order, as the document has them
/// (see [`spot_of`]).
#[cfg(test)]
pub(crate) fn spots(world: &gamecraft_world::World) -> Vec<Spot> {
    world
        .entities()
        .filter_map(|e| spot_of(e, None, None))
        .collect()
}

/// The light of one entity as the document and the running world have it: `None` without a
/// `light` component, when it is off (the lamp `lamp` says, else the component's `on`) or its
/// position is not finite. A lantern at hand height beside a character (it moves with it),
/// `offset_m` from the entity where the component says, over the top of a shape, else a metre
/// over the entity's base. With a `cone_deg` it is a spot along the character's look (the
/// lamp's `look`, else the entity's facing, level).
pub(crate) fn spot_of(e: &Entity, lamp: Option<&Lamp>, look: Option<[f64; 3]>) -> Option<Spot> {
    let light = e.light()?;
    let on = lamp.and_then(|l| l.on).unwrap_or(light.on);
    if !on {
        return None;
    }
    let position = light_position(e, light);
    if !position.is_finite() {
        return None;
    }
    let cone = light.cone_deg.map(|cone| {
        let look = look
            .or_else(|| lamp.and_then(|l| l.look))
            .filter(|v| v.iter().all(|c| c.is_finite()))
            .map(DVec3::from_array)
            .filter(|v| v.length() > 1e-9)
            .map_or_else(|| level_facing(e.rotation_y_deg), |v| v.normalize());
        (look.to_array(), cone)
    });
    Some(Spot {
        position: position.to_array(),
        color: light.color,
        candela: light.candela(),
        lumens: light.flux_lm(),
        range_m: light.range_m,
        cone,
    })
}

/// The candela of the light an echo's surface is shown with when the echo comes back at the
/// threshold of hearing (40 dB at the ear): a faint glow, a few thousandths of a candle, so a
/// ring of 50 surfaces lights the walls it came back from as a pale shimmer and not as a lamp
/// (measured in a closed room on the darkest night, to which the eye is wide open: 32
/// folded lights of 2 cd read as daylight, of 0.25 cd as a lit hall).
pub(crate) const ECHO_CANDELA_AT_THRESHOLD_DB: f64 = 0.02;
/// The level an echo comes back at that [`ECHO_CANDELA_AT_THRESHOLD_DB`] is for, decibels.
pub(crate) const ECHO_THRESHOLD_DB: f64 = 40.0;
/// The most the light of an echo's surface has, candela, however loud the sound was and
/// however many surfaces fold into one light.
pub(crate) const ECHO_CANDELA_MAX: f64 = 0.5;
/// How far the light of an echo's surface reaches, metres.
pub(crate) const ECHO_RANGE_M: f64 = 5.0;
/// How far off its surface the light of an echo stands, metres: outside the wall it is on.
const ECHO_OFF_SURFACE_M: f64 = 0.08;
/// Surfaces an echo found within this of each other light as one, metres: the rays of one
/// sound that meet the same stretch of wall give one light of their sum (at most
/// [`ECHO_CANDELA_MAX`]), so a ring does not ask for more lights than a cell of the renderer
/// holds.
pub(crate) const ECHO_MERGE_M: f64 = 1.0;

/// The light a surface an echo came back from is shown with at `tick`
/// ([`gamecraft_sim::sound::Reveal`]; [`WorldRenderer::set_reveals`](crate::WorldRenderer::set_reveals)):
/// a point light just off the surface, where the sound met it, in the sound's colour, twice
/// as strong for every 10 dB the echo came back over the threshold and at most
/// [`ECHO_CANDELA_MAX`], times [`Reveal::share`](gamecraft_sim::sound::Reveal::share): found
/// whole, fading straight out to nothing.
pub(crate) fn echo_spot(reveal: gamecraft_sim::sound::Reveal, tick: u64) -> Spot {
    let [x, y, z] = reveal.point;
    let [nx, ny, nz] = reveal.normal;
    let decades = ((reveal.level_db - ECHO_THRESHOLD_DB) / 10.0).floor();
    let candela = (ECHO_CANDELA_AT_THRESHOLD_DB * 2.0_f64.ppowi(decades as i32))
        .clamp(0.0, ECHO_CANDELA_MAX)
        * reveal.share(tick);
    Spot {
        position: [
            x + nx * ECHO_OFF_SURFACE_M,
            y + ny * ECHO_OFF_SURFACE_M,
            z + nz * ECHO_OFF_SURFACE_M,
        ],
        color: reveal.color,
        candela,
        lumens: candela * std::f64::consts::TAU * 2.0,
        range_m: ECHO_RANGE_M,
        cone: None,
    }
}

/// The lights the surfaces an echo found are shown with, at most this many over a picture:
/// a renderer keeps a count of lights per cell of its own, and a ring in a small room finds
/// more surfaces than that.
pub(crate) const ECHO_LIGHTS_MAX: usize = 32;

/// The lights of the surfaces an echo found ([`echo_spot`]) folded into at most
/// [`ECHO_LIGHTS_MAX`]: those within [`ECHO_MERGE_M`] of each other light as one (their
/// positions by their strengths, the sum of their candela up to [`ECHO_CANDELA_MAX`]); where
/// that still leaves more than the most, the stretch within which they fold grows until it
/// does not.
pub(crate) fn merge_echoes(spots: Vec<Spot>) -> Vec<Spot> {
    if spots.len() <= ECHO_LIGHTS_MAX {
        return spots;
    }
    let mut stretch = ECHO_MERGE_M;
    loop {
        let folded = fold_within(&spots, stretch);
        if folded.len() <= ECHO_LIGHTS_MAX || stretch > 64.0 {
            return folded;
        }
        stretch *= 1.5;
    }
}

/// `spots` with those in the same cell of a grid of `stretch` metres folded into one.
fn fold_within(spots: &[Spot], stretch: f64) -> Vec<Spot> {
    let mut out: Vec<([i64; 3], Spot)> = Vec::new();
    for spot in spots.iter().cloned() {
        let key: [i64; 3] = spot.position.map(|c| (c / stretch).floor() as i64);
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, kept)) => {
                // The folded light shines from between the two, by their strengths.
                let total = kept.candela + spot.candela;
                if total > 0.0 {
                    let (a, b) = (kept.candela, spot.candela);
                    let between: Vec<f64> = kept
                        .position
                        .iter()
                        .zip(spot.position.iter())
                        .map(|(k, s)| (k * a + s * b) / total)
                        .collect();
                    for (at, c) in kept.position.iter_mut().zip(between) {
                        *at = c;
                    }
                }
                kept.candela = total.min(ECHO_CANDELA_MAX);
                kept.lumens = kept.candela * std::f64::consts::TAU * 2.0;
            }
            None => out.push((key, spot)),
        }
    }
    out.into_iter().map(|(_, spot)| spot).collect()
}

/// The unit vector of a facing, degrees counter-clockwise from north, level.
fn level_facing(yaw_deg: f64) -> DVec3 {
    let f = yaw_forward(yaw_deg);
    DVec3::new(f.x, 0.0, f.z).normalize()
}

/// Where an entity's light shines from: `offset_m` from the entity's position in its own axes
/// (x right, y up, -z forward) where the component says so (a spot on a character sits at its
/// eye height over its feet when it names no offset); else a lantern at hand height beside a
/// character, over the top of a shape, a metre over the base.
fn light_position(e: &Entity, light: &gamecraft_world::Light) -> DVec3 {
    let base = DVec3::from_array(e.position);
    if let Some(offset) = light.offset_m {
        // Right of the facing: the facing turned a quarter clockwise seen from above.
        let right = yaw_forward(e.rotation_y_deg - 90.0);
        let forward = yaw_forward(e.rotation_y_deg);
        return base + right * offset[0] + DVec3::Y * offset[1] - forward * offset[2];
    }
    if light.is_spot()
        && let Some(c) = e.character()
    {
        // The eyes of a standing character, over its feet.
        return base + DVec3::Y * c.height_m * EYE_HEIGHT_SHARE;
    }
    if let Some(c) = e.character() {
        // Right of the facing: the facing turned a quarter clockwise seen from above.
        let right = yaw_forward(e.rotation_y_deg - 90.0);
        base + DVec3::Y * (c.height_m * HAND_HEIGHT_SHARE) + right * (c.radius_m + HAND_REACH_M)
    } else if let Some(s) = e.shape() {
        base + DVec3::Y * (s.size[1] * e.scale.y + OVER_TOP_M)
    } else {
        base + DVec3::Y * BARE_LIGHT_HEIGHT_M
    }
}

/// How far below the horizon the sun is, as 0 (day, above 1 degree) to 1 (6 degrees under):
/// the haze thins and the sun's glow goes as it sinks (`studio.rs`).
pub(crate) fn night(elevation_deg: f64) -> f64 {
    ((1.0 - elevation_deg) / 7.0).clamp(0.0, 1.0)
}

/// The haze's extinction at the ground per km on a clear day: the aerosol of turbidity 2.5
/// spread over its scale height plus Rayleigh's at the ground, a visibility of about 30 km.
/// From VisionCraft's `studio.rs` (`haze_extinction`), thinned at night as the studio does.
pub(crate) fn haze_per_km(elevation_deg: f64) -> f64 {
    let aerosol = (HAZE_TURBIDITY - 1.0) * 0.097 / (AEROSOL_HEIGHT_M / 1000.0);
    (aerosol + 0.0116) * (1.0 - 0.7 * night(elevation_deg))
}

/// The direction the wind blows TO as a horizontal unit vector, from the compass direction
/// it comes FROM (degrees clockwise from north): from the north (0) it blows towards +Z
/// (south), from the east (90) towards -X (west).
pub fn wind_towards(from_deg: f64) -> [f64; 3] {
    // A compass bearing b clockwise from north points along (sin b, 0, -cos b); the wind
    // blows the opposite way. `yaw_forward` of -b is that bearing's vector.
    let bearing = yaw_forward(-from_deg);
    [-bearing.x, 0.0, -bearing.z]
}

/// Whether a cloud cover (0 to 1) draws as a closed overcast layer.
pub(crate) fn overcast(cloud_cover: f64) -> bool {
    cloud_cover > OVERCAST_COVER
}
