//! The clock in the document: the date, the sun, the moon and the stars of a dated world, and
//! the world without a date that stays as it always was.
//!
//! The reference numbers are JPL's Horizons system (ssd.jpl.nasa.gov/api/horizons.api, solar
//! system model DE441), queried on 2026-11-30: the airless apparent right ascension and
//! declination as seen from the place, turned into azimuth and elevation by the hour-angle
//! formula with Meeus's mean sidereal time (*Astronomical Algorithms*, 12.4); and, for the
//! moon, the illuminated fraction and the sun-moon-earth angle as seen from the centre of the
//! Earth. `docs/design/clock.md` lists them with the query.

use crate::limits;
use crate::{Date, Environment, World};
use gamecraft_math::{Portable, deg_to_rad, wrap_deg};
use serde_json::{Value, json};

fn desert_site(date: &str, time_of_day_h: f64) -> Environment {
    Environment {
        date: Some(Date::parse(date).unwrap()),
        time_of_day_h,
        latitude_deg: 33.35,
        longitude_deg: 43.78,
        utc_offset_h: 3.0,
        ..Environment::default()
    }
}

fn unit(d: [f64; 3]) -> bool {
    ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() - 1.0).abs() < 1e-12
}

fn near(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: {actual} is not within {tolerance} of {expected}"
    );
}

#[test]
fn a_date_round_trips_through_its_text_and_its_days() {
    for (text, day_of_year) in [
        ("0001-01-01", 1),
        ("1969-12-31", 365),
        ("1970-01-01", 1),
        ("2000-02-29", 60),
        ("2000-12-31", 366),
        ("2004-11-08", 313),
        ("2100-02-28", 59),
        ("2100-03-01", 60),
        ("9999-12-31", 365),
    ] {
        let date = Date::parse(text).unwrap();
        assert_eq!(date.to_text(), text);
        assert_eq!(date.day_of_year(), day_of_year, "{text}");
        assert_eq!(Date::from_days(date.days()), Some(date), "{text}");
        assert_eq!(Date::from_day_of_year(date.year, day_of_year), Some(date));
        assert_eq!(
            serde_json::to_value(date).unwrap(),
            json!(text),
            "a date is written as its text"
        );
        assert_eq!(serde_json::from_value::<Date>(json!(text)).unwrap(), date);
    }
    assert_eq!(Date::from_day_of_year(2001, 366), None);
    assert_eq!(Date::from_day_of_year(2004, 0), None);
    assert_eq!(Date::from_days(i64::MAX), None);
}

#[test]
fn a_date_that_does_not_exist_is_refused_with_a_sentence() {
    for text in [
        "2004-13-01",
        "2003-02-29",
        "1900-02-29",
        "2004-11-32",
        "20041108",
        "2004-1-08",
        "2004-11-8",
        " 2004-11-08",
        "04-11-08",
        "10000-01-01",
        "0000-01-01",
        "x004-11-08",
        "",
    ] {
        let why = Date::parse(text).unwrap_err();
        assert!(why.contains(&format!("{text:?}")), "{why}");
        assert!(why.contains("YYYY-MM-DD, the year from 1 to 9999"), "{why}");
    }
    assert_eq!(Date::new(2004, 2, 30), None);
    assert_eq!(Date::new(2004, 0, 1), None);
    assert_eq!(Date::new(0, 1, 1), None);
    assert_eq!(Date::new(10_000, 1, 1), None);
    assert_eq!(
        Date::new(2004, 11, 8).map(|d| d.to_text()),
        Some("2004-11-08".into())
    );
}

