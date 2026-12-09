//! The environment: time of day, date, place on Earth, weather and the picture's exposure;
//! and the sun, the moon and the stars they give (`sky` has the astronomy, `design/clock.md`
//! what runs and what is hashed).

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    DATE_YEAR_MAX, DATE_YEAR_MIN, DAY_OF_YEAR_MAX, DAY_OF_YEAR_MIN, DRYING_RATE_MAX_PER_S,
    EXPOSURE_STOPS_MAX, LATITUDE_MAX_DEG, LONGITUDE_MAX_DEG, SEA_LEVEL_MAX_M, SEA_LEVEL_MIN_M,
    TEMPERATURE_MAX_C, TEMPERATURE_MIN_C, TIME_OF_DAY_MAX_H, TIME_SCALE_MAX, UTC_OFFSET_MAX_H,
    UTC_OFFSET_MIN_H, WETTING_RATE_MAX_PER_S, WIND_SPEED_MAX_MPS,
};
use crate::sky;
use gamecraft_math::{Portable, deg_to_rad, rad_to_deg, wrap_deg};
use serde::{Deserialize, Serialize};

pub use crate::sky::Date;

/// Time, place and weather of a world. Every field has a default (see [`Default`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Environment {
    /// Local time in hours, [0, 24). Without a `date` it is local solar time: 12 is the sun's
    /// highest point. With a `date` it is the clock time of the time zone `utc_offset_h`, and
    /// the sun is at its highest near 12 as seen from `longitude_deg` (by the equation of
    /// time). Default 14.
    pub time_of_day_h: f64,
    /// Day of the year, 1 to 366. Read only without a `date`: with one the date says the day
    /// ([`Environment::day_of_year`]) and this is what the date gives. Default 172 (around the
    /// June solstice).
    pub day_of_year: u32,
    /// Latitude in degrees, -90 (south pole) to 90 (north pole). Default 50.85.
    pub latitude_deg: f64,
    /// Compass direction the wind comes from, degrees clockwise from north (0 = from the
    /// north, 90 = from the east). Default 250.
    pub wind_direction_deg: f64,
    /// Wind speed, metres per second, 0 to 100. Default 3.
    pub wind_speed_mps: f64,
    /// Fraction of the sky covered by cloud, 0 to 1. Default 0.3.
    pub cloud_cover: f64,
    /// Mist density, 0 to 1. Default 0.
    pub mist: f64,
    /// Rain intensity, 0 to 1. Default 0. How wet the ground is follows it while the world
    /// plays ([`Environment::wetness`]).
    pub rain: f64,
    /// How wet the ground is, 0 (dry) to 1 (as wet as the rain can make it): what a tyre's
    /// grip reads, so a road stays slippery after a shower (`design/vehicle-dynamics.md`,
    /// *Step 2*). While the world plays it is the simulation's: every tick it moves towards
    /// `rain` at the rates below ([`Environment::ground_wetness`]). `None` (the default,
    /// written only when set): as wet as it rains, which is how every world loaded before the
    /// ground could dry, and what the ticks leave once the rain has been steady long enough.
    /// A document sets it to start drier or wetter than its rain says (a shower that has just
    /// begun); a command on a running world (`environment.set`) soaks or dries the ground at
    /// once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wetness: Option<f64>,
    /// How much wetter the ground gets each second while it rains harder than the ground is
    /// wet: above 0 and at most [`WETTING_RATE_MAX_PER_S`]. Default 1/60 (from dry to soaked
    /// in a minute). Written only when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wetting_rate_per_s: Option<f64>,
    /// How much drier the ground gets each second once the rain is lighter than the ground is
    /// wet: above 0 and at most [`DRYING_RATE_MAX_PER_S`]. Default 1/600 (from soaked to dry
    /// in ten minutes). Written only when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drying_rate_per_s: Option<f64>,
    /// Air temperature at world y = 0, degrees Celsius, -90 to 60; it falls by 6.5 degrees per
    /// kilometre upwards. With `sea_level_m` it gives the density of the air projectiles fly
    /// through. Default 15 (the standard atmosphere). Written only when not the default.
    #[serde(skip_serializing_if = "is_default_temperature")]
    pub temperature_c: f64,
    /// Height of world y = 0 above sea level, metres, -500 to 11000. Default 0. Written only
    /// when not the default.
    #[serde(skip_serializing_if = "is_default_sea_level")]
    pub sea_level_m: f64,
    /// Exposure compensation of every picture and of the window, in stops on top of the
    /// automatic exposure (which follows the sun): +1 is one stop brighter, -1 one stop
    /// darker, -8 to 8. The window and every picture follow it. Default 0 (the automatic
    /// exposure alone). Written only when not the default.
    #[serde(skip_serializing_if = "is_zero")]
    pub exposure: f64,
    /// The Gregorian date, `YYYY-MM-DD`. With one the world has a clock that runs while it
    /// plays ([`Environment::clock_runs`]): the date rolls over at midnight, the sun is where
    /// the date, the time, the latitude and the longitude put it, and the moon and the stars
    /// are those of that night. `None` in a world made before the clock existed: its sun is the
    /// simple one of the day of the year and its time stands still while it plays. Written only
    /// when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    /// Longitude in degrees, -180 (west) to 180 (east) of Greenwich; the longitude of the
    /// map's place on Earth. Default 0. Written only when not the default.
    #[serde(skip_serializing_if = "is_zero")]
    pub longitude_deg: f64,
    /// The time zone the local time is given in: hours ahead of UTC (-12 to 14; 3 for Iraq,
    /// 1 for Belgium in winter and 2 in summer). Default 0. Written only when not the default.
    #[serde(skip_serializing_if = "is_zero")]
    pub utc_offset_h: f64,
    /// Game seconds per real second while the world plays: 1 is real time, 60 makes a minute
    /// pass in a second, 0 freezes the clock. Default 1. Written only when not the default.
    #[serde(skip_serializing_if = "is_default_time_scale")]
    pub time_scale: f64,
    /// Whether the night is dark: with the sun down, nothing lights the ground but the moon
    /// and the world's lamps (the stars light nothing), and a moonless night is black. `None`
    /// (the default, written only when set): on where the world's clock runs
    /// ([`Environment::clock_runs`]), off in every other world, whose night keeps the faint
    /// light of the sky it always had. Set it to keep a dated world's nights as bright as
    /// before, or to make a world without a clock dark ([`Environment::night_is_dark`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark_night: Option<bool>,
    /// The albedo of the ground that bounces sun and sky light up into the shade and into
    /// the ambient light, linear red, green, blue, each 0 to 1 (warm sand is about
    /// `[0.45, 0.36, 0.25]`). `None` (the default, written only when set): the renderer's own
    /// choice, the colour of the endless ground, else a 0.2 grey. A picture's shadows take
    /// the colour of this bounce.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground_albedo: Option<[f64; 3]>,
    /// The haze of the air, Preetham's turbidity, [`TURBIDITY_MIN`] to [`TURBIDITY_MAX`]: 2
    /// very clear, 2.5 a clear day, 4 to 6 hazy or dusty, 8 to 10 heavy dust. A higher value
    /// gives a paler, less saturated sky and a paler sky light in the shade. `None` (the
    /// default, written only when set): a clear day, 2.5, the picture every world always had.
    /// The sun's own strength and colour do not follow it. Picture only: no state hash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turbidity: Option<f64>,
    /// The share of its leaves a deciduous plant carries: 0 is bare (winter, or cut back), 1 is
    /// in full leaf. Evergreen species keep theirs whatever it says. A line of sight through
    /// a crown out of leaf loses little: its branches keep a tenth of the leaves' density
    /// (`BARE_CROWN_SHARE` of the simulation's `vegetation` module), growing back to all of
    /// it at a share of one. The world's to say: the date does not set it. `None` (the
    /// default, written only when set): in full leaf, as every world always was. What a
    /// character sees follows it, and so may what a behaviour decides. The picture does not
    /// show it yet (every plant is drawn in full leaf).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaf_fraction: Option<f64>,
    /// Whether the sky's light is darkened where a surface meets another: screen-space ambient
    /// occlusion, so the ground darkens where it meets a wall, a car or a gate, and a wall
    /// where it meets the ground. `None` (the default, written only when set): the quality
    /// decides, off at `low` and on above it. `Some(true)` draws it at every quality, `Some(false)`
    /// at none, for a flat look. The renderer's own radius and strength apply (0.6 m and 1.5
    /// at VisionCraft v0.2.6): not data yet, see `decisions.md`, *Ambient occlusion follows the
    /// quality*. Pictures only: no tick of the simulation writes it, and a running world's
    /// hash does not move with it from tick to tick.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ambient_occlusion: Option<bool>,
}

