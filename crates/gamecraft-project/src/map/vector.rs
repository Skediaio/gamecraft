//! Map feature recipes and their prepared geometry.

use super::{field, object, read};
use gamecraft_math::Portable;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub(super) mod polygon;

type Point = [f64; 2];
type Color = [f64; 4];

/// Maximum byte count for a vector JSON file.
pub const MAX_MAP_VECTOR_BYTES: usize = 8 * 1024 * 1024;
/// Maximum features on a sheet.
pub const MAX_MAP_VECTOR_FEATURES: usize = 4096;
/// Maximum vertices in one polyline or polygon (including holes).
pub const MAX_MAP_VECTOR_FEATURE_VERTICES: usize = 256;
/// Maximum vertices across the sheet.
pub const MAX_MAP_VECTOR_VERTICES: usize = 65_536;
/// Maximum dash intervals and segment boundaries in one dashed line.
pub const MAX_MAP_VECTOR_DASHES: usize = 2048;
/// Maximum quads the vector layer of one sheet draws, at the most: a stroke's segment is
/// three (a core and two feathers) and each of its vertices a disc; a halo stamps its glyphs.
pub const MAX_MAP_VECTOR_PRIMITIVES: usize = 131_072;
/// Maximum distinct point sprites referenced by one vector layer.
pub const MAX_MAP_VECTOR_POINT_IMAGES: usize = 64;
/// Maximum encoded bytes in a point sprite.
pub const MAX_MAP_VECTOR_POINT_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum radius of a discrete text halo, in screen pixels.
pub const MAX_MAP_VECTOR_HALO_WIDTH_PX: f64 = 8.0;
/// Maximum glyphs in one label.
pub const MAX_MAP_VECTOR_LABEL_CHARS: usize = 128;

const MAX_COORDINATE_M: f64 = 1e9;
const MAX_PIXEL_SIZE: f64 = 4096.0;

/// One sheet's feature recipes with geometry prepared once on load.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VectorLayer {
    /// World rectangle, as `[[min_x, min_z], [max_x, max_z]]`.
    pub extent_m: [Point; 2],
    /// In file order, with overrides specified by each feature's layer.
    pub features: Vec<VectorFeature>,
}

/// Feature counts exposed by the map query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct VectorCounts {
    pub features: usize,
    pub areas: usize,
    pub lines: usize,
    pub labels: usize,
    pub points: usize,
}

/// One feature and its relative draw order.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VectorFeature {
    /// Higher layers draw later, with ties in file order.
    pub layer: i32,
    /// Feature recipe.
    #[serde(flatten)]
    pub kind: VectorKind,
}

/// How a line ends: flat, or with a round cap (a disc of the line's width at each end).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorCaps {
    /// The stroke stops at its end points.
    Butt,
    /// A disc of the stroke's width at each end.
    Round,
}

/// An outline or text halo measured in display pixels.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VectorOutline {
    pub color: Color,
    pub width_px: f64,
}

impl VectorOutline {
    /// Displacements of glyph masks in the halo, including the centre. Counting
    /// these same samples during load bounds the draw work of the rasterizer.
    pub fn halo_offsets(&self) -> impl Iterator<Item = [f64; 2]> {
        let width = self.width_px.clamp(0.0, MAX_MAP_VECTOR_HALO_WIDTH_PX);
        let radius = width.floor() as i32;
        let width_squared = width * width;
        (-radius..=radius).flat_map(move |dy| {
            (-radius..=radius).filter_map(move |dx| {
                (f64::from(dx * dx + dy * dy) <= width_squared)
                    .then_some([f64::from(dx), f64::from(dy)])
            })
        })
    }
}

/// A feature on the sheet. All positions are in world metres and all colors are linear RGBA.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VectorKind {
    Area {
        outer: Vec<Point>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        holes: Vec<Vec<Point>>,
        fill: Color,
        #[serde(skip_serializing_if = "Option::is_none")]
        outline: Option<VectorOutline>,
        #[serde(skip)]
        triangles: Vec<[Point; 3]>,
    },
    Line {
        points: Vec<Point>,
        color: Color,
        #[serde(skip_serializing_if = "Option::is_none")]
        width_m: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        width_px: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dash_m: Option<f64>,
        /// The ends of the line; flat (`butt`) when not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caps: Option<VectorCaps>,
    },
    Label {
        at: Point,
        text: String,
        size_px: f64,
        rotation_deg: f64,
        color: Color,
        #[serde(skip_serializing_if = "Option::is_none")]
        halo: Option<VectorOutline>,
        #[serde(skip_serializing_if = "Option::is_none")]
        min_zoom: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max_zoom: Option<f64>,
    },
    Point {
        at: Point,
        image: String,
        size_px: f64,
    },
}

