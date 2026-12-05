//! The Universal Transverse Mercator (UTM) projection of the WGS 84 ellipsoid: longitude and
//! latitude in degrees to easting and northing in metres, deterministic on every platform.
//!
//! The series is Krueger's, taken to the sixth order in the third flattening as Charles
//! Karney published it in *Transverse Mercator with an accuracy of a few nanometers* (2011;
//! `ATTRIBUTION.md`): equations 7 to 11, 13 and 14 of that paper, written here from the
//! paper. Within 3900 km of the central meridian the truncation error is below 5 nm; the
//! tests hold it to a millimetre against published points. Every transcendental function
//! goes through [`Portable`](crate::Portable), so the bits are the same natively and in wasm.

use crate::{Portable, deg_to_rad};

/// The WGS 84 ellipsoid with UTM's scale on the central meridian.
pub const WGS84: Ellipsoid = Ellipsoid {
    a_m: 6_378_137.0,
    flattening: 1.0 / 298.257_223_563,
    k0: 0.999_6,
};

/// The easting of the central meridian, metres.
pub const FALSE_EASTING_M: f64 = 500_000.0;
/// The northing of the equator in the southern hemisphere, metres.
pub const FALSE_NORTHING_S_M: f64 = 10_000_000.0;
/// The lowest zone number.
pub const ZONE_MIN: u8 = 1;
/// The highest zone number.
pub const ZONE_MAX: u8 = 60;
/// The EPSG code of WGS 84 / UTM zone 1 N; the northern zones count up from here.
pub const EPSG_UTM_NORTH_FIRST: u16 = 32_601;
/// The EPSG code of WGS 84 / UTM zone 1 S; the southern zones count up from here.
pub const EPSG_UTM_SOUTH_FIRST: u16 = 32_701;
/// The width of a zone, degrees of longitude.
const ZONE_WIDTH_DEG: f64 = 6.0;

/// One UTM zone of WGS 84: a number from 1 to 60 and a hemisphere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UtmZone {
    /// 1 to 60, counted eastwards from 180 degrees west: zone 31 lies between 0 and 6 degrees
    /// east.
    pub number: u8,
    /// South of the equator: the northing counts up from [`FALSE_NORTHING_S_M`].
    pub south: bool,
}

impl UtmZone {
    /// The zone `number` (1 to 60) of a hemisphere; `None` for another number.
    pub fn new(number: u8, south: bool) -> Option<UtmZone> {
        (ZONE_MIN..=ZONE_MAX)
            .contains(&number)
            .then_some(UtmZone { number, south })
    }

    /// The zone a longitude lies in (a boundary belongs to the zone east of it), in the
    /// northern hemisphere. `None` for a longitude outside -180 to 180 or not finite.
    pub fn of_longitude(lon_deg: f64) -> Option<UtmZone> {
        if !(lon_deg.is_finite() && (-180.0..=180.0).contains(&lon_deg)) {
            return None;
        }
        // 180 degrees east is zone 1's western edge, as 180 west is.
        let east = if lon_deg == 180.0 {
            0.0
        } else {
            lon_deg + 180.0
        };
        // Zones are counted from 1, so the first is 0 to 6 degrees east of 180 west.
        let number = ((east / ZONE_WIDTH_DEG).floor() as u8).saturating_add(ZONE_MIN);
        Some(UtmZone {
            number,
            south: false,
        })
    }

    /// The zone a point lies in by the standard rule: the zone of its longitude, southern
    /// when its latitude is below 0. `None` for a coordinate outside its range.
    pub fn standard(lon_deg: f64, lat_deg: f64) -> Option<UtmZone> {
        if !(lat_deg.is_finite() && (-90.0..=90.0).contains(&lat_deg)) {
            return None;
        }
        Self::of_longitude(lon_deg).map(|zone| UtmZone {
            south: lat_deg < 0.0,
            ..zone
        })
    }

    /// Its EPSG code: 32601 to 32660 in the north, 32701 to 32760 in the south.
    pub fn epsg(&self) -> u16 {
        let first = if self.south {
            EPSG_UTM_SOUTH_FIRST
        } else {
            EPSG_UTM_NORTH_FIRST
        };
        first + u16::from(self.number) - 1
    }

    /// The WGS 84 / UTM zone of an EPSG code, `None` for any other code.
    pub fn from_epsg(epsg: u16) -> Option<UtmZone> {
        let (first, south) = if (EPSG_UTM_NORTH_FIRST..=EPSG_UTM_NORTH_FIRST + 59).contains(&epsg) {
            (EPSG_UTM_NORTH_FIRST, false)
        } else if (EPSG_UTM_SOUTH_FIRST..=EPSG_UTM_SOUTH_FIRST + 59).contains(&epsg) {
            (EPSG_UTM_SOUTH_FIRST, true)
        } else {
            return None;
        };
        UtmZone::new((epsg - first + 1) as u8, south)
    }

