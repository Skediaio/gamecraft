//! A pack's map sheet, its world-to-image transform and grid references.

use gamecraft_math::{Portable, rad_to_deg};
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Map, Value};

const GRID_WRAP_M: f64 = 100_000.0;

/// Two corresponding points in world metres and image pixels.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorldToImage {
    /// First world point, `[x, z]`.
    pub a: [f64; 2],
    /// First image point, `[u, v]`.
    pub a_px: [f64; 2],
    /// Second world point, `[x, z]`.
    pub b: [f64; 2],
    /// Second image point, `[u, v]`.
    pub b_px: [f64; 2],
}

/// The grid's origin, drawn square size and number of reference digits.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MapGrid {
    /// Origin in world metres, `[x, z]`.
    pub origin_m: [f64; 2],
    /// Size of a drawn grid square in metres.
    pub square_m: f64,
    /// Total digits in a reference: 4, 6, 8 or 10.
    pub figures: u8,
}

/// A map image and the data that relates it to the world.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MapSheet {
    /// Plain name of the sheet.
    pub name: String,
    /// Relative path of the image in the pack.
    pub image: String,
    /// Control points of the similarity transform.
    pub world_to_image: WorldToImage,
    /// Grid displayed on the sheet.
    pub grid: MapGrid,
}

impl<'de> Deserialize<'de> for MapSheet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_value(&value).map_err(de::Error::custom)
    }
}

impl MapSheet {
    /// Reads and validates a sheet from JSON, naming any invalid field.
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("map sheet: {e}"))
    }

    fn from_value(value: &Value) -> Result<Self, String> {
        let root = object(value, "map", &["name", "image", "world_to_image", "grid"])?;
        let transform = object(
            field(root, "world_to_image", "world_to_image")?,
            "world_to_image",
            &["a", "a_px", "b", "b_px"],
        )?;
        let grid = object(
            field(root, "grid", "grid")?,
            "grid",
            &["origin_m", "square_m", "figures"],
        )?;
        let sheet = Self {
            name: read(root, "name", "name")?,
            image: read(root, "image", "image")?,
            world_to_image: WorldToImage {
                a: read(transform, "a", "world_to_image.a")?,
                a_px: read(transform, "a_px", "world_to_image.a_px")?,
                b: read(transform, "b", "world_to_image.b")?,
                b_px: read(transform, "b_px", "world_to_image.b_px")?,
            },
            grid: MapGrid {
                origin_m: read(grid, "origin_m", "grid.origin_m")?,
                square_m: read(grid, "square_m", "grid.square_m")?,
                figures: read(grid, "figures", "grid.figures")?,
            },
        };
        sheet.validate()?;
        Ok(sheet)
    }

    /// Checks the sheet, including values supplied programmatically.
    pub fn validate(&self) -> Result<(), String> {
        if !crate::is_plain_name(&self.name) {
            return Err(
                "name must be a plain name of 1 to 64 ASCII letters, digits, `-` or `_`".into(),
            );
        }
        if self.image.is_empty()
            || self.image.starts_with('/')
            || self.image.contains('\\')
            || self
                .image
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == "..")
        {
            return Err("image must be a plain relative path inside the pack".into());
        }
        let t = &self.world_to_image;
        for (field, point) in [
            ("world_to_image.a", t.a),
            ("world_to_image.b", t.b),
            ("world_to_image.a_px", t.a_px),
            ("world_to_image.b_px", t.b_px),
            ("grid.origin_m", self.grid.origin_m),
        ] {
            if !point.into_iter().all(f64::is_finite) {
                return Err(format!("{field} must contain finite numbers"));
            }
        }
        let world = delta(t.a, t.b);
        let image = delta(t.a_px, t.b_px);
        let [wx, wz] = world;
        let [iu, iv] = image;
        let world_len = wx.phypot(wz);
        let image_len = iu.phypot(iv);
        if !world_len.is_finite() || world_len == 0.0 {
            return Err("world_to_image.b must be distinct from a, at a finite distance".into());
        }
        if !image_len.is_finite() || image_len == 0.0 {
            return Err(
                "world_to_image.b_px must be distinct from a_px, at a finite distance".into(),
            );
        }
        let scale = image_len / world_len;
        if !scale.is_finite() || scale == 0.0 || !(1.0 / scale).is_finite() {
            return Err("world_to_image has a scale outside the representable range".into());
        }
        if !self.grid.square_m.is_finite() || self.grid.square_m <= 0.0 {
            return Err("grid.square_m must be a finite number above 0".into());
        }
        if !matches!(self.grid.figures, 4 | 6 | 8 | 10) {
            return Err("grid.figures must be 4, 6, 8 or 10".into());
        }
        Ok(())
    }

    /// Maps world metres (east +X, north -Z) to image pixels (right +u, down +v).
    pub fn world_to_image(&self, x: f64, z: f64) -> [f64; 2] {
        transform(&self.world_to_image, [x, z], false)
    }

    /// Maps image pixels back to world metres.
    pub fn image_to_world(&self, u: f64, v: f64) -> [f64; 2] {
        transform(&self.world_to_image, [u, v], true)
    }

    /// A zero-padded grid figure, truncated at its resolution and wrapped every 100 km.
    /// Returns an empty string for non-finite inputs or an invalid grid.
    pub fn grid_reference(&self, x: f64, z: f64) -> String {
        let [ox, oz] = self.grid.origin_m;
        if ![x, z, ox, oz].into_iter().all(f64::is_finite) {
            return String::new();
        }
        let (width, resolution) = match self.grid.figures {
            4 => (2, 1_000.0),
            6 => (3, 100.0),
            8 => (4, 10.0),
            10 => (5, 1.0),
            _ => return String::new(),
        };
        let easting = wrapped_delta(x, ox);
        let northing = wrapped_delta(oz, z);
        let east = (easting / resolution).floor() as u32;
        let north = (northing / resolution).floor() as u32;
        format!("{east:0width$}{north:0width$}")
    }
}