/// A vector recipe inline or in a JSON file in the same pack.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum VectorSource {
    Inline(VectorLayer),
    File {
        path: String,
        loaded: Option<VectorLayer>,
    },
}

impl Serialize for VectorSource {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Inline(layer) => layer.serialize(serializer),
            Self::File { path, .. } => path.serialize(serializer),
        }
    }
}

impl VectorSource {
    pub(super) fn from_at(value: &Value, path: &str) -> Result<Self, String> {
        if let Some(file) = value.as_str() {
            if !super::relative_path(file) || !file.starts_with("maps/") || !file.ends_with(".json")
            {
                return Err(format!("{path} must be a relative JSON file under maps/"));
            }
            return Ok(Self::File {
                path: file.into(),
                loaded: None,
            });
        }
        VectorLayer::from_at(value, path).map(Self::Inline)
    }
}

impl VectorKind {
    /// The quads the feature draws at the most: a segment of a stroke is three and each of its
    /// vertices a disc; a dashed line draws each dash with two round caps; a halo stamps its
    /// glyphs.
    fn primitive_count(&self) -> usize {
        match self {
            Self::Area {
                outer,
                holes,
                outline,
                triangles,
                ..
            } => {
                let outline_quads = if outline.is_some() {
                    let vertices = outer.len() + holes.iter().map(Vec::len).sum::<usize>();
                    vertices * 4
                } else {
                    0
                };
                outline_quads + triangles.len()
            }
            Self::Line { points, dash_m, .. } => dash_m
                .map_or(points.len().saturating_sub(1) * 3 + points.len(), |dash| {
                    dash_intervals(points, dash).ceil() as usize * 5
                }),
            Self::Label { text, halo, .. } => {
                text.chars().count() * halo.as_ref().map_or(1, |h| h.halo_offsets().count() + 1)
            }
            Self::Point { .. } => 1,
        }
    }
}

fn dash_intervals(points: &[Point], dash: f64) -> f64 {
    points
        .windows(2)
        .map(|segment| {
            let [a, b] = segment else { return 0.0 };
            (b[0] - a[0]).phypot(b[1] - a[1]) / dash + 1.0
        })
        .sum()
}

impl VectorLayer {
    /// Counts features by kind.
    pub fn counts(&self) -> VectorCounts {
        let mut counts = VectorCounts {
            features: self.features.len(),
            ..VectorCounts::default()
        };
        for feature in &self.features {
            match feature.kind {
                VectorKind::Area { .. } => counts.areas += 1,
                VectorKind::Line { .. } => counts.lines += 1,
                VectorKind::Label { .. } => counts.labels += 1,
                VectorKind::Point { .. } => counts.points += 1,
            }
        }
        counts
    }

    pub(super) fn from_at(value: &Value, path: &str) -> Result<Self, String> {
        let root = object(value, path, &["extent_m", "features"])?;
        let extent_path = format!("{path}.extent_m");
        let extent_m: [Point; 2] = read(root, "extent_m", &extent_path)?;
        let [min, max] = extent_m;
        if !valid_point(min) || !valid_point(max) || max[0] <= min[0] || max[1] <= min[1] {
            return Err(format!(
                "{extent_path} needs strictly increasing corners within ±{MAX_COORDINATE_M} metres"
            ));
        }
        let feature_path = format!("{path}.features");
        let features = array(field(root, "features", &feature_path)?, &feature_path)?;
        if features.len() > MAX_MAP_VECTOR_FEATURES {
            return Err(format!(
                "{feature_path}[{MAX_MAP_VECTOR_FEATURES}] exceeds the {MAX_MAP_VECTOR_FEATURES}-feature cap"
            ));
        }
        let mut vertex_count = 0;
        let mut primitive_count = 0usize;
        let mut point_images = BTreeSet::new();
        let features = features
            .iter()
            .enumerate()
            .map(|(i, value)| {
                let at = format!("{feature_path}[{i}]");
                let mut budget = VertexBudget {
                    sheet: &mut vertex_count,
                    feature: 0,
                };
                let feature = parse_feature(value, &at, &mut budget)?;
                if let VectorKind::Point { image, .. } = &feature.kind {
                    point_images.insert(image.clone());
                    if point_images.len() > MAX_MAP_VECTOR_POINT_IMAGES {
                        return Err(format!("{at}.image exceeds the {MAX_MAP_VECTOR_POINT_IMAGES}-distinct-point-image cap per sheet"));
                    }
                }
                primitive_count = primitive_count.saturating_add(feature.kind.primitive_count());
                if primitive_count > MAX_MAP_VECTOR_PRIMITIVES {
                    return Err(format!(
                        "{at} exceeds the {MAX_MAP_VECTOR_PRIMITIVES}-draw-primitive cap per sheet"
                    ));
                }
                Ok(feature)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { extent_m, features })
    }
}

struct VertexBudget<'a> {
    sheet: &'a mut usize,
    feature: usize,
}

