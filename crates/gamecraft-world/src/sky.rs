//! The sky at a moment of the calendar: the civil date, the sun (the NOAA solar position), the
//! moon (the lunar orbit of Duffett-Smith's *Practical Astronomy with your Calculator*, as John
//! Walker's public-domain `moontool.c` has it), and the sidereal time. `docs/design/clock.md`
//! says what runs, what is hashed and how exact each is.
//!
//! Everything is a pure function of its arguments, through [`gamecraft_math::Portable`] only, so
//! the same moment gives the same angles on every platform. Angles are degrees unless the name
//! says otherwise; a Julian day (`jd`) counts days of UT from -4712-01-01 12:00.

use core::fmt;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::limits::{DATE_YEAR_MAX, DATE_YEAR_MIN};
use gamecraft_math::{Portable, deg_to_rad, rad_to_deg, wrap_deg};

/// JD of 1970-01-01 00:00 UT: [`Date::days`] counts days from it.
const JD_OF_EPOCH: f64 = 2_440_587.5;
/// JD of J2000.0 (2000-01-01 12:00 TT), the epoch of the solar formulae and of the sidereal time.
const JD_OF_J2000: f64 = 2_451_545.0;
/// JD of 1980 January 0.0, the epoch of the lunar orbit ([`lunar`]).
const JD_OF_1980: f64 = 2_444_238.5;
/// Days of a Julian century.
const DAYS_PER_CENTURY: f64 = 36_525.0;
/// The Earth's equatorial radius, kilometres, as the lunar parallax uses it.
const EARTH_RADIUS_KM: f64 = 6378.14;
/// Minutes in a day.
const MINUTES_PER_DAY: f64 = 1440.0;
/// Minutes of time per degree of hour angle (a quarter turn in six hours).
const MINUTES_PER_DEGREE: f64 = 4.0;

/// A Gregorian date, written `YYYY-MM-DD` in a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    /// The year, 1 to 9999.
    pub year: i32,
    /// The month, 1 to 12.
    pub month: u32,
    /// The day of the month, 1 to [`Date::days_in_month`].
    pub day: u32,
}

/// Whether `year` has a February 29 (the Gregorian rule).
fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days from 1970-01-01 to `y`-`m`-`d` of the proleptic Gregorian calendar: Howard Hinnant's
/// `days_from_civil` (public domain). The year is shifted so that the leap day ends a year, the
/// 400-year era is taken off, and what is left is a leap-free calendar of 365-day years.
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from(m) + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The proleptic Gregorian date `days` after 1970-01-01: the inverse of [`days_from_civil`]
/// (Hinnant's `civil_from_days`). A day no year of the range holds gives the nearest end of it.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = i32::try_from(y.saturating_add(i64::from(m <= 2))).unwrap_or(if y < 0 {
        i32::MIN
    } else {
        i32::MAX
    });
    let month = u32::try_from(m).unwrap_or(u32::MAX);
    let day = u32::try_from(d).unwrap_or(u32::MAX);
    (year, month, day)
}