#[test]
fn days_count_from_1970_and_follow_the_calendar() {
    assert_eq!(Date::new(1970, 1, 1).unwrap().days(), 0);
    assert_eq!(Date::new(1969, 12, 31).unwrap().days(), -1);
    assert_eq!(Date::new(2000, 1, 1).unwrap().days(), 10_957);
    assert_eq!(Date::new(2004, 11, 8).unwrap().days(), 12_730);
    assert_eq!(
        Date::new(2000, 1, 1).unwrap().days() - Date::new(1999, 12, 31).unwrap().days(),
        1
    );
    // Every day of two centuries reads back as the day after the one before.
    let mut date = Date::new(1899, 1, 1).unwrap();
    let end = Date::new(2101, 1, 1).unwrap();
    while date < end {
        let next = Date::from_days(date.days() + 1).unwrap();
        let (y, m, d) = (date.year, date.month, date.day);
        let expected = if d < Date::days_in_month(y, m) {
            Date::new(y, m, d + 1)
        } else if m < 12 {
            Date::new(y, m + 1, 1)
        } else {
            Date::new(y + 1, 1, 1)
        }
        .unwrap();
        assert_eq!(next, expected, "{date}");
        date = next;
    }
}

/// The sun of the formula the engine had before the clock, for a world without a date.
fn old_sun(env: &Environment) -> [f64; 3] {
    let turn = 2.0 * core::f64::consts::PI * (284.0 + f64::from(env.day_of_year)) / 365.0;
    let declination = deg_to_rad(23.44 * turn.psin());
    let hour_angle = deg_to_rad(15.0 * (env.time_of_day_h - 12.0));
    let (sin_lat, cos_lat) = deg_to_rad(env.latitude_deg).psin_cos();
    let (sin_dec, cos_dec) = declination.psin_cos();
    let (sin_h, cos_h) = hour_angle.psin_cos();
    let east = -cos_dec * sin_h;
    let north = cos_lat * sin_dec - sin_lat * cos_dec * cos_h;
    let up = sin_lat * sin_dec + cos_lat * cos_dec * cos_h;
    [east, up, -north]
}

#[test]
fn a_world_without_a_date_keeps_the_sun_it_always_had() {
    for lat in [-90.0, -45.0, 0.0, 23.0, 50.85, 89.9, 90.0] {
        for day in [1, 81, 172, 266, 355, 366] {
            for i in 0..48 {
                let mut env = Environment {
                    latitude_deg: lat,
                    day_of_year: day,
                    time_of_day_h: f64::from(i) * 0.5,
                    ..Environment::default()
                };
                env.day_of_year = day;
                let s = env.sun();
                // The old direction, before it is normalised again: the same bits.
                let old = old_sun(&env);
                // Added in the order the engine adds them, so the bits are the same.
                let len = (old[0] * old[0] + old[2] * old[2] + old[1] * old[1]).sqrt();
                for k in 0..3 {
                    assert_eq!(s.direction[k], old[k] / len, "{env:?}");
                }
                assert!(
                    !env.clock_runs(),
                    "a world without a date has no running clock"
                );
                assert_eq!(env.day_of_year(), day);
                // Longitude, time zone and time scale are read, but change nothing here.
                env.longitude_deg = 43.78;
                env.utc_offset_h = 3.0;
                let again = env.sun();
                assert_eq!(again, s);
                env.time_scale = 60.0;
                assert!(
                    env.clock_runs(),
                    "a time scale other than 1 makes the clock run"
                );
            }
        }
    }
}