impl VertexBudget<'_> {
    fn claim(&mut self, count: usize, path: &str) -> Result<(), String> {
        self.feature = self.feature.saturating_add(count);
        *self.sheet = self.sheet.saturating_add(count);
        if self.feature > MAX_MAP_VECTOR_FEATURE_VERTICES {
            return Err(format!(
                "{path} exceeds the {MAX_MAP_VECTOR_FEATURE_VERTICES}-vertex cap per feature"
            ));
        }
        if *self.sheet > MAX_MAP_VECTOR_VERTICES {
            return Err(format!(
                "{path} exceeds the {MAX_MAP_VECTOR_VERTICES}-vertex cap per sheet"
            ));
        }
        Ok(())
    }
}

fn parse_feature(
    value: &Value,
    path: &str,
    budget: &mut VertexBudget<'_>,
) -> Result<VectorFeature, String> {
    let at = |key| format!("{path}.{key}");
    let discriminator = value
        .as_object()
        .ok_or_else(|| format!("{path} must be an object"))?;
    let kind: String = read(discriminator, "kind", &at("kind"))?;
    let fields: &[&str] = match kind.as_str() {
        "area" => &["kind", "layer", "outer", "holes", "fill", "outline"],
        "line" => &[
            "kind", "layer", "points", "color", "width_m", "width_px", "dash_m", "caps",
        ],
        "label" => &[
            "kind",
            "layer",
            "at",
            "text",
            "size_px",
            "rotation_deg",
            "color",
            "halo",
            "min_zoom",
            "max_zoom",
        ],
        "point" => &["kind", "layer", "at", "image", "size_px"],
        _ => return Err(format!("{} must be area, line, label or point", at("kind"))),
    };
    let root = object(value, path, fields)?;
    let color_at = |key| color(read(root, key, &at(key))?, &at(key));
    let points_at = |key, min, budget: &mut VertexBudget<'_>| {
        points(field(root, key, &at(key))?, &at(key), min, budget)
    };
    let bounded = |key, max| {
        optional(root, key, &at(key))?
            .map(|n| positive(n, max, &at(key)))
            .transpose()
    };
    let stroke = |key, max_width| {
        root.get(key)
            .map(|value| {
                let field = at(key);
                let at = |key| format!("{field}.{key}");
                let style = object(value, &field, &["color", "width_px"])?;
                Ok::<_, String>(VectorOutline {
                    color: color(read(style, "color", &at("color"))?, &at("color"))?,
                    width_px: positive(
                        read(style, "width_px", &at("width_px"))?,
                        max_width,
                        &at("width_px"),
                    )?,
                })
            })
            .transpose()
    };
    let anchor = |budget: &mut VertexBudget<'_>| {
        budget.claim(1, &at("at"))?;
        point(field(root, "at", &at("at"))?, &at("at"))
    };
    let size = || {
        positive(
            read(root, "size_px", &at("size_px"))?,
            MAX_PIXEL_SIZE,
            &at("size_px"),
        )
    };
    let layer = optional(root, "layer", &at("layer"))?.unwrap_or(0);
    let kind = match kind.as_str() {
        "area" => {
            let outer = ring(points_at("outer", 3, budget)?, &at("outer"))?;
            let holes = if let Some(value) = root.get("holes") {
                array(value, &at("holes"))?
                    .iter()
                    .enumerate()
                    .map(|(i, value)| {
                        let path = format!("{}[{i}]", at("holes"));
                        ring(points(value, &path, 3, budget)?, &path)
                    })
                    .collect::<Result<_, _>>()?
            } else {
                Vec::new()
            };
            let triangles =
                polygon::triangulate(&outer, &holes).map_err(|why| format!("{path}.{why}"))?;
            VectorKind::Area {
                outer,
                holes,
                fill: color_at("fill")?,
                outline: stroke("outline", MAX_PIXEL_SIZE)?,
                triangles,
            }
        }
        "line" => {
            let points = points_at("points", 2, budget)?;
            let width_m = bounded("width_m", MAX_COORDINATE_M)?;
            let width_px = bounded("width_px", MAX_PIXEL_SIZE)?;
            if width_m.is_some() == width_px.is_some() {
                return Err(format!("{path}.width_m and width_px: give exactly one"));
            }
            let dash_m = bounded("dash_m", MAX_COORDINATE_M)?;
            if let Some(dash) = dash_m
                && dash_intervals(&points, dash) > MAX_MAP_VECTOR_DASHES as f64
            {
                return Err(format!(
                    "{} exceeds the {MAX_MAP_VECTOR_DASHES}-dash cap",
                    at("dash_m")
                ));
            }
            let caps = optional(root, "caps", &at("caps"))?;
            VectorKind::Line {
                points,
                color: color_at("color")?,
                width_m,
                width_px,
                dash_m,
                caps,
            }
        }
        "label" => {
            let text: String = read(root, "text", &at("text"))?;
            if text.is_empty()
                || text.chars().any(char::is_control)
                || text.chars().count() > MAX_MAP_VECTOR_LABEL_CHARS
            {
                return Err(format!(
                    "{} must have 1–{MAX_MAP_VECTOR_LABEL_CHARS} printable characters",
                    at("text")
                ));
            }
            let rotation_deg: f64 =
                optional(root, "rotation_deg", &at("rotation_deg"))?.unwrap_or(0.0);
            if !rotation_deg.is_finite() {
                return Err(format!("{} must be finite", at("rotation_deg")));
            }
            let min_zoom = bounded("min_zoom", f64::MAX)?;
            let max_zoom = bounded("max_zoom", f64::MAX)?;
            if min_zoom.zip(max_zoom).is_some_and(|(lo, hi)| hi < lo) {
                return Err(format!("{} must be at least min_zoom", at("max_zoom")));
            }
            VectorKind::Label {
                at: anchor(budget)?,
                text,
                size_px: size()?,
                rotation_deg,
                color: if root.contains_key("color") {
                    color_at("color")?
                } else {
                    [0.0, 0.0, 0.0, 1.0]
                },
                halo: stroke("halo", MAX_MAP_VECTOR_HALO_WIDTH_PX)?,
                min_zoom,
                max_zoom,
            }
        }
        _ => {
            let image: String = read(root, "image", &at("image"))?;
            let lower = image.to_ascii_lowercase();
            if !super::relative_path(&image)
                || ![".png", ".jpg", ".jpeg"]
                    .iter()
                    .any(|ext| lower.ends_with(ext))
            {
                return Err(format!(
                    "{} must be a relative PNG or JPEG path inside assets/",
                    at("image")
                ));
            }
            VectorKind::Point {
                at: anchor(budget)?,
                image,
                size_px: size()?,
            }
        }
    };
    Ok(VectorFeature { layer, kind })
}