/// The clearest air `turbidity` takes.
pub const TURBIDITY_MIN: f64 = 1.7;
/// The haziest air `turbidity` takes.
pub const TURBIDITY_MAX: f64 = 10.0;

/// The time scale of a world whose clock runs at the rate of real time.
pub const REAL_TIME_SCALE: f64 = 1.0;

/// The temperature of the standard atmosphere at sea level, degrees Celsius.
pub const STANDARD_TEMPERATURE_C: f64 = 15.0;

/// The wetness the ground gains a second while it rains harder than it is wet
/// ([`Environment::wetting_rate`]): dry to soaked in a minute.
pub const DEFAULT_WETTING_RATE_PER_S: f64 = 1.0 / 60.0;
/// The wetness the ground loses a second once the rain is lighter than it is wet
/// ([`Environment::drying_rate`]): soaked to dry in ten minutes.
pub const DEFAULT_DRYING_RATE_PER_S: f64 = 1.0 / 600.0;

// Bit equality: only the exact default is left out, so every other value reads back the same.
fn is_default_temperature(v: &f64) -> bool {
    v.to_bits() == STANDARD_TEMPERATURE_C.to_bits()
}

fn is_default_sea_level(v: &f64) -> bool {
    v.to_bits() == 0f64.to_bits()
}

