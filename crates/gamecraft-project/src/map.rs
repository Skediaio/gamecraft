//! A pack's map sheet, its world-to-image transform and grid references, and the notes a
//! player draws on a sheet in private (`docs/design/map.md`).

use crate::ProjectError;
use gamecraft_math::{Portable, rad_to_deg};
use gamecraft_world::format::Format;
use gamecraft_world::held_view::{BitmapFont, DEFAULT_FONT_HEIGHT};
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Map, Value};

const GRID_WRAP_M: f64 = 100_000.0;

mod vector;
use vector::VectorSource;
pub use vector::{
    MAX_MAP_VECTOR_BYTES, MAX_MAP_VECTOR_DASHES, MAX_MAP_VECTOR_FEATURE_VERTICES,
    MAX_MAP_VECTOR_FEATURES, MAX_MAP_VECTOR_HALO_WIDTH_PX, MAX_MAP_VECTOR_LABEL_CHARS,
    MAX_MAP_VECTOR_POINT_IMAGE_BYTES, MAX_MAP_VECTOR_POINT_IMAGES, MAX_MAP_VECTOR_PRIMITIVES,
    MAX_MAP_VECTOR_VERTICES, VectorCaps, VectorCounts, VectorFeature, VectorKind, VectorLayer,
    VectorOutline,
};

const MAX_MAP_BODY_VERTICES: usize = 256;
const MAX_MAP_ZOOM_PX_PER_M: f64 = 4096.0;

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

/// Two corresponding points in world metres and grid metres (easting, northing).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorldToGrid {
    /// First world point, `[x, z]`.
    pub a_m: [f64; 2],
    /// First grid point, `[easting, northing]`.
    pub a_grid: [f64; 2],
    /// Second world point, `[x, z]`.
    pub b_m: [f64; 2],
    /// Second grid point, `[easting, northing]`.
    pub b_grid: [f64; 2],
}

/// The grid's origin, drawn square size and number of reference digits.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MapGrid {
    /// Origin in world metres, `[x, z]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_m: Option<[f64; 2]>,
    /// Optional grid frame, instead of an axis-aligned origin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_to_grid: Option<WorldToGrid>,
    /// Size of a drawn grid square in metres.
    pub square_m: f64,
    /// Total digits in a reference: 4, 6, 8 or 10.
    pub figures: u8,
}

/// Maximum width or height of an individual map texture.
pub const MAX_MAP_TILE_SIDE: u32 = 8192;

/// Map images are resident while drawing. Bound texture count and reserve at most
/// 512 MiB of RGBA8 per sheet, charging even edge tiles their nominal footprint.
const MAX_MAP_TILES: usize = 256;
const MAX_MAP_TILE_PIXELS: u64 = 128 * 1024 * 1024;

/// A single PNG or JPEG path, or a rectangular row-major mosaic of such paths.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum MapImage {
    /// Relative path inside the pack's assets.
    Single(String),
    /// Tiles in whole-sheet pixel space.
    Tiled {
        /// Rows from top to bottom, paths in each row from left to right.
        tiles: Vec<Vec<String>>,
        /// Nominal width and height in pixels. The right and bottom edges may be shorter.
        tile_px: [u32; 2],
    },
}

/// A tile's position and dimensions in whole-sheet pixels.
pub struct MapTile<'a> {
    /// Relative asset path.
    pub path: &'a str,
    /// Top-left pixel of this tile on the sheet.
    pub offset: [u32; 2],
    /// Width and height of this tile.
    pub size: [u32; 2],
}

/// Validated whole-sheet dimensions and row-major texture placement.
pub struct MapImageLayout<'a> {
    /// Width and height in whole-sheet pixels.
    pub pixels: (u32, u32),
    /// The textures that make up the sheet.
    pub tiles: Vec<MapTile<'a>>,
}