fn optional<T: serde::de::DeserializeOwned>(
    root: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<Option<T>, String> {
    root.get(key)
        .map(|value| serde_json::from_value(value.clone()).map_err(|e| format!("{path}: {e}")))
        .transpose()
}

fn color(rgba: Color, path: &str) -> Result<Color, String> {
    if rgba.iter().all(|v| (0.0..=1.0).contains(v)) {
        Ok(rgba)
    } else {
        Err(format!("{path} must contain four numbers between 0 and 1"))
    }
}

fn positive(value: f64, max: f64, path: &str) -> Result<f64, String> {
    if value > 0.0 && value <= max {
        Ok(value)
    } else {
        Err(format!("{path} must be finite and above 0, at most {max}"))
    }
}

fn valid_point(point: Point) -> bool {
    point.into_iter().all(|v| v.abs() <= MAX_COORDINATE_M)
}

fn point(value: &Value, path: &str) -> Result<Point, String> {
    let p: Point = serde_json::from_value(value.clone()).map_err(|e| format!("{path}: {e}"))?;
    if valid_point(p) {
        Ok(p)
    } else {
        Err(format!(
            "{path} must contain coordinates within ±{MAX_COORDINATE_M} metres"
        ))
    }
}

fn array<'a>(value: &'a Value, path: &str) -> Result<&'a [Value], String> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("{path} must be an array"))
}

fn points(
    value: &Value,
    path: &str,
    min: usize,
    budget: &mut VertexBudget<'_>,
) -> Result<Vec<Point>, String> {
    let values = array(value, path)?;
    if values.len() < min {
        return Err(format!("{path} must have at least {min} vertices"));
    }
    budget.claim(values.len(), path)?;
    let points = values
        .iter()
        .enumerate()
        .map(|(i, value)| point(value, &format!("{path}[{i}]")))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(i) = points
        .windows(2)
        .position(|pair| matches!(pair, [a, b] if a == b))
    {
        return Err(format!("{path}[{}] duplicates its preceding vertex", i + 1));
    }
    Ok(points)
}

fn ring(mut points: Vec<Point>, path: &str) -> Result<Vec<Point>, String> {
    if points.first() == points.last() {
        points.pop();
    }
    if points.len() < 3 {
        return Err(format!("{path} must have at least three distinct vertices"));
    }
    Ok(points)
}