// Bit equality, as above: only the exact default is left out.
fn is_zero(v: &f64) -> bool {
    v.to_bits() == 0f64.to_bits()
}

// Bit equality, as above.
fn is_default_time_scale(v: &f64) -> bool {
    v.to_bits() == REAL_TIME_SCALE.to_bits()
}

// A rate a world gives, where it is a number above 0; else the engine's.
fn rate_or(rate: Option<f64>, default: f64) -> f64 {
    match rate {
        Some(r) if r.is_finite() && r > 0.0 => r,
        _ => default,
    }
}

impl Default for Environment {
    fn default() -> Self {
        Environment {
            time_of_day_h: 14.0,
            day_of_year: 172,
            latitude_deg: 50.85,
            wind_direction_deg: 250.0,
            wind_speed_mps: 3.0,
            cloud_cover: 0.3,
            mist: 0.0,
            rain: 0.0,
            wetness: None,
            wetting_rate_per_s: None,
            drying_rate_per_s: None,
            temperature_c: STANDARD_TEMPERATURE_C,
            sea_level_m: 0.0,
            exposure: 0.0,
            date: None,
            longitude_deg: 0.0,
            utc_offset_h: 0.0,
            time_scale: REAL_TIME_SCALE,
            dark_night: None,
            ground_albedo: None,
            turbidity: None,
            leaf_fraction: None,
            ambient_occlusion: None,
        }
    }
}