impl Date {
    /// The date `y`-`m`-`d`, or `None` when the month or the day does not exist or the year is
    /// outside 1 to 9999.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Date> {
        let date = Date { year, month, day };
        date.is_valid().then_some(date)
    }

    /// Whether the year, the month and the day exist.
    pub fn is_valid(&self) -> bool {
        (DATE_YEAR_MIN..=DATE_YEAR_MAX).contains(&self.year)
            && (1..=12).contains(&self.month)
            && self.day >= 1
            && self.day <= Self::days_in_month(self.year, self.month)
    }

    /// Days in `month` of `year`; 0 of a month that does not exist.
    pub fn days_in_month(year: i32, month: u32) -> u32 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap(year) => 29,
            2 => 28,
            _ => 0,
        }
    }

    /// The date written `YYYY-MM-DD`; anything else is refused with a sentence that quotes it
    /// and says what a date must look like.
    pub fn parse(text: &str) -> Result<Date, String> {
        let expected = format!(
            "it must be a Gregorian date written YYYY-MM-DD, the year from {DATE_YEAR_MIN} to \
             {DATE_YEAR_MAX}"
        );
        let bytes = text.as_bytes();
        let digits = |range: &[u8]| !range.is_empty() && range.iter().all(u8::is_ascii_digit);
        let shaped = bytes.len() == 10
            && digits(bytes.get(0..4).unwrap_or(&[]))
            && bytes.get(4) == Some(&b'-')
            && digits(bytes.get(5..7).unwrap_or(&[]))
            && bytes.get(7) == Some(&b'-')
            && digits(bytes.get(8..10).unwrap_or(&[]));
        let date = if !shaped {
            None
        } else {
            match (text.get(0..4), text.get(5..7), text.get(8..10)) {
                (Some(y), Some(m), Some(d)) => match (y.parse(), m.parse(), d.parse()) {
                    (Ok(year), Ok(month), Ok(day)) => Date::new(year, month, day),
                    _ => None,
                },
                _ => None,
            }
        };
        date.ok_or_else(|| format!("{text:?} is not a date; {expected}"))
    }

    /// The date as `YYYY-MM-DD`, as a document writes it ([`Date::parse`] reads it).
    pub fn to_text(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// The day of the year, 1 to 366.
    pub fn day_of_year(&self) -> u32 {
        let mut days = 0;
        for month in 1..self.month {
            days += Self::days_in_month(self.year, month);
        }
        days + self.day
    }

    /// Days from 1970-01-01 to this date's midnight (negative before 1970).
    pub fn days(&self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    /// The date `days` after 1970-01-01; `None` outside the years 1 to 9999.
    pub fn from_days(days: i64) -> Option<Date> {
        let (year, month, day) = civil_from_days(days);
        Date::new(year, month, day)
    }

    /// The date of day `day_of_year` (1 to 366) of `year`: day 366 only of a leap year.
    pub fn from_day_of_year(year: i32, day_of_year: u32) -> Option<Date> {
        if day_of_year == 0 {
            return None;
        }
        let mut month = 1;
        let mut left = day_of_year;
        while month <= 12 {
            let length = Self::days_in_month(year, month);
            if left <= length {
                return Date::new(year, month, left);
            }
            left -= length;
            month += 1;
        }
        None
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_text())
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
        let text = String::deserialize(deserializer)?;
        // A date is read in one place, so the sentence names that field.
        Date::parse(&text)
            .map_err(|why| serde::de::Error::custom(format!("environment.date: {why}")))
    }
}

/// A moment: the local date and time of a world, the place it is seen from and its time zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moment {
    /// The Julian day of the moment, UT.
    jd: f64,
    /// The local time of day in hours, as the document gives it.
    time_h: f64,
    /// Hours the local time is ahead of UTC.
    utc_offset_h: f64,
    /// Latitude in degrees, north positive.
    latitude_deg: f64,
    /// Longitude in degrees, east positive.
    longitude_deg: f64,
    /// The observer's height above sea level, metres.
    sea_level_m: f64,
}

impl Moment {
    /// The moment of a local date and time in a time zone `utc_offset_h` hours ahead of UTC,
    /// seen from `latitude_deg`, `longitude_deg` at `sea_level_m`. Without a date the day of the
    /// year is read as one of the year 2000 (a leap year), a nominal date, in UT: the moon and
    /// the stars still turn. A day of the year no year has reads as December 31.
    pub(crate) fn new(
        date: Option<Date>,
        day_of_year: u32,
        time_h: f64,
        utc_offset_h: f64,
        latitude_deg: f64,
        longitude_deg: f64,
        sea_level_m: f64,
    ) -> Moment {
        let date = date.or_else(|| Date::from_day_of_year(2000, day_of_year));
        let (days, utc_offset_h) = match date {
            Some(date) => (date.days() as f64, utc_offset_h),
            None => (366.0 - 1.0, 0.0),
        };
        Moment {
            jd: JD_OF_EPOCH + days + (time_h - utc_offset_h) / 24.0,
            time_h,
            utc_offset_h,
            latitude_deg,
            longitude_deg,
            sea_level_m,
        }
    }

    /// The Julian day of the moment, UT.
    pub(crate) fn jd(&self) -> f64 {
        self.jd
    }

    /// Days since 1980 January 0.0: the time argument of the lunar orbit ([`lunar`]).
    pub(crate) fn since_1980(&self) -> f64 {
        self.jd - JD_OF_1980
    }

    /// The local mean sidereal time: the right ascension on the meridian, degrees in [0, 360).
    pub(crate) fn sidereal_deg(&self) -> f64 {
        wrap_deg(gmst_deg(self.jd) + self.longitude_deg)
    }
}

