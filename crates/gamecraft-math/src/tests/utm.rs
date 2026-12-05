use crate::utm::{Ellipsoid, UtmError, UtmZone, WGS84};

/// A test point of the UTM: its zone (and hemisphere), latitude and longitude in degrees, and
/// the easting and northing GeographicLib's GeoConvert (2.5.2) gives, to a nanometre.
struct Point {
    zone: u8,
    south: bool,
    lat: f64,
    lon: f64,
    easting: f64,
    northing: f64,
}

const fn n(zone: u8, lat: f64, lon: f64, easting: f64, northing: f64) -> Point {
    Point {
        zone,
        south: false,
        lat,
        lon,
        easting,
        northing,
    }
}

const fn s(zone: u8, lat: f64, lon: f64, easting: f64, northing: f64) -> Point {
    Point {
        zone,
        south: true,
        lat,
        lon,
        easting,
        northing,
    }
}

/// The error of a projection, in metres, over both axes.
fn error(p: &Point) -> f64 {
    let zone = UtmZone::new(p.zone, p.south).unwrap();
    let (e, n) = WGS84.forward(zone, p.lon, p.lat).unwrap();
    (e - p.easting).abs().max((n - p.northing).abs())
}

#[test]
fn the_zones_are_numbered_and_their_central_meridians_are_six_degrees_apart() {
    assert_eq!(UtmZone::new(0, false), None);
    assert_eq!(UtmZone::new(61, false), None);
    let (north31, south31) = (
        UtmZone::new(31, false).unwrap(),
        UtmZone::new(31, true).unwrap(),
    );
    for number in 1..=60 {
        let north = UtmZone::new(number, false).unwrap();
        let south = UtmZone::new(number, true).unwrap();
        assert_eq!(
            north.central_meridian_deg(),
            f64::from(number) * 6.0 - 183.0
        );
        assert_eq!(north.epsg(), 32_600 + u16::from(number));
        assert_eq!(south.epsg(), 32_700 + u16::from(number));
        assert_eq!(north.false_northing_m(), 0.0);
        assert_eq!(south.false_northing_m(), 10_000_000.0);
        assert_eq!(UtmZone::from_epsg(north.epsg()), Some(north));
        assert_eq!(UtmZone::from_epsg(south.epsg()), Some(south));
        assert_eq!(north.name(), format!("{number}N"));
        assert_eq!(south.name(), format!("{number}S"));
    }
    assert_eq!(UtmZone::from_method(16031), Some(north31));
    assert_eq!(UtmZone::from_method(16131), Some(south31));
    assert_eq!(UtmZone::from_method(32631), None);
    assert_eq!(UtmZone::from_epsg(4326), None);
    assert_eq!(UtmZone::from_epsg(32661), None);
    assert_eq!(UtmZone::from_epsg(32700), None);
    // The zone a longitude lies in: 0 degrees east is in zone 31, 180 in zone 1.
    assert_eq!(UtmZone::of_longitude(0.0).unwrap().number, 31);
    assert_eq!(UtmZone::of_longitude(180.0).unwrap().number, 1);
    assert_eq!(UtmZone::of_longitude(-180.0).unwrap().number, 1);
    assert_eq!(UtmZone::of_longitude(f64::NAN), None);
    assert_eq!(UtmZone::of_longitude(180.5), None);
}

#[test]
fn published_points_project_within_a_millimetre() {
    // GeographicLib's GeoConvert 2.5.2 (2026-12-05), standard zone unless a zone is named;
    // the series is Karney's (2011), eqs. 7-11, 13 and 14 to the sixth order.
    let points = [
        n(18, 40.5, -73.5, 627_103.087_305_462, 4_484_335.401_661_348),
        n(31, 0.0, 3.0, 500_000.0, 0.0),
        s(31, -30.0, 3.0, 500_000.0, 6_681_214.647_418_793),
        n(31, 45.0, 0.0, 263_553.973_898_792, 4_987_329.504_698_915),
        n(32, 60.0, 9.0, 500_000.0, 6_651_411.190_362_716),
        n(1, 80.5, -177.0, 500_000.0, 8_937_394.282_514_071),
        s(
            56,
            -33.8688,
            151.2093,
            334_368.633_648_096,
            6_250_948.345_385_008,
        ),
        n(30, 51.5, -0.127, 699_404.055_337_069, 5_709_343.191_357_653),
        s(
            30,
            -0.000_001,
            -3.000_000_1,
            499_999.988_872_504,
            9_999_999.889_469_953,
        ),
        n(31, 40.5, 0.0, 245_780.040_056_517, 4_487_579.255_488_162),
        s(31, -80.0, 6.0, 558_132.215_132_799, 1_116_915.044_051_695),
        n(18, 40.5, -75.0, 500_000.0, 4_483_254.731_816_707),
        n(31, 0.0, 0.0, 166_021.443_080_54, 0.0),
        s(31, -45.0, -3.0, 27_108.208_730_847, 4_999_508.994_538_561),
        n(31, 0.5, 3.0, 500_000.0, 55_265.037_142_649),
        n(1, 84.0, -177.0, 500_000.0, 9_328_093.830_560_51),
        n(31, 70.0, -9.0, 44_517.171_795_343, 7_810_897.730_920_66),
        s(
            60,
            -80.0,
            -179.9999,
            558_134.151_208_704,
            1_116_914.944_126_075,
        ),
    ];
    for p in &points {
        let e = error(p);
        assert!(
            e < 1e-3,
            "zone {} ({}, {}): off by {e} m",
            p.zone,
            p.lat,
            p.lon
        );
    }
}