/// Where the sun stands in the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunPosition {
    /// Compass direction of the sun, degrees clockwise from north, [0, 360).
    pub azimuth_deg: f64,
    /// Angle above the horizon in degrees; negative at night.
    pub elevation_deg: f64,
    /// Unit vector from the ground towards the sun in world axes (east +X, up +Y, north -Z).
    pub direction: [f64; 3],
}

/// Where the moon stands in the sky, and how much of its disc is lit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoonPosition {
    /// Compass direction of the moon, degrees clockwise from north, [0, 360).
    pub azimuth_deg: f64,
    /// Angle above the horizon in degrees; negative below it.
    pub elevation_deg: f64,
    /// Unit vector from the ground towards the moon in world axes (east +X, up +Y, north -Z).
    pub direction: [f64; 3],
    /// Whether the moon is above a flat horizon (the elevation is positive).
    pub above_horizon: bool,
    /// Fraction of the disc that is lit, 0 (new) to 1 (full).
    pub illuminated: f64,
    /// Whether the lit part grows night by night: the moon is east of the sun, and lit on the
    /// side that sets last.
    pub waxing: bool,
    /// The angle sun-moon-earth, degrees: 0 at full moon, 180 at new moon.
    pub phase_angle_deg: f64,
}

/// Maximum declination of the sun (the obliquity of the ecliptic), degrees.
const OBLIQUITY_DEG: f64 = 23.44;

/// Day offset of Cooper's declination formula: `(284 + N) / 365` of a turn.
const DECLINATION_DAY_OFFSET: f64 = 284.0;

/// Days in the year of the declination formula.
const DAYS_PER_YEAR: f64 = 365.0;

/// Degrees the sun's hour angle turns per hour.
const DEG_PER_HOUR: f64 = 15.0;

impl Environment {
    /// The sun's position from the date, the local solar time and the latitude.
    ///
    /// Standard solar geometry (Cooper's declination, the hour angle and the spherical
    /// triangle of the observer, the pole and the sun):
    ///
    /// - declination `dec = 23.44 deg * sin(2 pi (284 + day_of_year) / 365)`
    /// - hour angle `h = 15 deg * (time_of_day_h - 12)`, so noon is the highest point
    /// - `sin(elevation) = sin(lat) sin(dec) + cos(lat) cos(dec) cos(h)`
    /// - the east, north and up components of the unit vector to the sun are
    ///   `-cos(dec) sin(h)`, `cos(lat) sin(dec) - sin(lat) cos(dec) cos(h)` and
    ///   `sin(elevation)`; the azimuth is `atan2(east, north)`, clockwise from north.
    ///
    /// In world axes the direction is `[east, up, -north]`. All trigonometry goes through
    /// [`Portable`], so the result is the same on every platform. Out-of-range input never
    /// panics; non-finite input gives the zenith `[0, 1, 0]` as direction.
    ///
    /// With a `date` the sun is that of the date, the local time, the time zone, the latitude
    /// and the longitude: the NOAA solar position, with the equation of time ([`sky::solar`]),
    /// exact to about 0.01 degree. Without one the day of the year and the local solar time
    /// give the sun they always did, to the bit.
    pub fn sun(&self) -> SunPosition {
        if self.date.is_some() {
            return self.sun_of_date();
        }
        let day = f64::from(self.day_of_year);
        let turn = 2.0 * core::f64::consts::PI * (DECLINATION_DAY_OFFSET + day) / DAYS_PER_YEAR;
        let declination = deg_to_rad(OBLIQUITY_DEG * turn.psin());
        let hour_angle = deg_to_rad(DEG_PER_HOUR * (self.time_of_day_h - 12.0));
        let (sin_lat, cos_lat) = deg_to_rad(self.latitude_deg).psin_cos();
        let (sin_dec, cos_dec) = declination.psin_cos();
        let (sin_h, cos_h) = hour_angle.psin_cos();

        let east = -cos_dec * sin_h;
        let north = cos_lat * sin_dec - sin_lat * cos_dec * cos_h;
        let up = sin_lat * sin_dec + cos_lat * cos_dec * cos_h;

        let len = (east * east + north * north + up * up).sqrt();
        let direction = if len.is_finite() && len > 0.0 {
            [east / len, up / len, -north / len]
        } else {
            [0.0, 1.0, 0.0]
        };
        let elevation_deg = rad_to_deg(direction[1].clamp(-1.0, 1.0).pasin());
        let azimuth_deg = wrap_deg(rad_to_deg(direction[0].patan2(-direction[2])));
        SunPosition {
            azimuth_deg,
            elevation_deg,
            direction,
        }
    }