#[test]
fn desert_site_at_night_has_the_sun_and_moon_of_jpl_horizons() {
    // 33.35 N, 43.78 E, UTC+3, the night of 8 to 9 November 2004. Horizons, airless apparent
    // topocentric RA/DEC: sun 224.24909/-16.83400 (19:00 UT), 224.46139/-16.89365 (00:00 UT);
    // moon 179.22910/3.14101 and 182.21789/1.89454. By the hour angle: see `near` below. The
    // moon's lit fraction (geocentric): 17.394 % and 15.743 %; sun-moon-earth 130.70 and
    // 133.24 degrees: a waning crescent, as it was that night.
    let evening = desert_site("2004-11-08", 22.0);
    assert!(evening.clock_runs());
    let sun = evening.sun();
    near(sun.azimuth_deg, 297.368, 0.1, "sun azimuth at 22:00");
    near(sun.elevation_deg, -60.520, 0.1, "sun elevation at 22:00");
    assert!(unit(sun.direction));
    let moon = evening.moon();
    near(moon.azimuth_deg, 28.309, 0.5, "moon azimuth at 22:00");
    near(moon.elevation_deg, -49.800, 0.5, "moon elevation at 22:00");
    assert!(!moon.above_horizon, "the moon has set at 22:00");
    near(
        moon.illuminated,
        0.173_94,
        0.01,
        "moon illuminated at 22:00",
    );
    assert!(!moon.waxing, "a waning crescent");
    near(
        moon.phase_angle_deg,
        130.698,
        3.0,
        "sun-moon-earth at 22:00",
    );
    assert!(unit(moon.direction));

    let dawn = desert_site("2004-11-09", 3.0);
    let sun = dawn.sun();
    near(sun.azimuth_deg, 81.148, 0.1, "sun azimuth at 03:00");
    near(sun.elevation_deg, -44.138, 0.1, "sun elevation at 03:00");
    let moon = dawn.moon();
    near(moon.azimuth_deg, 88.455, 0.5, "moon azimuth at 03:00");
    near(moon.elevation_deg, 1.098, 0.5, "moon elevation at 03:00");
    assert!(
        moon.above_horizon,
        "the crescent rises in the east before dawn"
    );
    near(
        moon.illuminated,
        0.157_43,
        0.01,
        "moon illuminated at 03:00",
    );
    assert!(!moon.waxing);
    near(
        moon.phase_angle_deg,
        133.243,
        3.0,
        "sun-moon-earth at 03:00",
    );
}

#[test]
fn the_phase_is_full_at_the_eclipse_and_new_four_days_later() {
    // Horizons (geocentric): 2004-10-28 03:00 UT the full moon of the eclipse, 99.999 % lit,
    // 0.27 degrees sun-moon-earth; 2004-11-12 14:11 UT new moon, 0.021 %, 178.34 degrees;
    // 2004-11-17 20:00 UT first quarter past, 34.38 %, 108.21 degrees, waxing. The lit fraction
    // is within 0.3 % of Horizons's over a lunation; the instant of new or full moon within
    // about half an hour (the orbit is that of a pocket calculator's).
    let at = |date: &str, h: f64| Environment {
        date: Some(Date::parse(date).unwrap()),
        time_of_day_h: h,
        ..Environment::default()
    };
    let full = at("2004-10-28", 3.05).moon();
    near(full.illuminated, 0.999_99, 0.001, "full moon");
    assert!(full.phase_angle_deg < 1.5, "{full:?}");
    // An hour before and after new moon (14:11 UT): the lit sliver changes side.
    let before = at("2004-11-12", 13.0).moon();
    assert!(before.illuminated < 0.000_5 && !before.waxing, "{before:?}");
    assert!(before.phase_angle_deg > 177.0, "{before:?}");
    let after = at("2004-11-12", 15.0).moon();
    assert!(after.illuminated < 0.001 && after.waxing, "{after:?}");
    let new = at("2004-11-12", 14.0).moon();
    assert!(new.illuminated < 0.000_5, "{new:?}");
    let quarter = at("2004-11-17", 20.0).moon();
    near(quarter.illuminated, 0.343_8, 0.01, "waxing moon");
    assert!(quarter.waxing, "east of the sun");
    near(quarter.phase_angle_deg, 108.21, 3.0, "waxing moon's angle");
}

#[test]
fn a_summer_noon_sun_at_a_mid_latitude_is_high_in_the_south() {
    // Brussels, 50.85 N, 4.35 E, UTC+2, 21 June 2004 at 12:00. Horizons, airless apparent
    // topocentric RA/DEC 90.39315/23.43901: azimuth 133.851, elevation 55.960.
    let brussels = |h: f64| Environment {
        date: Some(Date::parse("2004-06-21").unwrap()),
        time_of_day_h: h,
        latitude_deg: 50.85,
        longitude_deg: 4.35,
        utc_offset_h: 2.0,
        ..Environment::default()
    };
    let noon = brussels(12.0).sun();
    near(noon.azimuth_deg, 133.851, 0.1, "azimuth at 12:00 CEST");
    near(noon.elevation_deg, 55.960, 0.1, "elevation at 12:00 CEST");
    // The highest point of the day: 90 - latitude + declination, at an azimuth of 180.
    let mut best = noon;
    for i in 0..24 * 60 {
        let s = brussels(11.0 + f64::from(i) / 60.0).sun();
        if s.elevation_deg > best.elevation_deg {
            best = s;
        }
    }
    near(best.elevation_deg, 62.59, 0.05, "the highest point");
    // Due south at the highest point (to the minute the samples are taken in).
    near(
        best.azimuth_deg,
        180.0,
        0.5,
        "due south at the highest point",
    );
    // In Brussels the sun is never at the zenith: 23.44 degrees less than the pole's distance.
    assert!(best.elevation_deg < 63.0 && best.elevation_deg > 62.0);
    assert!(brussels(0.0).sun().elevation_deg < -10.0, "night");
}