#[test]
fn the_example_of_geo_convert_projects_to_the_metre() {
    // The examples GeoConvert's page prints: Cape Morris Jesup, 83:37:39 N 32:39:52 W, as
    // UTM 25n 504158 9286521 (to the metre there).
    let lat = 83.0 + 37.0 / 60.0 + 39.0 / 3600.0;
    let lon = -(32.0 + 39.0 / 60.0 + 52.0 / 3600.0);
    let zone = UtmZone::of_longitude(lon).unwrap();
    assert_eq!(zone.number, 25);
    let (e, n) = WGS84.forward(zone, lon, lat).unwrap();
    assert!(
        (e - 504_158.0).abs() < 0.5 && (n - 9_286_521.0).abs() < 0.5,
        "{e} {n}"
    );
}

#[test]
fn the_zone_edges_and_the_southern_false_northing_are_right() {
    // A point three degrees east of a central meridian at the equator lies on the zone's edge:
    // the standard rule puts it in the next zone, whose central meridian it is.
    let east_edge = UtmZone::of_longitude(9.0).unwrap();
    assert_eq!(east_edge.number, 32);
    let (e, n) = WGS84.forward(east_edge, 9.0, 0.0).unwrap();
    assert_eq!((e, n), (500_000.0, 0.0));
    // Three degrees east of zone 31's central meridian: as far east of it as 0 degrees east
    // (three degrees west) is west, by symmetry (166 021.443 is 333 978.557 from 500 000).
    let west = UtmZone::new(31, false).unwrap();
    let (e, n) = WGS84.forward(west, 6.0, 0.0).unwrap();
    assert!((e - 833_978.556_9).abs() < 1e-3, "{e}");
    assert!(n.abs() < 1e-6, "{n}");
    // South of the equator the northing counts up from the false northing.
    let (e, n) = WGS84
        .forward(UtmZone::new(31, true).unwrap(), 3.0, -0.5)
        .unwrap();
    assert!(e == 500_000.0, "{e}");
    assert!(
        (n - (10_000_000.0 - 55_265.037_142_649)).abs() < 1e-3,
        "{n}"
    );
    // A longitude that wraps round the globe: in zone 1 (its central meridian 177 west),
    // 180 east and 180 west are the same meridian, 3 degrees east of the central one.
    let zone1 = UtmZone::new(1, false).unwrap();
    let (a, b) = WGS84.forward(zone1, 180.0, 10.0).unwrap();
    let (c, d) = WGS84.forward(zone1, -180.0, 10.0).unwrap();
    assert!(
        (a - c).abs() < 1e-6 && (b - d).abs() < 1e-6,
        "{a} {b} {c} {d}"
    );
    assert!((a - 500_000.0).abs() > 100_000.0, "{a}");
}

#[test]
fn the_poles_the_equator_and_the_central_meridian_are_plain() {
    // On the central meridian the easting is the false easting and the northing the meridian
    // arc times the scale: 0 at the equator, and at the pole the quarter meridian of WGS 84
    // (10 001 965.729 m) times 0.999 6.
    const POLE_M: f64 = 9_997_964.943;
    let zone = UtmZone::new(31, false).unwrap();
    let (e, n) = WGS84.forward(zone, 3.0, 0.0).unwrap();
    assert_eq!((e, n), (500_000.0, 0.0));
    let (e, n) = WGS84.forward(zone, 3.0, 90.0).unwrap();
    assert_eq!(e, 500_000.0);
    assert!((n - POLE_M).abs() < 1e-3, "{n}");
    let (e, n) = WGS84
        .forward(UtmZone::new(31, true).unwrap(), 3.0, -90.0)
        .unwrap();
    assert_eq!(e, 500_000.0);
    assert!((n - (10_000_000.0 - POLE_M)).abs() < 1e-3, "{n}");
    // Off the central meridian at the pole: the pole is one point, whatever the longitude.
    let (_, n2) = WGS84.forward(zone, -2.5, 90.0).unwrap();
    assert!((n2 - POLE_M).abs() < 1e-3, "{n2}");
}

#[test]
fn bad_coordinates_are_errors_not_panics() {
    let zone = UtmZone::new(31, false).unwrap();
    for (lon, lat) in [
        (0.0, 90.5),
        (0.0, -91.0),
        (f64::NAN, 0.0),
        (0.0, f64::NAN),
        (f64::INFINITY, 0.0),
        (0.0, f64::NEG_INFINITY),
    ] {
        let e = WGS84.forward(zone, lon, lat).unwrap_err();
        assert!(matches!(e, UtmError::BadCoordinate { .. }), "{e}");
        assert!(e.to_string().contains("latitude") || e.to_string().contains("longitude"));
    }
    // A longitude out of [-180, 180] is an error too: wrap it first.
    assert!(WGS84.forward(zone, 180.5, 0.0).is_err());
    assert!(WGS84.forward(zone, -180.5, 0.0).is_err());
    assert!(WGS84.forward(zone, 180.0, 0.0).is_ok());
}

#[test]
fn the_ellipsoids_are_the_published_ones() {
    assert_eq!(WGS84.a_m, 6_378_137.0);
    assert!((WGS84.flattening - 1.0 / 298.257_223_563).abs() < 1e-18);
    assert_eq!(WGS84.k0, 0.9996);
    let e = Ellipsoid::new(f64::NAN, 0.0);
    assert!(
        e.forward(UtmZone::new(31, false).unwrap(), 0.0, 0.0)
            .is_err()
    );
    let e = Ellipsoid::new(6_378_137.0, -1.0);
    assert!(
        e.forward(UtmZone::new(31, false).unwrap(), 0.0, 0.0)
            .is_err()
    );
}