    /// The sun of the world's date ([`Environment::sun`]).
    fn sun_of_date(&self) -> SunPosition {
        let moment = self.moment();
        let sun = sky::solar(moment.jd());
        let place = sky::horizontal(
            sun.declination_deg,
            sun.hour_angle_deg(&moment),
            self.latitude_deg,
        );
        SunPosition {
            azimuth_deg: place.azimuth_deg,
            elevation_deg: place.elevation_deg,
            direction: place.direction,
        }
    }

    /// The moon in the sky: where it stands above the map's place (its parallax taken off the
    /// place it has from the centre of the Earth), how much of its disc is lit and whether that
    /// part grows. The lunar orbit is Duffett-Smith's ([`sky::lunar`]), exact to about 0.2
    /// degree; the phase is the angle between the moon's and the sun's longitude, within 0.003
    /// of the lit fraction JPL gives (the instants of new and full moon within about half an
    /// hour). The axes and the fallbacks are those of [`Environment::sun`].
    pub fn moon(&self) -> MoonPosition {
        let moment = self.moment();
        let moon = sky::lunar(moment.since_1980());
        let unit = sky::equatorial_unit(
            moon.longitude_deg,
            moon.latitude_deg,
            sky::obliquity_deg(moment.jd()),
        );
        let place = moment.topocentric(unit, moon.distance_km);
        let elongation = wrap_deg(moon.longitude_deg - moon.sun_longitude_deg);
        let lit = ((1.0 - deg_to_rad(elongation).pcos()) / 2.0).clamp(0.0, 1.0);
        let illuminated = if lit.is_finite() { lit } else { 0.0 };
        MoonPosition {
            azimuth_deg: place.azimuth_deg,
            elevation_deg: place.elevation_deg,
            direction: place.direction,
            above_horizon: place.elevation_deg > 0.0,
            illuminated,
            waxing: elongation > 0.0 && elongation < 180.0,
            phase_angle_deg: (180.0 - elongation).abs(),
        }
    }

    /// The local sidereal time as an angle, degrees in [0, 360): the right ascension on the
    /// meridian of the map's longitude at the world's time, from the mean sidereal time
    /// ([`sky::gmst_deg`]). The stars turn with it: a star of right ascension `ra` stands at
    /// hour angle `sidereal_rotation - ra`. Without a date the day of the year is read as one of
    /// the year 2000 and the time as UT ([`sky::Moment::new`]).
    pub fn sidereal_rotation(&self) -> f64 {
        self.moment().sidereal_deg()
    }

    /// The moment of the world's date and time at its place ([`sky::Moment`]).
    pub(crate) fn moment(&self) -> sky::Moment {
        sky::Moment::new(
            self.date,
            self.day_of_year,
            self.time_of_day_h,
            self.utc_offset_h,
            self.latitude_deg,
            self.longitude_deg,
            self.sea_level_m,
        )
    }

    /// The day of the year the sun is computed for: what the `date` gives when there is one,
    /// else `day_of_year`.
    pub fn day_of_year(&self) -> u32 {
        self.date.map_or(self.day_of_year, |d| d.day_of_year())
    }