    /// The zone of a projection method's EPSG code, as a user-defined GeoTIFF names it in
    /// its ProjectionGeoKey: 16001 to 16060 are the northern zones, 16101 to 16160 the
    /// southern. `None` for any other code.
    pub fn from_method(code: u16) -> Option<UtmZone> {
        let (first, south) = if (16001..=16060).contains(&code) {
            (16001, false)
        } else if (16101..=16160).contains(&code) {
            (16101, true)
        } else {
            return None;
        };
        UtmZone::new((code - first + 1) as u8, south)
    }

    /// Its central meridian, degrees east: 6 x number - 183.
    pub fn central_meridian_deg(&self) -> f64 {
        f64::from(self.number) * ZONE_WIDTH_DEG - 183.0
    }

    /// The longitudes of its edges, degrees east: the central meridian plus and minus 3.
    pub fn edges_deg(&self) -> (f64, f64) {
        let cm = self.central_meridian_deg();
        (cm - ZONE_WIDTH_DEG / 2.0, cm + ZONE_WIDTH_DEG / 2.0)
    }

    /// The easting of its central meridian, metres.
    pub fn false_easting_m(&self) -> f64 {
        FALSE_EASTING_M
    }

    /// The northing of the equator, metres: 0 in the north, 10 000 000 in the south.
    pub fn false_northing_m(&self) -> f64 {
        if self.south { FALSE_NORTHING_S_M } else { 0.0 }
    }

    /// Its name as a map prints it: `31N`, `31S`.
    pub fn name(&self) -> String {
        format!("{}{}", self.number, if self.south { 'S' } else { 'N' })
    }
}

/// An ellipsoid of revolution and the scale of its transverse Mercator projection on the
/// central meridian.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipsoid {
    /// The equatorial radius, metres.
    pub a_m: f64,
    /// The flattening: (a - b) / a.
    pub flattening: f64,
    /// The scale on the central meridian (0.9996 for UTM).
    pub k0: f64,
}

/// Why a point was not projected.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UtmError {
    /// A longitude outside -180 to 180 or a latitude outside -90 to 90, or a number that is
    /// not finite; `axis` names it.
    BadCoordinate { axis: &'static str, value: f64 },
    /// The ellipsoid is not one: a radius or a flattening out of range, or a scale below 0.
    BadEllipsoid,
    /// The point lies too far from the central meridian for the series: the projection has
    /// no finite value there (its branch point is near 82 degrees of longitude difference).
    TooFarFromCentralMeridian,
}

impl std::fmt::Display for UtmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UtmError::BadCoordinate { axis, value } => write!(
                f,
                "`{axis}` is {value}; it must be a finite number of degrees within {}",
                if *axis == "latitude" {
                    "-90 to 90"
                } else {
                    "-180 to 180"
                }
            ),
            UtmError::BadEllipsoid => write!(
                f,
                "the ellipsoid is not one: its radius must be above 0, its flattening below 1 \
                 and its scale above 0"
            ),
            UtmError::TooFarFromCentralMeridian => write!(
                f,
                "the point lies too far from the central meridian to project (the series \
                 does not converge there)"
            ),
        }
    }
}

impl Ellipsoid {
    /// The ellipsoid of radius `a_m` and flattening `flattening`, at UTM's scale.
    pub const fn new(a_m: f64, flattening: f64) -> Ellipsoid {
        Ellipsoid {
            a_m,
            flattening,
            k0: 0.999_6,
        }
    }

    /// The easting and northing of WGS 84 longitude `lon_deg` and latitude `lat_deg` (both
    /// in degrees) in `zone`, in metres: Krueger's series to the sixth order in the third
    /// flattening (Karney 2011, equations 7 to 11, 13 and 14), with the zone's false easting
    /// and northing. A coordinate outside its range, an ellipsoid that is not one, or a point
    /// so far from the central meridian that the series gives nothing finite, is an error.
    pub fn forward(
        &self,
        zone: UtmZone,
        lon_deg: f64,
        lat_deg: f64,
    ) -> Result<(f64, f64), UtmError> {
        if !(lon_deg.is_finite() && (-180.0..=180.0).contains(&lon_deg)) {
            return Err(UtmError::BadCoordinate {
                axis: "longitude",
                value: lon_deg,
            });
        }
        if !(lat_deg.is_finite() && (-90.0..=90.0).contains(&lat_deg)) {
            return Err(UtmError::BadCoordinate {
                axis: "latitude",
                value: lat_deg,
            });
        }
        if !self.is_one() {
            return Err(UtmError::BadEllipsoid);
        }
        let planar = series(self, wrap(lon_deg - zone.central_meridian_deg()), lat_deg);
        let Some((xi, eta)) = planar else {
            return Err(UtmError::TooFarFromCentralMeridian);
        };
        // Equation 13: the scale on the central meridian and the radius A of the circle a
        // meridian closes, with the zone's false easting and northing.
        let scale = self.k0 * self.meridian_radius_m();
        Ok((
            scale * eta + zone.false_easting_m(),
            scale * xi + zone.false_northing_m(),
        ))
    }