impl MapImage {
    fn from_at(value: &Value, path: &str) -> Result<Self, String> {
        if let Some(single) = value.as_str() {
            return Ok(Self::Single(single.into()));
        }
        let fields = object(value, path, &["tiles", "tile_px"])?;
        let tile_px = read(fields, "tile_px", &format!("{path}.tile_px"))?;
        let tiles_path = format!("{path}.tiles");
        let rows = field(fields, "tiles", &tiles_path)?
            .as_array()
            .ok_or_else(|| format!("{tiles_path} must be a list of rows"))?;
        if rows.len() > MAX_MAP_TILES {
            return Err(format!(
                "{tiles_path}[{MAX_MAP_TILES}][0] exceeds the {MAX_MAP_TILES}-tile cap"
            ));
        }
        let mut count = 0usize;
        let tiles = rows
            .iter()
            .enumerate()
            .map(|(y, row)| {
                let row_path = format!("{tiles_path}[{y}]");
                let row = row
                    .as_array()
                    .ok_or_else(|| format!("{row_path} must be a list of paths"))?;
                if row.len() > MAX_MAP_TILES - count {
                    return Err(format!(
                        "{row_path}[{}] exceeds the {MAX_MAP_TILES}-tile cap",
                        MAX_MAP_TILES - count
                    ));
                }
                count += row.len();
                row.iter()
                    .enumerate()
                    .map(|(x, tile)| {
                        tile.as_str()
                            .map(str::to_string)
                            .ok_or_else(|| format!("{row_path}[{x}] must be a path string"))
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::Tiled { tiles, tile_px })
    }

    /// The field and asset path of every tile or single image.
    pub fn paths(&self) -> impl Iterator<Item = (String, &str)> {
        let (single, rows) = match self {
            Self::Single(path) => (Some(("image".to_string(), path.as_str())), None),
            Self::Tiled { tiles, .. } => (None, Some(tiles)),
        };
        single
            .into_iter()
            .chain(rows.into_iter().flatten().enumerate().flat_map(|(y, row)| {
                row.iter()
                    .enumerate()
                    .map(move |(x, path)| (format!("image.tiles[{y}][{x}]"), path.as_str()))
            }))
    }

    fn validate_shape(&self) -> Result<(), String> {
        if let Self::Tiled {
            tiles,
            tile_px: [w, h],
        } = self
        {
            if ![w, h]
                .into_iter()
                .all(|side| (1..=MAX_MAP_TILE_SIDE).contains(side))
            {
                return Err(format!(
                    "image.tile_px must have both sides between 1 and {MAX_MAP_TILE_SIDE}"
                ));
            }
            let columns = tiles.first().map_or(0, Vec::len);
            if columns == 0 {
                return Err("image.tiles[0][0] is missing; a mosaic must contain a tile".into());
            }
            let count = tiles.len().saturating_mul(columns);
            if count > MAX_MAP_TILES
                || (count as u64) * u64::from(*w) * u64::from(*h) > MAX_MAP_TILE_PIXELS
            {
                return Err(format!(
                    "image.tiles must fit {MAX_MAP_TILES} tiles and {MAX_MAP_TILE_PIXELS} nominal pixels"
                ));
            }
            for (y, row) in tiles.iter().enumerate() {
                if row.len() != columns {
                    let x = columns.min(row.len());
                    return Err(format!(
                        "image.tiles[{y}][{x}] makes the row ragged; expected {columns} columns"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Resolves image dimensions and tile placement from the assets available to the caller.
    /// Reports an unreadable or mis-sized asset with its sheet-relative field.
    pub fn layout(
        &self,
        size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
    ) -> Result<MapImageLayout<'_>, String> {
        if let Self::Single(path) = self {
            let (w, h) = image_size(size_of, path, || "image".into())?;
            return Ok(MapImageLayout {
                pixels: (w, h),
                tiles: vec![MapTile {
                    path,
                    offset: [0, 0],
                    size: [w, h],
                }],
            });
        }
        self.validate_shape()?;
        let Self::Tiled {
            tiles,
            tile_px: [w, h],
        } = self
        else {
            return Err("image must be a tile mosaic".into());
        };
        let mut layout = Vec::new();
        let mut right_width = None;
        let mut bottom_height = None;
        let mut extent = (0, 0);
        for (y, row) in tiles.iter().enumerate() {
            for (x, path) in row.iter().enumerate() {
                let field = || format!("image.tiles[{y}][{x}]");
                let (tw, th) = image_size(size_of, path, field)?;
                let width = if x + 1 == row.len() && tw <= *w {
                    *right_width.get_or_insert(tw)
                } else {
                    *w
                };
                let height = if y + 1 == tiles.len() && th <= *h {
                    *bottom_height.get_or_insert(th)
                } else {
                    *h
                };
                if tw != width || th != height {
                    return Err(format!(
                        "{} (`{path}`) is {tw} x {th}; expected {width} x {height} pixels",
                        field()
                    ));
                }
                let offset = [x as u32 * w, y as u32 * h];
                let [left, top] = offset;
                extent = (left + tw, top + th);
                layout.push(MapTile {
                    path,
                    offset,
                    size: [tw, th],
                });
            }
        }
        Ok(MapImageLayout {
            pixels: extent,
            tiles: layout,
        })
    }
}

fn image_size(
    size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
    path: &str,
    field: impl FnOnce() -> String,
) -> Result<(u32, u32), String> {
    size_of(path).filter(|(w, h)| {
        (1..=MAX_MAP_TILE_SIDE).contains(w) && (1..=MAX_MAP_TILE_SIDE).contains(h)
    }).ok_or_else(|| {
        format!("{} (`{path}`) could not be read; provide a PNG or JPEG of at most {MAX_MAP_TILE_SIDE} pixels per side", field())
    })
}

/// A map image and the data that relates it to the world.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MapSheet {
    /// Plain name of the sheet.
    pub name: String,
    /// Optional single image or mosaic in the pack.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<MapImage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vector: Option<VectorSource>,
    /// Screen pixels per world metre at the highest permitted zoom.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_zoom_px_per_m: Option<f64>,
    /// Grid body in sheet pixels for a raster, or world metres for a vector-only sheet.
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<Vec<[f64; 2]>>,
    #[serde(skip)]
    body_triangles: Vec<[[f64; 2]; 3]>,
    /// Control points of the similarity transform.
    pub world_to_image: WorldToImage,
    /// Grid displayed on the sheet.
    pub grid: MapGrid,
    /// The sheet's readout font, taking precedence over the carried item's font.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<BitmapFont>,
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

    pub(crate) fn from_value(value: &Value) -> Result<Self, String> {
        Self::from_at(value, "map")
    }

    /// [`Self::from_value`] with every field named under `prefix`, as a manifest names a
    /// sheet of its list (`maps[0].grid.figures`).
    pub(crate) fn from_at(value: &Value, prefix: &str) -> Result<Self, String> {
        let at = |key: &str| format!("{prefix}.{key}");
        let root = object(
            value,
            prefix,
            &[
                "name",
                "image",
                "world_to_image",
                "grid",
                "font",
                "vector",
                "max_zoom_px_per_m",
                "body",
            ],
        )?;
        let vector = root
            .get("vector")
            .map(|value| VectorSource::from_at(value, &at("vector")))
            .transpose()?;
        let image = root
            .get("image")
            .map(|value| MapImage::from_at(value, &at("image")))
            .transpose()?;
        let transform = root
            .get("world_to_image")
            .map(|value| {
                let path = at("world_to_image");
                let transform = object(value, &path, &["a", "a_px", "b", "b_px"])?;
                Ok::<_, String>(WorldToImage {
                    a: read(transform, "a", &at("world_to_image.a"))?,
                    a_px: read(transform, "a_px", &at("world_to_image.a_px"))?,
                    b: read(transform, "b", &at("world_to_image.b"))?,
                    b_px: read(transform, "b_px", &at("world_to_image.b_px"))?,
                })
            })
            .transpose()?;
        let world_to_image = match transform {
            Some(t) => t,
            None if image.is_none() => vector_transform([[0.0, 0.0], [1.0, 1.0]]),
            None => return Err(format!("{} is missing", at("world_to_image"))),
        };
        let (body, body_triangles) = if let Some(value) = root.get("body") {
            let (body, triangles) = parse_body(value, &at("body"))?;
            (Some(body), triangles)
        } else {
            (None, Vec::new())
        };
        let grid = object(
            field(root, "grid", &at("grid"))?,
            &at("grid"),
            &["origin_m", "world_to_grid", "square_m", "figures"],
        )?;
        if grid.contains_key("origin_m") && grid.contains_key("world_to_grid") {
            return Err(format!(
                "{}.origin_m and {}.world_to_grid cannot both be given",
                at("grid"),
                at("grid")
            ));
        }
        let world_to_grid = if let Some(value) = grid.get("world_to_grid") {
            let path = at("grid.world_to_grid");
            let t = object(value, &path, &["a_m", "a_grid", "b_m", "b_grid"])?;
            Some(WorldToGrid {
                a_m: read(t, "a_m", &format!("{path}.a_m"))?,
                a_grid: read(t, "a_grid", &format!("{path}.a_grid"))?,
                b_m: read(t, "b_m", &format!("{path}.b_m"))?,
                b_grid: read(t, "b_grid", &format!("{path}.b_grid"))?,
            })
        } else {
            None
        };
        let mut sheet = Self {
            name: read(root, "name", &at("name"))?,
            image,
            vector,
            world_to_image,
            max_zoom_px_per_m: root
                .contains_key("max_zoom_px_per_m")
                .then(|| read(root, "max_zoom_px_per_m", &at("max_zoom_px_per_m")))
                .transpose()?,
            body,
            body_triangles,
            grid: MapGrid {
                origin_m: if world_to_grid.is_none() {
                    Some(read(grid, "origin_m", &at("grid.origin_m"))?)
                } else {
                    None
                },
                world_to_grid,
                square_m: read(grid, "square_m", &at("grid.square_m"))?,
                figures: read(grid, "figures", &at("grid.figures"))?,
            },
            font: if let Some(value) = root.get("font") {
                let path = at("font");
                let font = object(value, &path, &["image", "chars", "height"])?;
                Some(BitmapFont {
                    image: read(font, "image", &format!("{path}.image"))?,
                    chars: read(font, "chars", &format!("{path}.chars"))?,
                    height: if font.contains_key("height") {
                        read(font, "height", &format!("{path}.height"))?
                    } else {
                        DEFAULT_FONT_HEIGHT
                    },
                })
            } else {
                None
            },
        };
        sheet.validate().map_err(|what| under(prefix, what))?;
        sheet.apply_vector_extent();
        Ok(sheet)
    }

    /// The prepared vector layer. File references are prepared when the pack opens.
    pub fn vector_layer(&self) -> Option<&VectorLayer> {
        match self.vector.as_ref()? {
            VectorSource::Inline(layer) => Some(layer),
            VectorSource::File { loaded, .. } => loaded.as_ref(),
        }
    }

    /// A declared external vector file, relative to this pack's root.
    pub fn vector_path(&self) -> Option<&str> {
        match self.vector.as_ref()? {
            VectorSource::File { path, .. } => Some(path),
            VectorSource::Inline(_) => None,
        }
    }

    /// The external vector file as a pack holds it, written from the layer that was read: its
    /// path and its text. `None` for a sheet without one.
    pub(crate) fn vector_file(&self) -> Result<Option<(String, String)>, ProjectError> {
        #[derive(Serialize)]
        struct File<'a> {
            gamecraft_map_vector: u32,
            #[serde(flatten)]
            layer: &'a VectorLayer,
        }
        let Some(VectorSource::File { path, loaded }) = &self.vector else {
            return Ok(None);
        };
        let Some(layer) = loaded else {
            return Err(ProjectError::new(format!(
                "the map sheet `{}`: its vector layer `{path}` was not read",
                self.name
            )));
        };
        let gamecraft_map_vector = VECTOR_FORMAT.current;
        let text = crate::text::pretty_typed(&File {
            gamecraft_map_vector,
            layer,
        })?;
        Ok(Some((path.clone(), text)))
    }

    /// Holds the vector layer in the sheet itself in place of a file.
    pub(crate) fn inline_vector(&mut self) {
        if let Some(VectorSource::File {
            loaded: Some(layer),
            ..
        }) = &mut self.vector
        {
            let layer = layer.clone();
            self.vector = Some(VectorSource::Inline(layer));
        }
    }

    /// Grid clipping geometry in sheet pixel coordinates, when a body was declared.
    pub fn body_image_triangles(&self) -> Option<Vec<[[f64; 2]; 3]>> {
        self.body.as_ref()?;
        Some(if self.image.is_some() {
            self.body_triangles.clone()
        } else {
            self.body_triangles
                .iter()
                .map(|triangle| triangle.map(|[x, z]| self.world_to_image(x, z)))
                .collect()
        })
    }

    /// Asset paths for vector symbols, with field names relative to the sheet.
    pub fn vector_images(&self) -> impl Iterator<Item = (String, &str)> {
        self.vector_layer()
            .into_iter()
            .flat_map(|layer| &layer.features)
            .enumerate()
            .filter_map(|(i, feature)| match &feature.kind {
                VectorKind::Point { image, .. } => {
                    Some((format!("vector.features[{i}].image"), image.as_str()))
                }
                _ => None,
            })
    }

    /// Raster tile paths and vector symbol paths with field names relative to the sheet.
    pub fn image_paths(&self) -> impl Iterator<Item = (String, &str)> {
        self.image
            .iter()
            .flat_map(MapImage::paths)
            .chain(self.vector_images())
    }

    pub(crate) fn load_vector(&mut self, text: &str) -> Result<(), String> {
        let Some(VectorSource::File { loaded, .. }) = &mut self.vector else {
            return Ok(());
        };
        if text.len() > MAX_MAP_VECTOR_BYTES {
            return Err(format!(
                "vector exceeds the {MAX_MAP_VECTOR_BYTES}-byte cap"
            ));
        }
        let mut value: Value = serde_json::from_str(text).map_err(|e| format!("vector: {e}"))?;
        // The format version first ([`VECTOR_FORMAT`]): a file of another version is refused
        // as such, never as a field that is not known; then the layer, without the key.
        if let Some(map) = value.as_object_mut() {
            VECTOR_FORMAT
                .read(map)
                .map_err(|e| format!("vector: {e}"))?;
            map.remove(VECTOR_FORMAT.key);
        }
        *loaded = Some(VectorLayer::from_at(&value, "vector")?);
        self.apply_vector_extent();
        self.validate()
    }

    fn apply_vector_extent(&mut self) {
        if self.image.is_none()
            && let Some(layer) = self.vector_layer()
        {
            self.world_to_image = vector_transform(layer.extent_m);
        }
    }

    /// Checks the sheet, including values supplied programmatically.
    pub fn validate(&self) -> Result<(), String> {
        if !crate::is_plain_name(&self.name) {
            return Err(
                "name must be a plain name of 1 to 64 ASCII letters, digits, `-` or `_`".into(),
            );
        }
        if let Some(font) = &self.font {
            font.validate().map_err(|e| e.to_string())?;
        }
        if let Some(image) = &self.image {
            image.validate_shape()?;
        } else if self.vector.is_none() {
            return Err("image is required without vector".into());
        }
        if self
            .max_zoom_px_per_m
            .is_some_and(|zoom| !(zoom > 0.0 && zoom <= MAX_MAP_ZOOM_PX_PER_M))
        {
            return Err(format!(
                "max_zoom_px_per_m must be finite and above 0, at most {MAX_MAP_ZOOM_PX_PER_M}"
            ));
        }
        for (field, path) in self.image_paths() {
            if !relative_path(path) {
                return Err(format!(
                    "{field} must be a plain relative path inside the pack"
                ));
            }
        }
        if let Some(layer) = self.vector_layer() {
            for (i, feature) in layer.features.iter().enumerate() {
                if let VectorKind::Label { text, .. } = &feature.kind {
                    let Some(font) = &self.font else {
                        return Err(format!(
                            "vector.features[{i}].text requires the sheet's font"
                        ));
                    };
                    if let Some(c) = text.chars().find(|&c| c != ' ' && !font.chars.contains(c)) {
                        return Err(format!(
                            "vector.features[{i}].text uses a glyph missing from font.chars: {c:?}"
                        ));
                    }
                }
            }
        }
        let t = &self.world_to_image;
        for (field, point) in [
            ("world_to_image.a", t.a),
            ("world_to_image.b", t.b),
            ("world_to_image.a_px", t.a_px),
            ("world_to_image.b_px", t.b_px),
        ] {
            if !point.iter().all(|v| v.is_finite()) {
                return Err(format!("{field} must contain finite numbers"));
            }
        }
        match (&self.grid.origin_m, &self.grid.world_to_grid) {
            (Some(_), Some(_)) => {
                return Err("grid.origin_m and grid.world_to_grid cannot both be given".into());
            }
            (None, None) => {
                return Err("grid.origin_m is required without grid.world_to_grid".into());
            }
            (Some(origin), None) if !origin.iter().all(|v| v.is_finite()) => {
                return Err("grid.origin_m must contain finite numbers".into());
            }
            (_, Some(g)) => {
                for (field, point) in [
                    ("grid.world_to_grid.a_m", g.a_m),
                    ("grid.world_to_grid.b_m", g.b_m),
                    ("grid.world_to_grid.a_grid", g.a_grid),
                    ("grid.world_to_grid.b_grid", g.b_grid),
                ] {
                    if !point.iter().all(|v| v.is_finite()) {
                        return Err(format!("{field} must contain finite numbers"));
                    }
                }
                let [x, z] = delta(g.a_m, g.b_m);
                let [e, n] = delta(g.a_grid, g.b_grid);
                let world = x.phypot(z);
                let grid = e.phypot(n);
                if !world.is_finite() || world == 0.0 {
                    return Err(
                        "grid.world_to_grid.b_m must be distinct from a_m, at a finite distance"
                            .into(),
                    );
                }
                if !grid.is_finite() || grid == 0.0 {
                    return Err("grid.world_to_grid.b_grid must be distinct from a_grid, at a finite distance".into());
                }
                if !(0.9..=1.1).contains(&(grid / world)) {
                    return Err("grid.world_to_grid.b_grid gives a scale outside 0.9 to 1.1".into());
                }
            }
            _ => {}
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
        if self.max_zoom_px_per_m.is_some_and(|cap| {
            let ratio = if self.image.is_some() {
                cap / scale
            } else {
                cap
            };
            !ratio.is_finite() || !(1.0 / ratio).is_finite()
        }) {
            return Err(
                "max_zoom_px_per_m gives a zoom ratio outside the representable range".into(),
            );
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

    /// Maps world metres to grid easting and northing.
    pub fn world_to_grid(&self, x: f64, z: f64) -> [f64; 2] {
        if let Some(g) = &self.grid.world_to_grid {
            similarity(
                [g.a_m[0], -g.a_m[1]],
                [g.b_m[0], -g.b_m[1]],
                g.a_grid,
                g.b_grid,
                [x, -z],
            )
        } else if let Some([ox, oz]) = self.grid.origin_m {
            [x - ox, oz - z]
        } else {
            [f64::NAN; 2]
        }
    }

    /// Maps grid easting and northing to world metres.
    pub fn grid_to_world(&self, e: f64, n: f64) -> [f64; 2] {
        if let Some(g) = &self.grid.world_to_grid {
            let [x, north] = similarity(
                g.a_grid,
                g.b_grid,
                [g.a_m[0], -g.a_m[1]],
                [g.b_m[0], -g.b_m[1]],
                [e, n],
            );
            [x, -north]
        } else if let Some([ox, oz]) = self.grid.origin_m {
            [ox + e, oz - n]
        } else {
            [f64::NAN; 2]
        }
    }

    /// A zero-padded grid figure, truncated at its resolution and wrapped every 100 km.
    /// Returns an empty string for non-finite inputs or an invalid grid.
    pub fn grid_reference(&self, x: f64, z: f64) -> String {
        if ![x, z].into_iter().all(f64::is_finite) {
            return String::new();
        }
        let (width, resolution) = match self.grid.figures {
            4 => (2, 1_000.0),
            6 => (3, 100.0),
            8 => (4, 10.0),
            10 => (5, 1.0),
            _ => return String::new(),
        };
        let (easting, northing) = if let Some([ox, oz]) = self.grid.origin_m {
            if ![ox, oz].into_iter().all(f64::is_finite) {
                return String::new();
            }
            (wrapped_delta(x, ox), wrapped_delta(oz, z))
        } else {
            let [e, n] = self.world_to_grid(x, z);
            if ![e, n].into_iter().all(f64::is_finite) {
                return String::new();
            }
            (wrapped_delta(e, 0.0), wrapped_delta(n, 0.0))
        };
        let east = (easting / resolution).floor() as u32;
        let north = (northing / resolution).floor() as u32;
        format!("{east:0width$}{north:0width$}")
    }
}

fn vector_transform([min, max]: [[f64; 2]; 2]) -> WorldToImage {
    WorldToImage {
        a: min,
        b: max,
        a_px: [0.0, 0.0],
        b_px: delta(min, max),
    }
}

type BodyGeometry = (Vec<[f64; 2]>, Vec<[[f64; 2]; 3]>);

fn parse_body(value: &Value, path: &str) -> Result<BodyGeometry, String> {
    let count = value.as_array().map_or(0, Vec::len);
    if !(2..=MAX_MAP_BODY_VERTICES).contains(&count) {
        return Err(format!(
            "{path} must have 2–{MAX_MAP_BODY_VERTICES} vertices"
        ));
    }
    let body: Vec<[f64; 2]> =
        serde_json::from_value(value.clone()).map_err(|e| format!("{path}: {e}"))?;
    if !body.iter().flatten().all(|v| v.abs() <= 1e9) {
        return Err(format!("{path} needs finite coordinates within ±1e9"));
    }
    let mut ring = match body.as_slice() {
        &[[x0, y0], [x1, y1]] if x1 > x0 && y1 > y0 => {
            vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        }
        [_, _] => {
            return Err(format!(
                "{path} needs strictly increasing rectangle corners"
            ));
        }
        _ => body.clone(),
    };
    if ring.first() == ring.last() {
        ring.pop();
    }
    if ring.len() < 3 || ring.windows(2).any(|p| matches!(p, [a, b] if a == b)) {
        return Err(format!(
            "{path} needs at least three vertices and no duplicate neighbours"
        ));
    }
    let triangles =
        vector::polygon::triangulate(&ring, &[]).map_err(|why| format!("{path}: {why}"))?;
    Ok((body, triangles))
}

fn relative_path(path: &str) -> bool {
    !path.starts_with('/')
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && !path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
}

fn object<'a>(
    value: &'a Value,
    path: &str,
    allowed: &[&str],
) -> Result<&'a Map<String, Value>, String> {
    let map = value.as_object().ok_or_else(|| path_object(path))?;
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

/// "must be an object", as a field of the root names itself (`extra must be an object`; a
/// named path says `maps[0] must be an object`).
fn path_object(path: &str) -> String {
    if path.is_empty() {
        "the file must be an object".to_string()
    } else {
        format!("{path} must be an object")
    }
}

/// A sheet's or a note's error `what` (its first word the field it is about: `grid.figures
/// must be ...`) named under `prefix`: `maps[0].grid.figures must be ...`.
pub(crate) fn under(prefix: &str, what: String) -> String {
    match what.find(char::is_whitespace) {
        Some(at) => format!("{prefix}.{}", &what[..at]) + &what[at..],
        None => format!("{prefix}: {what}"),
    }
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
    similarity(from_a, from_b, to_a, to_b, point)
}

fn similarity(
    from_a: [f64; 2],
    from_b: [f64; 2],
    to_a: [f64; 2],
    to_b: [f64; 2],
    point: [f64; 2],
) -> [f64; 2] {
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

/// The format of a sheet's notes file (`gamecraft_map_notes`): its version key, the version
/// this engine writes, and the steps from older versions (there are none).
pub const NOTES_FORMAT: Format = Format {
    kind: "a sheet's notes",
    key: "gamecraft_map_notes",
    current: 1,
    steps: &[],
};

/// The format of the file a sheet's `vector` names (`gamecraft_map_vector`): its version key,
/// the version this engine reads, and the steps from older versions (there are none). A file
/// without the key is version 1. The engine never writes the file: a pack brings it, and a
/// sheet's own vector, inside the manifest, has no key of its own (the manifest's version is
/// its version).
pub const VECTOR_FORMAT: Format = Format {
    kind: "a vector map layer",
    key: "gamecraft_map_vector",
    current: 1,
    steps: &[],
};

/// Most strokes one sheet's notes hold.
pub const MAX_STROKES: usize = 64;
/// Most points one stroke holds.
pub const MAX_STROKE_POINTS: usize = 256;
/// Most markers one sheet's notes hold.
pub const MAX_MARKERS: usize = 64;
/// Most characters of a marker's text.
pub const MAX_MARKER_TEXT_CHARS: usize = 32;

/// A freehand line drawn on a sheet: its points in world metres (`[x, z]`), in drawing order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<[f64; 2]>", into = "Vec<[f64; 2]>")]
pub struct Stroke {
    /// The line's points, at least two, each finite.
    pub points: Vec<[f64; 2]>,
}

impl From<Vec<[f64; 2]>> for Stroke {
    fn from(points: Vec<[f64; 2]>) -> Stroke {
        Stroke { points }
    }
}

impl From<Stroke> for Vec<[f64; 2]> {
    fn from(stroke: Stroke) -> Vec<[f64; 2]> {
        stroke.points
    }
}

/// A mark on a sheet at a world point, with a short text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    /// Where it stands, world metres `[x, z]`.
    pub at: [f64; 2],
    /// What it says: 1 to [`MAX_MARKER_TEXT_CHARS`] characters, none a control character.
    pub text: String,
}

/// A player's private notes on one sheet: freehand lines and markers with short text. Kept by
/// the window in the user's state, per world; never in the document and never in the
/// simulation, so no hash covers them (`docs/design/map.md`, *The tools*).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MapNotes {
    /// The format version, 1.
    pub gamecraft_map_notes: u32,
    /// The freehand lines. Default none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Stroke>,
    /// The markers. Default none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

impl Default for MapNotes {
    /// Empty notes of the current format version ([`MapNotes::new`]).
    fn default() -> MapNotes {
        MapNotes::new()
    }
}

impl<'de> Deserialize<'de> for MapNotes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_value(&value).map_err(de::Error::custom)
    }
}

impl MapNotes {
    /// New, empty notes (format version 1).
    pub fn new() -> MapNotes {
        MapNotes {
            gamecraft_map_notes: NOTES_FORMAT.current,
            strokes: Vec::new(),
            markers: Vec::new(),
        }
    }

    /// Reads notes from the text of their file, the format version first (a file of another
    /// version is refused as such), then the fields: an unknown key, a bad value or a list
    /// past its cap is refused naming the field (`markers[0].text`).
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut probe: Value =
            serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
        if let Value::Object(map) = &mut probe {
            NOTES_FORMAT.read(map).map_err(|e| e.to_string())?;
        }
        Self::from_value(&probe)
    }

    /// Reads notes from JSON, every refusal naming the field (`markers[0].text`): the version
    /// key, then `strokes` and `markers`.
    pub(crate) fn from_value(value: &Value) -> Result<Self, String> {
        let root = value.as_object().ok_or_else(|| path_object(""))?;
        for key in root.keys() {
            if !["gamecraft_map_notes", "strokes", "markers"].contains(&key.as_str()) {
                return Err(format!("{key} is not a known field"));
            }
        }
        let version = root
            .get("gamecraft_map_notes")
            .ok_or_else(|| "gamecraft_map_notes is missing".to_string())
            .and_then(|v| {
                v.as_u64()
                    .filter(|n| *n <= u64::from(u32::MAX))
                    .map(|n| n as u32)
                    .ok_or_else(|| "gamecraft_map_notes must be a whole number".to_string())
            })?;
        let mut notes = Self {
            gamecraft_map_notes: version,
            strokes: Vec::new(),
            markers: Vec::new(),
        };
        if let Some(strokes) = root.get("strokes") {
            let strokes = strokes.as_array().ok_or_else(|| {
                "strokes must be a list of strokes, each a list of points".to_string()
            })?;
            for (i, stroke) in strokes.iter().enumerate() {
                let path = format!("strokes[{i}]");
                notes.strokes.push(Stroke {
                    points: points_of(stroke, &path)?,
                });
            }
        }
        if let Some(markers) = root.get("markers") {
            let markers = markers
                .as_array()
                .ok_or_else(|| "markers must be a list of {at, text}".to_string())?;
            for (i, marker) in markers.iter().enumerate() {
                let path = format!("markers[{i}]");
                let map = marker.as_object().ok_or_else(|| path_object(&path))?;
                for key in map.keys() {
                    if !["at", "text"].contains(&key.as_str()) {
                        return Err(format!("{path}.{key} is not a known field"));
                    }
                }
                let at = map
                    .get("at")
                    .ok_or_else(|| format!("{path}.at is missing"))
                    .and_then(|v| point_of(v, &format!("{path}.at")))?;
                let text: String = map
                    .get("text")
                    .ok_or_else(|| format!("{path}.text is missing"))
                    .and_then(|v| {
                        serde_json::from_value(v.clone())
                            .map_err(|_| format!("{path}.text must be a string"))
                    })?;
                notes.markers.push(Marker { at, text });
            }
        }
        notes.validate()?;
        Ok(notes)
    }

    /// Checks the rules of [`MapNotes::parse`] on notes built in code: the lists within their
    /// caps, a stroke of two finite points or more, a marker at a finite point with a text of
    /// 1 to [`MAX_MARKER_TEXT_CHARS`] characters and no control character.
    pub fn validate(&self) -> Result<(), String> {
        match self.problems().first() {
            Some(why) => Err(why.clone()),
            None => Ok(()),
        }
    }

    /// Every rule of [`MapNotes::validate`] these notes break, each naming what breaks it,
    /// in the order of the file: the lists past their caps, then each stroke and marker that
    /// is not one ([`stroke_problem`], [`marker_problem`]).
    fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.strokes.len() > MAX_STROKES {
            out.push(format!(
                "strokes holds {}; a sheet's notes hold at most {MAX_STROKES} strokes",
                self.strokes.len()
            ));
        }
        for (i, stroke) in self.strokes.iter().enumerate() {
            out.extend(stroke_problem(i, stroke));
        }
        if self.markers.len() > MAX_MARKERS {
            out.push(format!(
                "markers holds {}; a sheet's notes hold at most {MAX_MARKERS} markers",
                self.markers.len()
            ));
        }
        for (i, marker) in self.markers.iter().enumerate() {
            out.extend(marker_problem(i, marker));
        }
        out
    }

    /// The notes as the text of their file: the version, then each stroke on one line of its
    /// own and each marker on one line, in a stable order, a newline at the end. A stroke or
    /// marker that breaks a rule of [`MapNotes::parse`] is left out, and so is one past the
    /// cap of its list; the second says each that was, by name, in the order of the file.
    /// One refused never takes the others with it: what keeps the rules is written.
    pub fn to_text(&self) -> (String, Vec<String>) {
        let mut left_out = Vec::new();
        let mut out = format!(
            "{{\n  \"gamecraft_map_notes\": {}",
            self.gamecraft_map_notes
        );
        out.push_str(",\n  \"strokes\": [");
        if self.strokes.len() > MAX_STROKES {
            left_out.push(format!(
                "strokes holds {}; a sheet's notes hold at most {MAX_STROKES} strokes",
                self.strokes.len()
            ));
        }
        let mut kept = 0usize;
        for (i, stroke) in self.strokes.iter().enumerate() {
            if i >= MAX_STROKES {
                break;
            }
            let line = match stroke_problem(i, stroke) {
                Some(why) => Err(why),
                None => points_line(&stroke.points),
            };
            match line {
                Ok(line) => {
                    out.push_str(if kept == 0 { "\n    " } else { ",\n    " });
                    out.push_str(&line);
                    kept += 1;
                }
                Err(why) => left_out.push(why),
            }
        }
        if kept > 0 {
            out.push_str("\n  ");
        }
        out.push_str("],\n  \"markers\": [");
        if self.markers.len() > MAX_MARKERS {
            left_out.push(format!(
                "markers holds {}; a sheet's notes hold at most {MAX_MARKERS} markers",
                self.markers.len()
            ));
        }
        let mut kept = 0usize;
        for (i, marker) in self.markers.iter().enumerate() {
            if i >= MAX_MARKERS {
                break;
            }
            let line = match marker_problem(i, marker) {
                Some(why) => Err(why),
                None => marker_line(i, marker),
            };
            match line {
                Ok(line) => {
                    out.push_str(if kept == 0 { "\n    " } else { ",\n    " });
                    out.push_str(&line);
                    kept += 1;
                }
                Err(why) => left_out.push(why),
            }
        }
        if kept > 0 {
            out.push_str("\n  ");
        }
        out.push_str("]\n}\n");
        (out, left_out)
    }
}

/// Why stroke `i` of notes is not one, as [`MapNotes::parse`] refuses it: 2 to
/// [`MAX_STROKE_POINTS`] finite points.
fn stroke_problem(i: usize, stroke: &Stroke) -> Option<String> {
    let n = stroke.points.len();
    if !(2..=MAX_STROKE_POINTS).contains(&n) {
        return Some(format!(
            "strokes[{i}] has {n} points; a stroke has 2 to {MAX_STROKE_POINTS}"
        ));
    }
    stroke
        .points
        .iter()
        .enumerate()
        .find(|(_, point)| !point.iter().all(|v| v.is_finite()))
        .map(|(j, _)| format!("strokes[{i}][{j}] must contain finite numbers"))
}

/// Why marker `i` of notes is not one, as [`MapNotes::parse`] refuses it: at a finite point,
/// with a text of 1 to [`MAX_MARKER_TEXT_CHARS`] characters and no control character.
fn marker_problem(i: usize, marker: &Marker) -> Option<String> {
    if !marker.at.iter().all(|v| v.is_finite()) {
        return Some(format!("markers[{i}].at must contain finite numbers"));
    }
    let chars = marker.text.chars().count();
    if chars == 0 || chars > MAX_MARKER_TEXT_CHARS {
        return Some(format!(
            "markers[{i}].text is {chars} characters; it must be 1 to {MAX_MARKER_TEXT_CHARS}"
        ));
    }
    marker
        .text
        .chars()
        .any(char::is_control)
        .then(|| format!("markers[{i}].text has a control character; it must be text in one line"))
}

/// One marker on one line of the notes' file: `{"at": [x, z], "text": "..."}`.
fn marker_line(i: usize, marker: &Marker) -> Result<String, String> {
    let text = serde_json::to_string(&marker.text)
        .map_err(|e| format!("markers[{i}].text cannot be written: {e}"))?;
    Ok(format!(
        "{{\"at\": {}, \"text\": {text}}}",
        point_line(&marker.at)?
    ))
}

/// `[[x, z], [x, z]]` on one line: the numbers as JSON writes them.
fn points_line(points: &[[f64; 2]]) -> Result<String, String> {
    let mut parts = Vec::with_capacity(points.len());
    for point in points {
        parts.push(point_line(point)?);
    }
    Ok(format!("[{}]", parts.join(", ")))
}

/// `[x, z]`: a point as JSON writes it.
fn point_line([x, z]: &[f64; 2]) -> Result<String, String> {
    let x = serde_json::to_string(x).map_err(|e| e.to_string())?;
    let z = serde_json::to_string(z).map_err(|e| e.to_string())?;
    Ok(format!("[{x}, {z}]"))
}

/// A list of points (`[[x, z], ...]`) as a stroke, or the refusal of one that is not.
fn points_of(value: &Value, path: &str) -> Result<Vec<[f64; 2]>, String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("{path} must be a list of points, each [x, z]"))?;
    list.iter()
        .enumerate()
        .map(|(j, point)| point_of(point, &format!("{path}[{j}]")))
        .collect()
}

/// One point `[x, z]` of two finite numbers, or the refusal of one that is not.
fn point_of(value: &Value, path: &str) -> Result<[f64; 2], String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("{path} must be a point [x, z] of two numbers"))?;
    if list.len() != 2 {
        return Err(format!("{path} must be a point [x, z] of two numbers"));
    }
    let mut out = [0.0; 2];
    for (k, item) in list.iter().enumerate() {
        let n = item
            .as_f64()
            .ok_or_else(|| format!("{path}[{k}] must be a number"))?;
        if !n.is_finite() {
            return Err(format!("{path}[{k}] must be a finite number"));
        }
        if let Some(slot) = out.get_mut(k) {
            *slot = n;
        }
    }
    Ok(out)
}