    /// Whether the world's clock runs while it plays: a world with a `date` has one, and one
    /// with a `time_scale` other than 1 (so a time scale alone moves the time of day, though
    /// no date rolls over). In every other world the time stands still while it plays, as it
    /// always did, and nothing of the clock is in the state hash.
    pub fn clock_runs(&self) -> bool {
        self.date.is_some() || self.time_scale.to_bits() != REAL_TIME_SCALE.to_bits()
    }

    /// Whether the night is dark ([`Environment::dark_night`]): what the world says, else on
    /// where its clock runs ([`Environment::clock_runs`]) and off elsewhere. The renderer
    /// leaves out the night sky's floor of light when it is.
    pub fn night_is_dark(&self) -> bool {
        self.dark_night.unwrap_or_else(|| self.clock_runs())
    }

    /// Whether the two environments set the clock the same way: the date, the time of day and
    /// the time scale are the same to the bit. What a simulation asks of a world taken over, to
    /// know whether the change moved its clock ([`gamecraft_sim::Sim::replace_world`]).
    pub fn same_clock_setting(&self, other: &Environment) -> bool {
        self.date == other.date
            && self.time_of_day_h.to_bits() == other.time_of_day_h.to_bits()
            && self.time_scale.to_bits() == other.time_scale.to_bits()
    }

    /// How wet the ground is, 0 to 1: what the document says ([`Environment::wetness`]), else
    /// as wet as it rains. What a tyre's grip reads in place of the rain
    /// ([`crate::Surface::wet`]). A number that is not finite reads as the rain's.
    pub fn ground_wetness(&self) -> f64 {
        match self.wetness {
            Some(w) if w.is_finite() => w.clamp(0.0, 1.0),
            _ => self.rain,
        }
    }

    /// The wetness the ground gains a second while it rains harder than it is wet: the
    /// world's ([`Environment::wetting_rate_per_s`]), else the engine's
    /// ([`DEFAULT_WETTING_RATE_PER_S`]). A number that is not finite or not above 0 reads as
    /// the engine's.
    pub fn wetting_rate(&self) -> f64 {
        rate_or(self.wetting_rate_per_s, DEFAULT_WETTING_RATE_PER_S)
    }

    /// The wetness the ground loses a second once the rain is lighter than it is wet: the
    /// world's ([`Environment::drying_rate_per_s`]), else the engine's
    /// ([`DEFAULT_DRYING_RATE_PER_S`]). A number that is not finite or not above 0 reads as
    /// the engine's.
    pub fn drying_rate(&self) -> f64 {
        rate_or(self.drying_rate_per_s, DEFAULT_DRYING_RATE_PER_S)
    }

    /// The air's velocity for what the wind moves at its reference height (the particles of
    /// an effect, a plume of smoke): it comes from `wind_direction_deg` (clockwise from
    /// north) at `wind_speed_mps`, so it blows towards the opposite bearing: east `-sin b`,
    /// south `+cos b` (world z is south), nothing vertical. Numbers that are not finite give
    /// still air.
    pub fn wind_vector(&self) -> [f64; 3] {
        let (sin, cos) = deg_to_rad(self.wind_direction_deg).psin_cos();
        let u = self.wind_speed_mps;
        let w = [-sin * u, 0.0, cos * u];
        if w.iter().all(|c| c.is_finite()) {
            w
        } else {
            [0.0; 3]
        }
    }