    /// The eccentricity e = sqrt(f (2 - f)).
    fn eccentricity(&self) -> f64 {
        (self.flattening * (2.0 - self.flattening)).sqrt()
    }

    /// The third flattening n = f / (2 - f), the parameter of Krueger's series.
    fn third_flattening(&self) -> f64 {
        self.flattening / (2.0 - self.flattening)
    }

    /// The radius A of equation 14: a quarter meridian is A times pi / 2, so the rectifying
    /// latitude xi of the series gives the meridian arc as A x xi.
    fn meridian_radius_m(&self) -> f64 {
        let n = self.third_flattening();
        self.a_m / (1.0 + n) * (1.0 + n * n * (0.25 + n * n * (1.0 / 64.0 + n * n / 256.0)))
    }

    /// Whether the ellipsoid is one: a radius above 0, a flattening below 1 and a scale
    /// above 0, all finite.
    fn is_one(&self) -> bool {
        self.a_m.is_finite()
            && self.a_m > 0.0
            && self.flattening.is_finite()
            && self.flattening < 1.0
            && self.k0.is_finite()
            && self.k0 > 0.0
    }
}

/// Wraps an angle in degrees into (-180, 180].
fn wrap(deg: f64) -> f64 {
    let r = deg - 360.0 * ((deg + 180.0) / 360.0).floor();
    if r <= -180.0 { r + 360.0 } else { r }
}

/// Krueger's coefficients of 2011 (Karney, eq. 35): the alpha of each order as a polynomial
/// in n, highest power first, so a Horner scheme evaluates them.
const ALPHA: [[f64; 7]; 6] = [
    [
        7_891.0 / 37_800.0,
        -127.0 / 288.0,
        41.0 / 180.0,
        5.0 / 16.0,
        -2.0 / 3.0,
        1.0 / 2.0,
        0.0,
    ],
    [
        -1_983_433.0 / 1_935_360.0,
        281.0 / 630.0,
        557.0 / 1_440.0,
        -3.0 / 5.0,
        13.0 / 48.0,
        0.0,
        0.0,
    ],
    [
        167_603.0 / 181_440.0,
        15_061.0 / 26_880.0,
        -103.0 / 140.0,
        61.0 / 240.0,
        0.0,
        0.0,
        0.0,
    ],
    [
        6_601_661.0 / 7_257_600.0,
        -179.0 / 168.0,
        49_561.0 / 161_280.0,
        0.0,
        0.0,
        0.0,
        0.0,
    ],
    [
        -3_418_889.0 / 1_995_840.0,
        34_729.0 / 80_640.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
    ],
    [212_378_941.0 / 319_334_400.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
];

/// The series from the ellipsoid to the plane (Karney 2011, equations 7 to 11): the
/// rectifying coordinates (xi, eta), in radians on a sphere of radius A, of the point at
/// `lon_deg` east of the central meridian and `lat_deg` north. `None` where the series has
/// no finite value: too far from the central meridian.
fn series(ellipsoid: &Ellipsoid, lon_deg: f64, lat_deg: f64) -> Option<(f64, f64)> {
    let lam = deg_to_rad(wrap(lon_deg));
    let phi = deg_to_rad(lat_deg);
    let e = ellipsoid.eccentricity();
    let n = ellipsoid.third_flattening();
    let (sin_phi, cos_phi) = phi.psin_cos();
    let (sin_lam, cos_lam) = lam.psin_cos();
    // Equation 7 with 8 and 9: tau is tan of the latitude, tau' of the conformal latitude.
    let tau = sin_phi / cos_phi;
    let sigma = (e * (e * sin_phi).patanh()).psinh();
    let tau1 = tau * (1.0 + sigma * sigma).sqrt() - sigma * (1.0 + tau * tau).sqrt();
    // Equation 10: the Gauss-Schreiber coordinates.
    let xi1 = tau1.patan2(cos_lam);
    let eta1 = (sin_lam / (tau1 * tau1 + cos_lam * cos_lam).sqrt()).pasinh();
    // Equation 11: Krueger's series, each coefficient a polynomial in n evaluated by Horner's
    // scheme, at the multiples of the Gauss-Schreiber coordinates.
    let mut xi = xi1;
    let mut eta = eta1;
    let (a, b) = (2.0 * xi1, 2.0 * eta1);
    for (j, alpha) in ALPHA.iter().enumerate() {
        let coefficient = alpha.iter().fold(0.0, |acc, &c| acc * n + c);
        let angle = a * (j as f64 + 1.0);
        let hyperbolic = b * (j as f64 + 1.0);
        xi += coefficient * angle.psin() * hyperbolic.pcosh();
        eta += coefficient * angle.pcos() * hyperbolic.psinh();
    }
    (xi.is_finite() && eta.is_finite()).then_some((xi, eta))
}