#[test]
fn the_sidereal_time_is_meeus_s_and_turns_with_the_longitude() {
    // Meeus, *Astronomical Algorithms*, example 12.a: at 1987 April 10, 0h UT the mean sidereal
    // time at Greenwich is 13h 10m 46.3668s, 197.6932 degrees.
    let at_greenwich = Environment {
        date: Some(Date::parse("1987-04-10").unwrap()),
        time_of_day_h: 0.0,
        ..Environment::default()
    };
    near(at_greenwich.sidereal_rotation(), 197.6932, 0.001, "GMST");
    let east = Environment {
        longitude_deg: 43.78,
        ..at_greenwich
    };
    near(
        east.sidereal_rotation(),
        43.78 + 197.6932,
        0.001,
        "local sidereal time",
    );
    let west = Environment {
        longitude_deg: -150.0,
        ..at_greenwich
    };
    near(
        west.sidereal_rotation(),
        wrap_deg(197.6932 - 150.0),
        0.001,
        "west is behind",
    );
    // A day later the sky has turned a little more than a full turn.
    let next_day = Environment {
        date: Some(Date::parse("1987-04-11").unwrap()),
        ..at_greenwich
    };
    // A sidereal day is 3 m 56 s shorter than a solar one: 0.9856 degrees short of a turn.
    near(
        wrap_deg(next_day.sidereal_rotation() - at_greenwich.sidereal_rotation()),
        0.985_6,
        0.001,
        "a sidereal day",
    );
}

#[test]
fn a_world_without_a_date_still_has_a_moon_and_stars() {
    for day in [1, 172, 366] {
        for i in 0..24 {
            let env = Environment {
                day_of_year: day,
                time_of_day_h: f64::from(i) * 1.0,
                ..Environment::default()
            };
            let moon = env.moon();
            assert!(unit(moon.direction), "{moon:?}");
            assert!((0.0..360.0).contains(&moon.azimuth_deg));
            assert!((-90.0..=90.0).contains(&moon.elevation_deg));
            assert!((0.0..=1.0).contains(&moon.illuminated));
            assert!((0.0..=180.0).contains(&moon.phase_angle_deg));
            assert!((0.0..360.0).contains(&env.sidereal_rotation()));
        }
    }
}

#[test]
fn sky_positions_are_always_unit_and_in_range() {
    for lat in [-90.0, -45.0, 0.0, 33.35, 50.85, 89.9, 90.0] {
        for lon in [-180.0, -75.0, 0.0, 43.78, 180.0] {
            for date in [
                "1900-01-01",
                "1970-07-20",
                "2004-11-08",
                "2026-06-21",
                "9999-12-31",
            ] {
                for i in 0..24 {
                    let env = Environment {
                        date: Some(Date::parse(date).unwrap()),
                        time_of_day_h: f64::from(i) * 1.0 + 0.5,
                        latitude_deg: lat,
                        longitude_deg: lon,
                        utc_offset_h: -7.0,
                        ..Environment::default()
                    };
                    let sun = env.sun();
                    let moon = env.moon();
                    assert!(unit(sun.direction) && unit(moon.direction), "{env:?}");
                    assert!((0.0..360.0).contains(&sun.azimuth_deg));
                    assert!((-90.0..=90.0).contains(&sun.elevation_deg));
                    assert!((0.0..360.0).contains(&moon.azimuth_deg));
                    assert!((-90.0..=90.0).contains(&moon.elevation_deg));
                    assert_eq!(moon.above_horizon, moon.elevation_deg > 0.0);
                    let up = deg_to_rad(sun.elevation_deg).psin();
                    near(
                        up,
                        sun.direction[1],
                        1e-9,
                        "the elevation is the up component",
                    );
                    assert!((0.0..360.0).contains(&env.sidereal_rotation()));
                }
            }
        }
    }
}