/// Greenwich mean sidereal time at Julian day `jd`, degrees: Meeus, *Astronomical Algorithms*
/// (2nd ed.), 12.4, within a second of time of the exact value.
pub(crate) fn gmst_deg(jd: f64) -> f64 {
    let t = (jd - JD_OF_J2000) / DAYS_PER_CENTURY;
    wrap_deg(
        280.460_618_37 + 360.985_647_366_29 * (jd - JD_OF_J2000) + 0.000_387_933 * t * t
            - t * t * t / 38_710_000.0,
    )
}

/// The obliquity of the ecliptic at Julian day `jd`, degrees (Meeus 22.2, without the nutation).
pub(crate) fn obliquity_deg(jd: f64) -> f64 {
    23.439_291_1 - 0.013_004_2 * (jd - JD_OF_J2000) / DAYS_PER_CENTURY
}

/// The sine of an angle in degrees, portable.
fn sin(deg: f64) -> f64 {
    deg_to_rad(deg).psin()
}

/// The cosine of an angle in degrees, portable.
fn cos(deg: f64) -> f64 {
    deg_to_rad(deg).pcos()
}

/// The sine and cosine of an angle in degrees, portable.
fn sin_cos(deg: f64) -> (f64, f64) {
    deg_to_rad(deg).psin_cos()
}

/// Arcsine to degrees; NaN outside [-1, 1].
fn asin_deg(x: f64) -> f64 {
    rad_to_deg(x.pasin())
}

/// Four-quadrant arctangent of `y` and `x` to degrees.
fn atan2_deg(y: f64, x: f64) -> f64 {
    rad_to_deg(y.patan2(x))
}

/// Where the sun stands on the ecliptic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Solar {
    /// Apparent longitude, degrees (nutation and aberration included).
    pub(crate) longitude_deg: f64,
    /// Declination, degrees.
    pub(crate) declination_deg: f64,
    /// The equation of time, minutes: apparent solar time minus mean solar time.
    pub(crate) equation_of_time_min: f64,
}

/// The sun at Julian day `jd`: the NOAA Global Monitoring Laboratory's *General Solar Position
/// Calculations* (their `NOAA_Solar_Calculations` sheet), exact to about 0.01 degree.
pub(crate) fn solar(jd: f64) -> Solar {
    let t = (jd - JD_OF_J2000) / DAYS_PER_CENTURY;
    let omega = 125.04 - 1934.136 * t;
    let mean_longitude = wrap_deg(280.466_46 + t * (36_000.769_83 + 0.000_303_2 * t));
    let mean_anomaly = 357.529_11 + t * (35_999.050_29 - 0.000_153_7 * t);
    let eccentricity = 0.016_708_634 - t * (0.000_042_037 + 0.000_000_126_7 * t);
    let centre = sin(mean_anomaly) * (1.914_602 - t * (0.004_817 + 0.000_014 * t))
        + sin(2.0 * mean_anomaly) * (0.019_993 - 0.000_101 * t)
        + sin(3.0 * mean_anomaly) * 0.000_289;
    let longitude_deg = wrap_deg(mean_longitude + centre - 0.005_69 - 0.004_78 * sin(omega));
    let eps = 23.0
        + (26.0 + (21.448 - t * (46.815 + t * (0.000_59 - t * 0.001_813))) / 60.0) / 60.0
        + 0.002_56 * cos(omega);
    let declination_deg = asin_deg(sin(eps) * sin(longitude_deg));
    // The equation of time in radians of hour angle: four minutes of time per degree.
    let y = deg_to_rad(eps / 2.0).ptan() * deg_to_rad(eps / 2.0).ptan();
    let eot = y * sin(2.0 * mean_longitude) - 2.0 * eccentricity * sin(mean_anomaly)
        + 4.0 * eccentricity * y * sin(mean_anomaly) * cos(2.0 * mean_longitude)
        - 0.5 * y * y * sin(4.0 * mean_longitude)
        - 1.25 * eccentricity * eccentricity * sin(2.0 * mean_anomaly);
    Solar {
        longitude_deg,
        declination_deg,
        equation_of_time_min: MINUTES_PER_DEGREE * rad_to_deg(eot),
    }
}

impl Solar {
    /// The sun's hour angle at `moment`, degrees: 0 at local apparent noon, positive in the
    /// afternoon. NOAA: the true solar time in minutes is the clock time, the equation of time,
    /// four minutes per degree of longitude east, less the time zone.
    pub(crate) fn hour_angle_deg(&self, moment: &Moment) -> f64 {
        let true_solar_time = (moment.time_h * 60.0
            + self.equation_of_time_min
            + MINUTES_PER_DEGREE * moment.longitude_deg
            - 60.0 * moment.utc_offset_h)
            .rem_euclid(MINUTES_PER_DAY);
        true_solar_time / MINUTES_PER_DEGREE - 180.0
    }
}