    /// Checks every field: finite numbers within the ranges of [`crate::limits`].
    pub(crate) fn validate(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        let t = self.time_of_day_h;
        if !(t.is_finite() && (0.0..TIME_OF_DAY_MAX_H).contains(&t)) {
            return Err(ctx.invalid(
                "environment.time_of_day_h",
                t,
                format!("it must be at least 0 and below {TIME_OF_DAY_MAX_H} hours"),
            ));
        }
        let d = self.day_of_year;
        if !(DAY_OF_YEAR_MIN..=DAY_OF_YEAR_MAX).contains(&d) {
            return Err(ctx.invalid(
                "environment.day_of_year",
                d,
                format!("it must be from {DAY_OF_YEAR_MIN} to {DAY_OF_YEAR_MAX}"),
            ));
        }
        ctx.range(
            "environment.latitude_deg",
            self.latitude_deg,
            -LATITUDE_MAX_DEG,
            LATITUDE_MAX_DEG,
            " degrees",
        )?;
        ctx.finite("environment.wind_direction_deg", self.wind_direction_deg)?;
        ctx.range(
            "environment.wind_speed_mps",
            self.wind_speed_mps,
            0.0,
            WIND_SPEED_MAX_MPS,
            " metres per second",
        )?;
        ctx.range("environment.cloud_cover", self.cloud_cover, 0.0, 1.0, "")?;
        ctx.range("environment.mist", self.mist, 0.0, 1.0, "")?;
        ctx.range("environment.rain", self.rain, 0.0, 1.0, "")?;
        if let Some(wetness) = self.wetness {
            ctx.range("environment.wetness", wetness, 0.0, 1.0, "")?;
        }
        for (field, rate, max) in [
            (
                "environment.wetting_rate_per_s",
                self.wetting_rate_per_s,
                WETTING_RATE_MAX_PER_S,
            ),
            (
                "environment.drying_rate_per_s",
                self.drying_rate_per_s,
                DRYING_RATE_MAX_PER_S,
            ),
        ] {
            if let Some(rate) = rate
                && !(rate.is_finite() && rate > 0.0 && rate <= max)
            {
                return Err(ctx.invalid(
                    field,
                    rate,
                    format!("it must be a finite number above 0 and at most {max}"),
                ));
            }
        }
        ctx.range(
            "environment.temperature_c",
            self.temperature_c,
            TEMPERATURE_MIN_C,
            TEMPERATURE_MAX_C,
            " degrees Celsius",
        )?;
        ctx.range(
            "environment.sea_level_m",
            self.sea_level_m,
            SEA_LEVEL_MIN_M,
            SEA_LEVEL_MAX_M,
            " metres",
        )?;
        ctx.range(
            "environment.exposure",
            self.exposure,
            -EXPOSURE_STOPS_MAX,
            EXPOSURE_STOPS_MAX,
            " stops",
        )?;
        if let Some(date) = &self.date
            && !date.is_valid()
        {
            return Err(ctx.invalid(
                "environment.date",
                date.to_text(),
                format!(
                    "it must be a Gregorian date, the year from {DATE_YEAR_MIN} to {DATE_YEAR_MAX}"
                ),
            ));
        }
        ctx.range(
            "environment.longitude_deg",
            self.longitude_deg,
            -LONGITUDE_MAX_DEG,
            LONGITUDE_MAX_DEG,
            " degrees",
        )?;
        ctx.range(
            "environment.utc_offset_h",
            self.utc_offset_h,
            UTC_OFFSET_MIN_H,
            UTC_OFFSET_MAX_H,
            " hours",
        )?;
        ctx.range(
            "environment.time_scale",
            self.time_scale,
            0.0,
            TIME_SCALE_MAX,
            " game seconds per real second",
        )?;
        if let Some(albedo) = &self.ground_albedo {
            for (i, v) in albedo.iter().enumerate() {
                ctx.range(
                    format!("environment.ground_albedo[{i}]"),
                    *v,
                    0.0,
                    1.0,
                    " (linear reflectance)",
                )?;
            }
        }
        if let Some(t) = self.turbidity {
            ctx.range(
                "environment.turbidity",
                t,
                TURBIDITY_MIN,
                TURBIDITY_MAX,
                " (Preetham turbidity)",
            )?;
        }
        if let Some(f) = self.leaf_fraction {
            ctx.range("environment.leaf_fraction", f, 0.0, 1.0, "")?;
        }
        Ok(())
    }
}