#[test]
fn a_hostile_dated_environment_does_not_panic() {
    let mut env = desert_site("2004-11-08", 22.0);
    env.latitude_deg = f64::NAN;
    env.time_of_day_h = f64::INFINITY;
    assert!(unit(env.sun().direction));
    assert!(unit(env.moon().direction));
    assert!((0.0..360.0).contains(&env.sidereal_rotation()));
    env.latitude_deg = 1e300;
    env.longitude_deg = -1e300;
    env.sea_level_m = 0.0;
    assert!(unit(env.moon().direction));
}

#[test]
fn an_environment_is_written_with_the_clock_only_when_it_has_one() {
    let plain: Value = serde_json::to_value(Environment::default()).unwrap();
    for key in ["date", "longitude_deg", "utc_offset_h", "time_scale"] {
        assert!(plain.get(key).is_none(), "{key} is left out at the default");
    }
    let mut dated = desert_site("2004-11-08", 22.0);
    dated.time_scale = 60.0;
    let dated: Value = serde_json::to_value(&dated).unwrap();
    assert_eq!(dated["date"], json!("2004-11-08"));
    assert_eq!(dated["longitude_deg"], json!(43.78));
    assert_eq!(dated["utc_offset_h"], json!(3.0));
    assert_eq!(dated["time_scale"], json!(60.0));
    // The time scale 1 is the default and is left out.
    let mut one = desert_site("2004-11-08", 22.0);
    one.time_scale = 1.0;
    assert!(
        serde_json::to_value(&one)
            .unwrap()
            .get("time_scale")
            .is_none()
    );
    // Read back.
    let back: Environment = serde_json::from_value(dated).unwrap();
    assert_eq!(back.time_scale, 60.0);
    assert_eq!(back.date.map(|d| d.to_text()), Some("2004-11-08".into()));
}

#[test]
fn a_document_refuses_a_date_that_is_not_one_and_names_the_field() {
    let text = r#"{"gamecraft": 1, "name": "Night", "environment": {"date": "2004-13-01"}}"#;
    let why = World::from_json(text).unwrap_err().to_string();
    assert!(why.contains("environment.date"), "{why}");
    assert!(why.contains(r#""2004-13-01""#), "{why}");
    assert!(why.contains("YYYY-MM-DD"), "{why}");
}

#[test]
fn the_environment_checks_the_place_and_the_clock() {
    let check = |env: &Environment, field: &str| {
        let why = env.validate().unwrap_err().to_string();
        assert!(why.contains(&format!("environment.{field}")), "{why}");
    };
    let mut env = desert_site("2004-11-08", 22.0);
    assert_eq!(env.validate(), Ok(()));
    env.date = Some(Date {
        year: 2004,
        month: 2,
        day: 30,
    });
    check(&env, "date");
    env.date = Some(Date::parse("2004-11-08").unwrap());
    env.longitude_deg = 180.5;
    check(&env, "longitude_deg");
    env.longitude_deg = limits::LONGITUDE_MAX_DEG;
    assert_eq!(env.validate(), Ok(()));
    env.utc_offset_h = 15.0;
    check(&env, "utc_offset_h");
    env.utc_offset_h = limits::UTC_OFFSET_MIN_H;
    assert_eq!(env.validate(), Ok(()));
    env.time_scale = -0.5;
    check(&env, "time_scale");
    env.time_scale = limits::TIME_SCALE_MAX + 1.0;
    check(&env, "time_scale");
    env.time_scale = f64::NAN;
    check(&env, "time_scale");
    env.time_scale = 0.0;
    assert_eq!(env.validate(), Ok(()));
}