/// A place in the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Horizontal {
    /// Compass direction, degrees clockwise from north, [0, 360).
    pub(crate) azimuth_deg: f64,
    /// Angle above the horizon, degrees; negative below it.
    pub(crate) elevation_deg: f64,
    /// Unit vector towards it in world axes (east +X, up +Y, north -Z); the zenith for
    /// non-finite input.
    pub(crate) direction: [f64; 3],
}

/// The place in the sky of the direction `(east, north, up)`, normalised. Non-finite input
/// gives the zenith and never panics.
pub(crate) fn of_enu(east: f64, north: f64, up: f64) -> Horizontal {
    let len = (east * east + north * north + up * up).sqrt();
    let direction = if len.is_finite() && len > 0.0 {
        [east / len, up / len, -north / len]
    } else {
        [0.0, 1.0, 0.0]
    };
    Horizontal {
        azimuth_deg: wrap_deg(atan2_deg(direction[0], -direction[2])),
        elevation_deg: rad_to_deg(direction[1].clamp(-1.0, 1.0).pasin()),
        direction,
    }
}

/// The place in the sky of a direction with declination `dec_deg` and hour angle `ha_deg`
/// (degrees) seen from `latitude_deg`: the spherical triangle of the zenith, the pole and the
/// direction.
pub(crate) fn horizontal(dec_deg: f64, ha_deg: f64, latitude_deg: f64) -> Horizontal {
    let (sin_lat, cos_lat) = sin_cos(latitude_deg);
    let (sin_dec, cos_dec) = sin_cos(dec_deg);
    let (sin_ha, cos_ha) = sin_cos(ha_deg);
    let east = -cos_dec * sin_ha;
    let north = cos_lat * sin_dec - sin_lat * cos_dec * cos_ha;
    let up = sin_lat * sin_dec + cos_lat * cos_dec * cos_ha;
    of_enu(east, north, up)
}

/// Where the moon stands, seen from the centre of the Earth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lunar {
    /// Ecliptic longitude of date, degrees.
    pub(crate) longitude_deg: f64,
    /// Ecliptic latitude of date, degrees.
    pub(crate) latitude_deg: f64,
    /// Distance from the centre of the Earth, kilometres.
    pub(crate) distance_km: f64,
    /// The ecliptic longitude of the sun of the same simple solar orbit, degrees: the phase is
    /// the angle between the two.
    pub(crate) sun_longitude_deg: f64,
}

/// The eccentric anomaly of Kepler's equation `e - ecc sin(e) = m` (radians), in radians, by
/// Newton's method in at most 30 rounds; whatever it reached if it does not settle.
fn kepler(m_rad: f64, ecc: f64) -> f64 {
    let mut e = m_rad;
    for _ in 0..30 {
        let delta = e - ecc * e.psin() - m_rad;
        e -= delta / (1.0 - ecc * e.pcos());
        if delta.abs() < 1e-12 {
            break;
        }
    }
    e
}

/// The sun of the lunar orbit's book: a Kepler orbit of eccentricity 0.016718 from 1980
/// January 0.0 (Duffett-Smith, ch. 5), giving its ecliptic longitude `day` days after the epoch
/// and the mean anomaly it was computed of.
fn simple_sun(day: f64) -> (f64, f64) {
    const ECCENTRICITY: f64 = 0.016_718;
    const LONGITUDE_AT_EPOCH: f64 = 278.833_540;
    const PERIHELION: f64 = 282.596_403;
    let mean_anomaly = wrap_deg(360.0 / 365.2422 * day + LONGITUDE_AT_EPOCH - PERIHELION);
    let eccentric = kepler(deg_to_rad(mean_anomaly), ECCENTRICITY);
    let true_anomaly = 2.0
        * rad_to_deg(
            (((1.0 + ECCENTRICITY) / (1.0 - ECCENTRICITY)).sqrt() * (eccentric / 2.0).ptan())
                .patan(),
        );
    (wrap_deg(true_anomaly + PERIHELION), mean_anomaly)
}