fn object<'a>(
    value: &'a Value,
    path: &str,
    allowed: &[&str],
) -> Result<&'a Map<String, Value>, String> {
    let map = value
        .as_object()
        .ok_or_else(|| format!("{path} must be an object"))?;
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{path}.{key} is not a known field"));
        }
    }
    Ok(map)
}

fn field<'a>(map: &'a Map<String, Value>, key: &str, path: &str) -> Result<&'a Value, String> {
    map.get(key).ok_or_else(|| format!("{path} is missing"))
}

fn read<T: serde::de::DeserializeOwned>(
    map: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<T, String> {
    serde_json::from_value(field(map, key, path)?.clone()).map_err(|e| format!("{path}: {e}"))
}

fn delta(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let [ax, ay] = a;
    let [bx, by] = b;
    [bx - ax, by - ay]
}

fn wrapped_delta(a: f64, b: f64) -> f64 {
    let difference = a - b;
    let difference = if difference.is_finite() {
        difference
    } else {
        a.rem_euclid(GRID_WRAP_M) - b.rem_euclid(GRID_WRAP_M)
    };
    let wrapped = difference.rem_euclid(GRID_WRAP_M);
    if wrapped == GRID_WRAP_M {
        f64::from_bits(GRID_WRAP_M.to_bits() - 1)
    } else {
        wrapped
    }
}

fn transform(t: &WorldToImage, point: [f64; 2], inverse: bool) -> [f64; 2] {
    let (from_a, from_b, to_a, to_b) = if inverse {
        (t.a_px, t.b_px, t.a, t.b)
    } else {
        (t.a, t.b, t.a_px, t.b_px)
    };
    let [fx, fy] = delta(from_a, from_b);
    let [tx, ty] = delta(to_a, to_b);
    let from_len = fx.phypot(fy);
    let to_len = tx.phypot(ty);
    let (fx, fy, tx, ty) = (fx / from_len, fy / from_len, tx / to_len, ty / to_len);
    let scale = to_len / from_len;
    let cosine = fx * tx + fy * ty;
    let sine = fx * ty - fy * tx;
    let [x, y] = delta(from_a, point);
    let [u, v] = to_a;
    [
        u + scale * (cosine * x - sine * y),
        v + scale * (sine * x + cosine * y),
    ]
}

/// Bearing clockwise from north, in degrees and in 6400 mils per turn.
/// Coincident points have bearing zero.
pub fn bearing(from: [f64; 2], to: [f64; 2]) -> (f64, f64) {
    let [dx, dz] = delta(from, to);
    let degrees = if dx == 0.0 && dz == 0.0 {
        0.0
    } else {
        rad_to_deg(dx.patan2(-dz)).rem_euclid(360.0)
    };
    (degrees, degrees * (6400.0 / 360.0))
}

/// Horizontal distance between two world points, in metres.
pub fn distance_m(from: [f64; 2], to: [f64; 2]) -> f64 {
    let [dx, dz] = delta(from, to);
    dx.phypot(dz)
}