/// The moon `day` days after 1980 January 0.0: the lunar orbit of Peter Duffett-Smith,
/// *Practical Astronomy with your Calculator* (2nd ed., 1981), in the shape John Walker's
/// public-domain `moontool.c` (release 2.5) computes it. The mean longitude, anomaly and node
/// walk linearly; the evection, the annual equation and a correction term move the anomaly the
/// equation of the centre is taken of; the variation moves the longitude; the sun's eccentricity
/// moves the node. Exact to about 0.2 degree in the sky over 2003 to 2006 against JPL's
/// ephemeris (`docs/design/clock.md`).
pub(crate) fn lunar(day: f64) -> Lunar {
    const INCLINATION: f64 = 5.145_396;
    const ECCENTRICITY: f64 = 0.054_9;
    const SEMI_MAJOR_KM: f64 = 384_401.0;
    let (sun_longitude_deg, sun_anomaly) = simple_sun(day);
    let mean_longitude = wrap_deg(13.176_396_6 * day + 64.975_464);
    let mean_anomaly = wrap_deg(mean_longitude - 0.111_404_1 * day - 349.383_063);
    let node = wrap_deg(151.950_429 - 0.052_953_9 * day);

    let evection = 1.273_9 * sin(2.0 * (mean_longitude - sun_longitude_deg) - mean_anomaly);
    let annual = 0.185_8 * sin(sun_anomaly);
    let correction = 0.37 * sin(sun_anomaly);
    let corrected_anomaly = mean_anomaly + evection - annual - correction;
    let centre = 6.288_6 * sin(corrected_anomaly);
    let centre2 = 0.214 * sin(2.0 * corrected_anomaly);
    let longitude1 = mean_longitude + evection + centre - annual + centre2;
    let variation = 0.658_3 * sin(2.0 * (longitude1 - sun_longitude_deg));
    let longitude = longitude1 + variation;
    let corrected_node = node - 0.16 * sin(sun_anomaly);
    let from_node = longitude - corrected_node;
    Lunar {
        longitude_deg: wrap_deg(
            atan2_deg(sin(from_node) * cos(INCLINATION), cos(from_node)) + corrected_node,
        ),
        latitude_deg: asin_deg(sin(from_node) * sin(INCLINATION)),
        distance_km: SEMI_MAJOR_KM * (1.0 - ECCENTRICITY * ECCENTRICITY)
            / (1.0 + ECCENTRICITY * cos(corrected_anomaly + centre)),
        sun_longitude_deg,
    }
}

/// The unit vector towards ecliptic longitude `lon_deg` and latitude `lat_deg` of date, in
/// equatorial coordinates: x towards right ascension 0, z towards the north pole, the ecliptic
/// turned by the obliquity `eps_deg`.
pub(crate) fn equatorial_unit(lon_deg: f64, lat_deg: f64, eps_deg: f64) -> [f64; 3] {
    let (sin_lon, cos_lon) = sin_cos(lon_deg);
    let (sin_lat, cos_lat) = sin_cos(lat_deg);
    let (sin_eps, cos_eps) = sin_cos(eps_deg);
    let (x, y, z) = (cos_lon * cos_lat, sin_lon * cos_lat, sin_lat);
    [x, y * cos_eps - z * sin_eps, y * sin_eps + z * cos_eps]
}

impl Moment {
    /// The direction of a body seen from the observer rather than from the centre of the Earth:
    /// the parallax (up to a degree for the moon) is taken off the geocentric `unit` direction
    /// at `distance_km` by taking the observer's position away from it. The observer stands on a
    /// spherical Earth of radius [`EARTH_RADIUS_KM`] at the local sidereal time.
    pub(crate) fn topocentric(&self, unit: [f64; 3], distance_km: f64) -> Horizontal {
        let (sin_lst, cos_lst) = sin_cos(self.sidereal_deg());
        let (sin_lat, cos_lat) = sin_cos(self.latitude_deg);
        let rho = EARTH_RADIUS_KM + self.sea_level_m / 1000.0;
        let observer = [
            rho * cos_lat * cos_lst,
            rho * cos_lat * sin_lst,
            rho * sin_lat,
        ];
        let w = [
            distance_km * unit[0] - observer[0],
            distance_km * unit[1] - observer[1],
            distance_km * unit[2] - observer[2],
        ];
        let east = -sin_lst * w[0] + cos_lst * w[1];
        let north = -sin_lat * cos_lst * w[0] - sin_lat * sin_lst * w[1] + cos_lat * w[2];
        let up = cos_lat * cos_lst * w[0] + cos_lat * sin_lst * w[1] + sin_lat * w[2];
        of_enu(east, north, up)
    }
}
