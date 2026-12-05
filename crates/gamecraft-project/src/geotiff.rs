//! A GeoTIFF of one band of heights, for `terrain.import` (`heightmap.rs`; the decision and
//! its reasons are in `docs/decisions.md`): a small decoder of exactly what elevation rasters
//! come in, and no dependency.
//!
//! Read: a classic TIFF in either byte order, one band of 16-bit unsigned, 16-bit signed or
//! 32-bit float samples, uncompressed, LZW or Deflate, in strips or in tiles, with or without
//! horizontal differencing (Predictor 2). Not read, and said so: BigTIFF, every other sample
//! type, several bands, every other compression, the floating-point predictor, and a raster
//! marked min-is-white. Of the georeference the decoder keeps what the terrain needs: the
//! sample spacing (ModelPixelScale), which sets the terrain's scale; the no-data value
//! (GDAL_NODATA), whose samples are refused; and whether the CRS is projected, geographic
//! (degrees: refused) or absent (GeoKeyDirectoryTag).
//!
//! Nothing panics and nothing is trusted: every offset, count and length is checked against
//! the file before it is used, a chunk must decode to exactly the bytes its shape says, and a
//! code or a distance that is not valid is an error.

mod inflate;
mod lzw;

use gamecraft_math::utm::{UtmError, UtmZone, WGS84};
use gamecraft_world::{
    Heightmap,
    heightmap::HEIGHTMAP_SIDE_MAX,
    limits::{TERRAIN_CELL_MAX_M, TERRAIN_CELL_MIN_M, TERRAIN_SIZE_MAX_M, TERRAIN_SIZE_MIN_M},
};

/// The cut-short message of every read.
const CUT: &str = "the GeoTIFF is cut short";
/// The most values of one tag that are read: the strips or tiles of a height raster are a few
/// thousand, so this only stops a tag that claims the whole file.
const MAX_VALUES: usize = 1 << 20;
/// The most bytes one strip or tile may hold once decoded (a 4096 x 4096 tile of floats).
const MAX_CHUNK_BYTES: usize = 64 << 20;
/// Two spacings this close in proportion are the same one.
const SAME: f64 = 1e-6;

/// The samples of a GeoTIFF the importer reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeoSample {
    /// 16 bits, unsigned: raw numbers, with `scale_m` and `offset_m`.
    U16,
    /// 16 bits, signed: raw numbers, with `scale_m` and `offset_m`.
    I16,
    /// 32 bits, IEEE float: metres.
    F32,
}

impl GeoSample {
    /// Its name in answers (`sample_format`).
    pub fn name(self) -> &'static str {
        match self {
            GeoSample::U16 => "u16",
            GeoSample::I16 => "i16",
            GeoSample::F32 => "f32",
        }
    }

    /// Whether its numbers are raw and take `scale_m` and `offset_m`.
    pub fn takes_scale(self) -> bool {
        !matches!(self, GeoSample::F32)
    }
}

/// How a GeoTIFF's samples are compressed, strip by strip or tile by tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeoCompression {
    /// Not compressed.
    None,
    /// LZW (TIFF 6.0, section 13).
    Lzw,
    /// A zlib stream around Deflate blocks (RFC 1950 and 1951).
    Deflate,
}

impl GeoCompression {
    /// Its name in a sentence: `LZW`, `Deflate`, `no compression`.
    fn label(self) -> &'static str {
        match self {
            GeoCompression::None => "no compression",
            GeoCompression::Lzw => "LZW",
            GeoCompression::Deflate => "Deflate",
        }
    }

    /// Its name in answers (`compression`).
    pub fn name(self) -> &'static str {
        match self {
            GeoCompression::None => "none",
            GeoCompression::Lzw => "lzw",
            GeoCompression::Deflate => "deflate",
        }
    }
}

/// The coordinate reference system the GeoTIFF's keys name, with its EPSG code when they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeoCrs {
    /// No keys: a plain raster of heights, as the raw formats are.
    None,
    /// Projected: its units are those of a plane.
    Projected(Option<u16>),
    /// Geographic: degrees.
    Geographic(Option<u16>),
}

impl GeoCrs {
    /// As the answer says it: `projected (EPSG:32631)`, `projected`, `none`.
    pub fn describe(self) -> String {
        let code = |kind: &str, epsg: Option<u16>| match epsg {
            Some(code) => format!("{kind} (EPSG:{code})"),
            None => kind.to_string(),
        };
        match self {
            GeoCrs::None => "none".into(),
            GeoCrs::Projected(epsg) => code("projected", epsg),
            GeoCrs::Geographic(epsg) => code("geographic", epsg),
        }
    }
}

/// Where a sample of a GeoTIFF lies in its CRS (ModelTiepointTag): the sample at `column`,
/// `row` lies at `easting`, `northing` (metres, in a projected CRS).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeoTie {
    pub column: f64,
    pub row: f64,
    pub easting: f64,
    pub northing: f64,
}

/// What a GeoTIFF says of itself that the terrain needs.
#[derive(Clone, Debug, PartialEq)]
pub struct GeoTiff {
    /// Samples along x, 2 to 2049.
    pub cols: u32,
    /// Samples along z, 2 to 2049.
    pub rows: u32,
    pub sample: GeoSample,
    pub compression: GeoCompression,
    /// Tiles rather than strips.
    pub tiled: bool,
    /// ModelPixelScale's first number: the distance between two samples along x, in the units
    /// of a projected CRS (metres).
    pub spacing_m: Option<f64>,
    /// GDAL_NODATA: the number that marks a sample without a height.
    pub nodata: Option<f64>,
    pub crs: GeoCrs,
    /// ModelPixelScale's second number: the distance between two samples along the northing.
    pub spacing_northing_m: Option<f64>,
    /// ModelTiepointTag: where a sample lies in the CRS.
    pub tie: Option<GeoTie>,
    /// RasterTypeGeoKey is 2 (PixelIsPoint): a sample lies on its pixel's corner; the default
    /// (PixelIsArea, 1) puts it at the pixel's centre.
    pub point_samples: bool,
    /// ProjectionGeoKey: the EPSG method code of a user-defined projected CRS.
    pub projection: Option<u16>,
    /// GeographicTypeGeoKey: the EPSG code of the geographic CRS.
    pub geographic: Option<u16>,
    /// A ModelTransformationTag is present: a 4 x 4 matrix, not read.
    pub matrix: bool,
}

impl GeoTiff {
    /// Whether the file states its sample spacing, and so its scale.
    pub fn states_scale(&self) -> bool {
        self.spacing_m.is_some()
    }

    /// The terrain's `cell_m` for this file: `None` when the file states no spacing and the
    /// command gives none, else the command's own, which for a file that states its spacing
    /// may only repeat it. An error names both values when they differ, or the range of
    /// `cell_m` when the spacing is outside it.
    pub fn cell_m(&self, given: Option<f64>) -> Result<Option<f64>, String> {
        let Some(spacing) = self.spacing_m else {
            return Ok(given);
        };
        if let Some(given) = given
            && (given - spacing).abs() > SAME * spacing.abs().max(1.0)
        {
            return Err(format!(
                "`cell_m` is {given}, but the GeoTIFF says its samples are {spacing} m apart \
                 (ModelPixelScale); leave `cell_m` out or give {spacing}"
            ));
        }
        if !(TERRAIN_CELL_MIN_M..=TERRAIN_CELL_MAX_M).contains(&spacing) {
            return Err(format!(
                "the GeoTIFF's samples are {spacing} m apart (ModelPixelScale), outside the \
                 {TERRAIN_CELL_MIN_M} to {TERRAIN_CELL_MAX_M} m of `cell_m`; resample the \
                 raster first (for example gdalwarp -tr 1 1)"
            ));
        }
        Ok(Some(spacing))
    }

    /// The terrain's `size_m` for this file: `None` when the file states no spacing and the
    /// command gives none, else the command's own, which for a file that states its spacing
    /// may only repeat the raster's width, (cols - 1) sample intervals. An error names both
    /// values when they differ, or the range of `size_m` when the raster is too narrow or too
    /// wide for a terrain.
    pub fn size_m(&self, given: Option<f64>) -> Result<Option<f64>, String> {
        let Some(spacing) = self.spacing_m else {
            return Ok(given);
        };
        let width = f64::from(self.cols.saturating_sub(1)) * spacing;
        if let Some(given) = given
            && (given - width).abs() > SAME * width.abs().max(1.0)
        {
            return Err(format!(
                "`size_m` is {given}, but the GeoTIFF's {} samples are {spacing} m apart \
                 (ModelPixelScale) and span {width} m; leave `size_m` out or give {width}",
                self.cols
            ));
        }
        if !(TERRAIN_SIZE_MIN_M..=TERRAIN_SIZE_MAX_M).contains(&width) {
            return Err(format!(
                "the GeoTIFF's {} samples are {spacing} m apart (ModelPixelScale) and span \
                 {width} m, outside the {TERRAIN_SIZE_MIN_M} to {TERRAIN_SIZE_MAX_M} m of \
                 `size_m`; crop or resample the raster first",
                self.cols
            ));
        }
        Ok(Some(width))
    }
}

/// A GeoTIFF read for the terrain.
#[derive(Clone, Debug)]
pub struct GeoElevation {
    /// The heightmap: heights in metres.
    pub map: Heightmap,
    /// What the file says of itself.
    pub geotiff: GeoTiff,
}

/// The heightmap of a GeoTIFF, and what it says of itself. `scale_m` and `offset_m` are the
/// command's own (`None` when it gave none): they must be left out for 32-bit floats, which
/// hold metres, and they turn the 16-bit samples into metres as for the raw formats (height =
/// number x scale + offset). A geographic CRS, a no-data sample and anything the decoder does
/// not read are errors, never a panic.
pub fn read_geotiff(
    bytes: &[u8],
    scale_m: Option<f64>,
    offset_m: Option<f64>,
) -> Result<GeoElevation, String> {
    let parsed = Parsed::read(bytes)?;
    if !parsed.info.sample.takes_scale() && (scale_m.is_some() || offset_m.is_some()) {
        return Err(
            "`scale_m` and `offset_m` belong to the 16-bit GeoTIFFs (sample format u16 and \
             i16), whose numbers are raw; this GeoTIFF holds 32-bit floats (f32), which are \
             metres"
                .into(),
        );
    }
    let (scale_m, offset_m) = (scale_m.unwrap_or(1.0), offset_m.unwrap_or(0.0));
    if !(scale_m.is_finite() && offset_m.is_finite()) {
        return Err("`scale_m` and `offset_m` must be finite numbers".into());
    }
    let samples = parsed.samples(bytes)?;
    let cols = parsed.info.cols as usize;
    // No-data samples are said in their place before the heightmap's own check, which would
    // take a raw -9999 for a height.
    if let Some(nodata) = parsed.info.nodata {
        let is_nodata = |v: f32| v == nodata as f32 || (nodata.is_nan() && v.is_nan());
        let gaps: Vec<usize> = samples
            .iter()
            .enumerate()
            .filter_map(|(i, v)| is_nodata(*v).then_some(i))
            .collect();
        if let Some(&first) = gaps.first() {
            let (column, row) = (first % cols + 1, first / cols + 1);
            let many = gaps.len() > 1;
            return Err(format!(
                "the GeoTIFF names {nodata} as its no-data value (GDAL_NODATA) and {} sample{} \
                 hold{} it, the first at column {column}, row {row}; fill the gaps before \
                 importing (for example gdal_fillnodata.py)",
                gaps.len(),
                if many { "s" } else { "" },
                if many { "" } else { "s" },
            ));
        }
    }
    let map = Heightmap::from_samples(parsed.info.cols, parsed.info.rows, |c, r| {
        let i = r as usize * cols + c as usize;
        let Some(v) = samples.get(i).copied() else {
            return f64::NAN;
        };
        if parsed.info.sample.takes_scale() {
            f64::from(v) * scale_m + offset_m
        } else {
            f64::from(v)
        }
    })
    .map_err(sentence_with_place)?;
    Ok(GeoElevation {
        map,
        geotiff: parsed.info,
    })
}

/// The heightmap's error with the sample's place as the other importers say it: "the sample at
/// column 1, row 1 is ...".
fn sentence_with_place(error: String) -> String {
    // "the height at (c, r) is h; every height must be ..." is its only shape.
    let place = error
        .strip_prefix("the height at (")
        .and_then(|rest| rest.split_once(')'))
        .and_then(|(at, _)| at.split_once(','))
        .and_then(|(c, r)| {
            Some((
                c.trim().parse::<usize>().ok()?,
                r.trim().parse::<usize>().ok()?,
            ))
        });
    match place {
        Some((c, r)) => {
            let value = error
                .split_once(") is ")
                .and_then(|(_, rest)| rest.split_once("; every height"))
                .map_or("", |(value, _)| value);
            format!(
                "the sample at column {}, row {} is {value}; every sample is a finite number \
                 of metres within plus or minus 1 000 000",
                c + 1,
                r + 1
            )
        }
        None => error,
    }
}

/// A TIFF being read: its bytes and their byte order.
struct Tiff<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl<'a> Tiff<'a> {
    /// The classic TIFF whose bytes these are: `II` or `MM`, then 42.
    fn new(bytes: &'a [u8]) -> Result<Tiff<'a>, String> {
        let order = bytes
            .get(..2)
            .ok_or("the file is cut short before its byte-order mark")?;
        let little = match order {
            b"II" => true,
            b"MM" => false,
            _ => {
                return Err(
                    "the file is not a TIFF: it does not start with II or MM (a GeoTIFF is a \
                     TIFF)"
                        .into(),
                );
            }
        };
        let tiff = Tiff { bytes, little };
        let magic = tiff.u16_at(2)?;
        match magic {
            42 => Ok(tiff),
            43 => Err(
                "the file is a BigTIFF, which is not read; save it as a classic TIFF (for \
                 example gdal_translate -co BIGTIFF=NO)"
                    .into(),
            ),
            _ => Err(format!(
                "the file is not a TIFF: its magic number is {magic}, not 42"
            )),
        }
    }

    fn u16_at(&self, at: usize) -> Result<u16, String> {
        let end = at.checked_add(2).ok_or(CUT)?;
        let b: [u8; 2] = self
            .bytes
            .get(at..end)
            .ok_or(CUT)?
            .try_into()
            .map_err(|_| CUT.to_string())?;
        Ok(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32_at(&self, at: usize) -> Result<u32, String> {
        let end = at.checked_add(4).ok_or(CUT)?;
        let b: [u8; 4] = self
            .bytes
            .get(at..end)
            .ok_or(CUT)?
            .try_into()
            .map_err(|_| CUT.to_string())?;
        Ok(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    /// The entries of the first image file directory, in file order.
    fn entries(&self) -> Result<Vec<Entry>, String> {
        let first = self.u32_at(4)?;
        if first == 0 {
            return Err("the TIFF holds no image (its first IFD offset is 0)".into());
        }
        let first = usize::try_from(first).map_err(|_| CUT.to_string())?;
        let count = usize::from(self.u16_at(first)?);
        if count == 0 {
            return Err("the TIFF holds no image (its first IFD lists no entries)".into());
        }
        let start = first.checked_add(2).ok_or(CUT)?;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let at = start.checked_add(i * 12).ok_or(CUT)?;
            let size = at.checked_add(4).ok_or(CUT)?;
            let value = size.checked_add(4).ok_or(CUT)?;
            out.push(Entry {
                tag: self.u16_at(at)?,
                ty: self.u16_at(at.checked_add(2).ok_or(CUT)?)?,
                count: usize::try_from(self.u32_at(size)?).map_err(|_| CUT.to_string())?,
                at: value,
            });
        }
        Ok(out)
    }
}

/// One entry of an image file directory (IFD): a tag, the type and count of its values, and
/// where its four value bytes start.
#[derive(Clone, Copy, Debug)]
struct Entry {
    tag: u16,
    ty: u16,
    count: usize,
    at: usize,
}

/// The bytes of one value of TIFF type `ty`.
fn type_size(ty: u16) -> Result<usize, String> {
    match ty {
        1 | 2 | 6 | 7 => Ok(1),
        3 | 8 => Ok(2),
        4 | 9 | 11 => Ok(4),
        5 | 10 | 12 => Ok(8),
        _ => Err(format!(
            "a tag holds values of TIFF type {ty}, which is not read"
        )),
    }
}

/// The number in the 1, 2, 4 or 8 bytes of `b`, in the file's byte order.
fn word(b: &[u8], little: bool) -> Result<u64, String> {
    let mut bytes = [0u8; 8];
    let n = b.len();
    for (k, byte) in b.iter().enumerate().take(8) {
        if let Some(slot) = bytes.get_mut(k) {
            *slot = *byte;
        }
    }
    if n > 8 {
        return Err(CUT.into());
    }
    Ok(if little {
        u64::from_le_bytes(bytes)
    } else {
        u64::from_be_bytes(bytes) >> (8 * (8 - n))
    })
}

impl Entry {
    /// Where the entry's values start: in its own four bytes, or at the offset they hold.
    fn place(&self, tiff: &Tiff) -> Result<usize, String> {
        let total = self.count.checked_mul(type_size(self.ty)?).ok_or(CUT)?;
        if total <= 4 {
            return Ok(self.at);
        }
        usize::try_from(tiff.u32_at(self.at)?).map_err(|_| CUT.to_string())
    }

    /// Its values as numbers (a rational as its quotient); empty for no values.
    fn numbers(&self, tiff: &Tiff) -> Result<Vec<f64>, String> {
        if self.count > MAX_VALUES {
            return Err(format!(
                "tag {} names {} values, more than this importer reads",
                self.tag, self.count
            ));
        }
        let size = type_size(self.ty)?;
        let place = self.place(tiff)?;
        let end = place
            .checked_add(self.count.saturating_mul(size))
            .ok_or(CUT)?;
        let data = tiff.bytes.get(place..end).ok_or_else(|| {
            format!(
                "tag {} points past the end of the file (it is cut short)",
                self.tag
            )
        })?;
        let mut out = Vec::with_capacity(self.count);
        for i in 0..self.count {
            let at = i * size;
            let b = || data.get(at..at + size).ok_or(CUT);
            let read = || word(b()?, tiff.little);
            let value = match self.ty {
                1 | 2 | 7 => f64::from(*b()?.first().ok_or(CUT)?),
                6 => f64::from(*b()?.first().ok_or(CUT)? as i8),
                3 => f64::from(read()? as u16),
                8 => f64::from(read()? as u16 as i16),
                4 => f64::from(read()? as u32),
                9 => f64::from(read()? as u32 as i32),
                11 => f64::from(f32::from_bits(read()? as u32)),
                12 => f64::from_bits(read()?),
                // A rational: numerator over denominator, never over zero.
                _ => {
                    let w = b()?;
                    let num = word(w.get(..4).ok_or(CUT)?, tiff.little)?;
                    let den = word(w.get(4..).ok_or(CUT)?, tiff.little)?;
                    let (num, den) = if self.ty == 10 {
                        (f64::from(num as u32 as i32), f64::from(den as u32 as i32))
                    } else {
                        (num as f64, den as f64)
                    };
                    if den == 0.0 { f64::NAN } else { num / den }
                }
            };
            out.push(value);
        }
        Ok(out)
    }

    /// Its one value as a whole number, when it is one.
    fn whole(&self, tiff: &Tiff) -> Result<Option<u32>, String> {
        self.numbers(tiff)?
            .first()
            .map(|v| {
                (v.is_finite() && *v >= 0.0 && v.fract() == 0.0 && *v <= 4_294_967_295.0)
                    .then_some(*v as u32)
                    .ok_or_else(|| format!("tag {} is {v}, not a whole number", self.tag))
            })
            .transpose()
    }

    /// Its text (an ASCII tag), without the closing NUL.
    fn text(&self, tiff: &Tiff) -> Result<Option<String>, String> {
        if self.count == 0 {
            return Ok(None);
        }
        let place = self.place(tiff)?;
        let end = place.checked_add(self.count).ok_or(CUT)?;
        let data = tiff.bytes.get(place..end).ok_or(CUT)?;
        let text = data.strip_suffix(&[0]).unwrap_or(data);
        String::from_utf8(text.to_vec())
            .map(Some)
            .map_err(|_| format!("tag {} is not text (UTF-8)", self.tag))
    }
}

/// How a raster is cut: strips of `per` rows (the last holds fewer), or tiles of `width` by
/// `length` samples (zero past the raster's edge).
#[derive(Clone, Copy, Debug)]
enum Chunks {
    Strips { per: usize },
    Tiles { width: usize, length: usize },
}

/// A GeoTIFF's first IFD, read once: what the file says, and where its samples are.
struct Parsed {
    info: GeoTiff,
    bits: u16,
    predictor: u16,
    little: bool,
    chunks: Chunks,
    /// (offset, length) of every strip or tile, in order.
    places: Vec<(usize, usize)>,
}

impl Parsed {
    fn read(bytes: &[u8]) -> Result<Parsed, String> {
        let tiff = Tiff::new(bytes)?;
        let entries = tiff.entries()?;
        let entry = |tag: u16| entries.iter().find(|e| e.tag == tag);
        let whole = |tag: u16| -> Result<Option<u32>, String> {
            entry(tag).map_or(Ok(None), |e| e.whole(&tiff))
        };
        let or = |tag: u16, default: u32| whole(tag).map(|v| v.unwrap_or(default));

        // The shape, within what a heightmap is.
        let side = |value: u32, what: &str| -> Result<u32, String> {
            (2..=HEIGHTMAP_SIDE_MAX)
                .contains(&value)
                .then_some(value)
                .ok_or_else(|| {
                    format!(
                        "the GeoTIFF is {value} samples {what}; a heightmap is 2 to \
                         {HEIGHTMAP_SIDE_MAX} samples a side"
                    )
                })
        };
        let cols = side(or(256, 0)?, "wide")?;
        let rows = side(or(257, 0)?, "high")?;

        // What a sample is.
        let bands = or(277, 1)?;
        if bands != 1 {
            return Err(format!(
                "the GeoTIFF has {bands} bands (SamplesPerPixel {bands}); a height raster has \
                 one: take the band that holds the heights out first (for example \
                 gdal_translate -b 1)"
            ));
        }
        let (bits, format) = (or(258, 1)?, or(339, 1)?);
        let format_name = match format {
            1 => "unsigned",
            2 => "signed",
            3 => "float",
            4 => "undefined",
            other => {
                return Err(format!(
                    "the GeoTIFF's samples are of TIFF sample format {other}, which is not read"
                ));
            }
        };
        let sample = match (bits, format) {
            (16, 1) => GeoSample::U16,
            (16, 2) => GeoSample::I16,
            (32, 3) => GeoSample::F32,
            _ => {
                return Err(format!(
                    "the GeoTIFF holds {bits}-bit {format_name} samples; give 16-bit unsigned, \
                     16-bit signed or 32-bit float (for example gdal_translate -outdtype \
                     Float32, UInt16 or Int16)"
                ));
            }
        };

        let compression = match or(259, 1)? {
            1 => GeoCompression::None,
            5 => GeoCompression::Lzw,
            8 | 32946 => GeoCompression::Deflate,
            other => {
                let name = match other {
                    2 => "CCITT modified Huffman RLE",
                    3 => "CCITT Group 3",
                    4 => "CCITT Group 4",
                    7 => "JPEG",
                    32773 => "PackBits",
                    32809 => "ThunderScan",
                    34712 => "JPEG 2000",
                    34925 => "LZMA",
                    50000 => "ZSTD",
                    50001 => "WebP",
                    50013 => "LERC",
                    _ => "an unknown method",
                };
                return Err(format!(
                    "the GeoTIFF is compressed with {name} (compression {other}), which is not \
                     read; save it uncompressed, with LZW or with Deflate (for example \
                     gdal_translate -co COMPRESS=DEFLATE)"
                ));
            }
        };
        let predictor = or(317, 1)?;
        match predictor {
            1 => {}
            2 if sample.takes_scale() => {}
            2 => {
                return Err(
                    "the GeoTIFF codes its floats with horizontal differences (Predictor 2), \
                     which only integer samples take; save it again without a predictor \
                     (PREDICTOR=1)"
                        .into(),
                );
            }
            3 => {
                return Err(
                    "the GeoTIFF uses the floating-point predictor (Predictor 3), which is not \
                     read; save it again without a predictor (for example gdal_translate -co \
                     COMPRESS=DEFLATE -co PREDICTOR=1)"
                        .into(),
                );
            }
            other => {
                return Err(format!(
                    "the GeoTIFF uses Predictor {other}, which is not read; save it again \
                     without a predictor (PREDICTOR=1)"
                ));
            }
        }
        let photometric = or(262, 1)?;
        match photometric {
            1 => {}
            0 => {
                return Err(
                    "the GeoTIFF is marked min-is-white (PhotometricInterpretation 0), so its \
                     numbers count down from white; an elevation raster holds its heights as \
                     they are (min-is-black, 1)"
                        .into(),
                );
            }
            other => {
                return Err(format!(
                    "the GeoTIFF is marked PhotometricInterpretation {other}, not 1 \
                     (min-is-black): an elevation raster is one plain band of heights"
                ));
            }
        }

        // Where the samples are: strips, or tiles.
        let per_sample = bits as usize / 8;
        let (chunks, places) = match (whole(322)?, whole(323)?) {
            (Some(width), Some(length)) => {
                let (width, length) = (width as usize, length as usize);
                let chunk_bytes = width
                    .checked_mul(length)
                    .and_then(|n| n.checked_mul(per_sample));
                if width == 0 || length == 0 || chunk_bytes.is_none_or(|n| n > MAX_CHUNK_BYTES) {
                    return Err(format!(
                        "the GeoTIFF names tiles of {width} by {length} samples, which is not a \
                         tile of a height raster (tiles are 16 to 4096 samples a side)"
                    ));
                }
                let expected =
                    cols.div_ceil(width as u32) as usize * rows.div_ceil(length as u32) as usize;
                let (Some(offsets), Some(counts)) = (entry(324), entry(325)) else {
                    return Err(
                        "the GeoTIFF has tiles but does not say where their bytes are \
                         (TileOffsets and TileByteCounts)"
                            .into(),
                    );
                };
                let places = places(
                    offsets.numbers(&tiff)?,
                    counts.numbers(&tiff)?,
                    expected,
                    "tiles",
                    bytes.len(),
                    compression,
                )?;
                (Chunks::Tiles { width, length }, places)
            }
            (None, None) => {
                let per = whole(278)?.filter(|v| *v > 0).map_or(rows, |v| v.min(rows)) as usize;
                let expected = rows.div_ceil(per as u32) as usize;
                let (Some(offsets), Some(counts)) = (entry(273), entry(279)) else {
                    return Err(if entry(273).is_none() {
                        "the GeoTIFF does not say where its strips are (StripOffsets)".to_string()
                    } else {
                        "the GeoTIFF says where its strips are but not how long they are \
                         (strip byte counts, StripByteCounts)"
                            .into()
                    });
                };
                let places = places(
                    offsets.numbers(&tiff)?,
                    counts.numbers(&tiff)?,
                    expected,
                    "strips",
                    bytes.len(),
                    compression,
                )?;
                (Chunks::Strips { per }, places)
            }
            _ => {
                return Err(
                    "the GeoTIFF names a tile's width but not its length (TileWidth and \
                     TileLength come together)"
                        .into(),
                );
            }
        };

        // The georeference.
        let scale = entry(33550)
            .map(|e| e.numbers(&tiff))
            .transpose()?
            .unwrap_or_default();
        let positive = |v: Option<f64>| v.filter(|v| v.is_finite() && *v > 0.0);
        let spacing_m = positive(scale.first().copied());
        let spacing_northing_m = positive(scale.get(1).copied());
        let nodata = entry(42113)
            .map(|e| e.text(&tiff))
            .transpose()?
            .flatten()
            .and_then(|text| text.trim().parse::<f64>().ok());
        let keys = GeoKeys::read(entry(34735), &tiff)?;
        let crs = keys.crs()?;
        let tie = match entry(33922) {
            Some(e) => tie_of(&e.numbers(&tiff)?)?,
            None => None,
        };

        Ok(Parsed {
            info: GeoTiff {
                cols,
                rows,
                sample,
                compression,
                tiled: matches!(chunks, Chunks::Tiles { .. }),
                spacing_m,
                nodata,
                crs,
                spacing_northing_m,
                tie,
                point_samples: keys.value(1025) == Some(2),
                projection: keys.value(3074),
                geographic: keys.epsg(2048).or_else(|| keys.epsg(2049)),
                matrix: entry(34264).is_some(),
            },
            bits: bits as u16,
            predictor: predictor as u16,
            little: tiff.little,
            chunks,
            places,
        })
    }

    /// The raw samples of the raster, row-major.
    fn samples(&self, bytes: &[u8]) -> Result<Vec<f32>, String> {
        let (cols, rows) = (self.info.cols as usize, self.info.rows as usize);
        let mut out = vec![f32::NAN; cols * rows];
        let per = usize::from(self.bits) / 8;
        for (i, &(offset, length)) in self.places.iter().enumerate() {
            let end = offset.checked_add(length).ok_or(CUT)?;
            let data = bytes.get(offset..end).ok_or(CUT)?;
            let (column, row, width, height) = match self.chunks {
                Chunks::Strips { per } => {
                    let first = i * per;
                    (0, first, cols, per.min(rows.saturating_sub(first)))
                }
                Chunks::Tiles { width, length } => {
                    let across = cols.div_ceil(width);
                    ((i % across) * width, (i / across) * length, width, length)
                }
            };
            let expected = width
                .checked_mul(height)
                .and_then(|n| n.checked_mul(per))
                .ok_or(CUT)?;
            let what = if self.info.tiled {
                format!("tile {}", i + 1)
            } else {
                format!("strip {}", i + 1)
            };
            let raw = match self.info.compression {
                GeoCompression::None => {
                    if data.len() != expected {
                        return Err(format!(
                            "the GeoTIFF's {what} holds {} bytes where its shape says \
                             {expected}: the file is not what its tags claim",
                            data.len()
                        ));
                    }
                    data.to_vec()
                }
                GeoCompression::Lzw => lzw::decode(data, expected).map_err(|e| {
                    format!(
                        "the GeoTIFF's {what} ({}) {e}",
                        self.info.compression.label()
                    )
                })?,
                GeoCompression::Deflate => inflate::zlib(data, expected).map_err(|e| {
                    format!(
                        "the GeoTIFF's {what} ({}) {e}",
                        self.info.compression.label()
                    )
                })?,
            };
            for line in 0..height {
                // The predictor starts again on every line of a strip or tile.
                let mut previous: Option<u32> = None;
                for col in 0..width {
                    let at = (line * width + col) * per;
                    let Some(b) = raw.get(at..at + per) else {
                        return Err(format!(
                            "the GeoTIFF's {what} is cut short: fewer samples than its shape \
                             says"
                        ));
                    };
                    let value = word(b, self.little)?;
                    let value = match per {
                        2 => u32::from(u16::try_from(value).map_err(|_| CUT.to_string())?),
                        _ => u32::try_from(value).map_err(|_| CUT.to_string())?,
                    };
                    let value = match (self.predictor, previous) {
                        // Horizontal differencing: each sample is the one before it plus a
                        // difference, wrapping at the sample's width.
                        (2, Some(p)) => p.wrapping_add(value) & 0xffff,
                        _ => value,
                    };
                    previous = Some(value);
                    let (c, r) = (column + col, row + line);
                    if let Some(slot) = out.get_mut(r * cols + c).filter(|_| c < cols && r < rows) {
                        *slot = match self.info.sample {
                            GeoSample::U16 => value as u16 as f32,
                            GeoSample::I16 => value as u16 as i16 as f32,
                            GeoSample::F32 => f32::from_bits(value),
                        };
                    }
                }
            }
        }
        Ok(out)
    }
}

/// The strips or tiles (`what`, singular) at the offsets and lengths the tags name: as many
/// as the raster has, and each within the file.
fn places(
    offsets: Vec<f64>,
    counts: Vec<f64>,
    expected: usize,
    what: &str,
    file_len: usize,
    compression: GeoCompression,
) -> Result<Vec<(usize, usize)>, String> {
    if offsets.len() != expected || counts.len() != expected {
        return Err(format!(
            "the GeoTIFF names {} offsets and {} lengths of its {what}s, where its shape has \
             {expected}: the file is not what its tags claim",
            offsets.len(),
            counts.len()
        ));
    }
    let mut out = Vec::with_capacity(expected);
    for (i, (offset, count)) in offsets.iter().zip(&counts).enumerate() {
        let size = |v: f64, name: &str| -> Result<usize, String> {
            (v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= 4_294_967_295.0)
                .then_some(v as usize)
                .ok_or_else(|| {
                    format!(
                        "the GeoTIFF's {what} {} has a {name} of {v}, not a whole number of \
                         bytes",
                        i + 1
                    )
                })
        };
        let (offset, count) = (size(*offset, "offset")?, size(*count, "length")?);
        if offset.checked_add(count).is_none_or(|end| end > file_len) {
            return Err(format!(
                "the GeoTIFF's {what} {} is cut short: it runs past the end of the file ({})",
                i + 1,
                compression.label()
            ));
        }
        out.push((offset, count));
    }
    Ok(out)
}

/// The CRS the GeoKeyDirectoryTag names, with its refusals: geographic and geocentric
/// coordinates are not the metres of a plane, and neither is a projected CRS in feet.
/// The GeoKeyDirectoryTag (34735) read into 16-bit numbers: its header of four and its
/// keys of four each (id, location, count, value). Only values that stand in the entry
/// itself (location 0) are read.
#[derive(Clone, Debug, Default)]
struct GeoKeys {
    shorts: Vec<u16>,
}

impl GeoKeys {
    /// The tag's numbers, checked: whole 16-bit numbers, a header of four and as many keys
    /// of four as the header's count names.
    fn read(entry: Option<&Entry>, tiff: &Tiff) -> Result<GeoKeys, String> {
        let Some(entry) = entry else {
            return Ok(GeoKeys::default());
        };
        let numbers = entry.numbers(tiff)?;
        let mut shorts = Vec::with_capacity(numbers.len());
        for v in &numbers {
            if !(v.is_finite() && *v >= 0.0 && v.fract() == 0.0 && *v <= 65535.0) {
                return Err(format!(
                    "the GeoTIFF's GeoKeyDirectoryTag holds {v}, not a whole number of 16 bits"
                ));
            }
            shorts.push(*v as u16);
        }
        let keys = GeoKeys { shorts };
        let header = keys
            .shorts
            .first_chunk::<4>()
            .ok_or_else(|| CUT.to_string())?;
        let count = usize::from(header.get(3).copied().unwrap_or(0));
        if keys.body().len() < count.saturating_mul(4) {
            return Err(format!(
                "the GeoTIFF's GeoKeyDirectoryTag names {count} keys and holds fewer: it is cut \
                 short"
            ));
        }
        Ok(keys)
    }

    /// The numbers after the header.
    fn body(&self) -> &[u16] {
        self.shorts.get(4..).unwrap_or(&[])
    }

    /// A key's value, when it stands in the entry itself (location 0).
    fn value(&self, key: u16) -> Option<u16> {
        self.body()
            .as_chunks::<4>()
            .0
            .iter()
            .find(|c| c.first() == Some(&key))
            .filter(|c| c.get(1) == Some(&0))
            .and_then(|c| c.get(3).copied())
    }

    /// An EPSG code, when the key names one (32767 is a user-defined CRS).
    fn epsg(&self, key: u16) -> Option<u16> {
        self.value(key).filter(|v| *v != 32767 && *v != 0)
    }
}

/// The ModelTiepointTag (33922) as the first of its points: three or six numbers, `I`, `J`,
/// `K`, `X`, `Y`, `Z`, of which the raster's height is dropped. All finite, or an error.
fn tie_of(numbers: &[f64]) -> Result<Option<GeoTie>, String> {
    if numbers.is_empty() {
        return Ok(None);
    }
    if numbers.len() != 3 && !numbers.len().is_multiple_of(6) {
        return Err(format!(
            "the GeoTIFF's ModelTiepointTag holds {} numbers; a tie point is 3 (I, J, X) or 6 \
             (I, J, K, X, Y, Z), and the tag holds whole ones",
            numbers.len()
        ));
    }
    let bad = |v: f64, name: &str| {
        format!("the GeoTIFF's ModelTiepointTag holds {v} for {name}, not a finite number")
    };
    let get = |index: usize, name: &str| -> Result<f64, String> {
        numbers
            .get(index)
            .copied()
            .ok_or_else(|| format!("the GeoTIFF's ModelTiepointTag is cut short before {name}"))
    };
    let (i, j) = (get(0, "I")?, get(1, "J")?);
    let (x, y) = if numbers.len() >= 6 {
        (get(3, "X")?, get(4, "Y")?)
    } else {
        (get(2, "X")?, f64::NAN)
    };
    if !i.is_finite() {
        return Err(bad(i, "I"));
    }
    if !j.is_finite() {
        return Err(bad(j, "J"));
    }
    if !x.is_finite() {
        return Err(bad(x, "X"));
    }
    if !y.is_finite() {
        return Err(
            "the GeoTIFF's ModelTiepointTag holds three numbers (I, J, X) with no northing Y; \
             the frame of a raster needs both"
                .into(),
        );
    }
    Ok(Some(GeoTie {
        column: i,
        row: j,
        easting: x,
        northing: y,
    }))
}

impl GeoKeys {
    /// The CRS the GeoKeyDirectoryTag names, with its refusals: geographic and geocentric
    /// coordinates are not the metres of a plane, and neither is a projected CRS in feet.
    fn crs(&self) -> Result<GeoCrs, String> {
        if self.shorts.is_empty() {
            return Ok(GeoCrs::None);
        }
        // An EPSG code, when the key names one (32767 is a user-defined CRS).
        let epsg = |key: u16| self.epsg(key);
        let geographic = || GeoCrs::Geographic(epsg(2048).or_else(|| epsg(2049)));
        let crs = match self.value(1024) {
            Some(2) => geographic(),
            Some(3) => {
                return Err(
                    "the GeoTIFF is in a geocentric coordinate system (ModelType 3): metres from \
                     the centre of the earth, not of a plane; reproject it to a projected CRS \
                     first"
                        .into(),
                );
            }
            Some(1) => GeoCrs::Projected(epsg(3072)),
            _ if self.value(2048).is_some() || self.value(2049).is_some() => geographic(),
            _ if self.value(3072).is_some() => GeoCrs::Projected(epsg(3072)),
            _ => GeoCrs::None,
        };
        match crs {
            GeoCrs::Geographic(epsg) => {
                let code = epsg.map_or_else(String::new, |code| format!(" (EPSG:{code})"));
                Err(format!(
                    "the GeoTIFF is in a geographic coordinate system{code}: its units are \
                     degrees, not metres; reproject it to a projected CRS first (for example with \
                     gdalwarp -t_srs and the EPSG code of a UTM zone or the local projected CRS)"
                ))
            }
            GeoCrs::Projected(_) if self.value(9098).is_some_and(|unit| unit != 9001) => {
                let unit = match self.value(9098) {
                    Some(9002) => "feet".to_string(),
                    Some(9003) => "US survey feet".to_string(),
                    Some(other) => format!("GeoKey 9098's unit {other}"),
                    None => String::new(),
                };
                Err(format!(
                    "the GeoTIFF's projected CRS measures in {unit}, not metres; convert the \
                     raster to metres first"
                ))
            }
            _ => Ok(crs),
        }
    }
}

/// The most a raster's two spacings may differ, in proportion, for its cells to be square.
const SQUARE: f64 = 1e-4;

/// The frame of a UTM GeoTIFF in the world: where its samples lie, so that a position in the
/// raster's UTM zone becomes a world position. The world's origin is the centre sample of the
/// raster (or of the window of it that was imported), x is east and z south, as the engine's
/// axes say (Y up, north -z), in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeoFrame {
    /// The WGS 84 / UTM zone of the raster's coordinates.
    pub zone: UtmZone,
    /// The UTM position of the world's origin: easting and northing.
    pub origin: [f64; 2],
    /// The UTM position of sample (0, 0) of the imported window, its north-west corner.
    pub first: [f64; 2],
    /// The distance between two samples, metres, the same along both axes.
    pub spacing_m: f64,
    /// Samples along x of the window.
    pub cols: u32,
    /// Samples along z of the window.
    pub rows: u32,
}

impl GeoFrame {
    /// The EPSG code of the raster's CRS.
    pub fn epsg(&self) -> u16 {
        self.zone.epsg()
    }

    /// The UTM position of sample (`column`, `row`) of the window: easting and northing.
    pub fn sample(&self, column: u32, row: u32) -> [f64; 2] {
        [
            self.first[0] + f64::from(column) * self.spacing_m,
            self.first[1] - f64::from(row) * self.spacing_m,
        ]
    }

    /// The world position `[x, z]` of a UTM position: metres east and south of the origin.
    pub fn to_world(&self, easting: f64, northing: f64) -> [f64; 2] {
        [easting - self.origin[0], self.origin[1] - northing]
    }

    /// The UTM position of a world position `[x, z]`.
    pub fn to_utm(&self, x: f64, z: f64) -> [f64; 2] {
        [self.origin[0] + x, self.origin[1] - z]
    }

    /// The UTM position of WGS 84 longitude and latitude in degrees: the point projected
    /// into the raster's zone (Karney's series, [`WGS84`]). An error for a coordinate
    /// outside its range or not finite.
    pub fn lon_lat_to_utm(&self, lon_deg: f64, lat_deg: f64) -> Result<[f64; 2], UtmError> {
        let (easting, northing) = WGS84.forward(self.zone, lon_deg, lat_deg)?;
        Ok([easting, northing])
    }

    /// The world position `[x, z]` of WGS 84 longitude and latitude in degrees
    /// ([`Self::lon_lat_to_utm`], then into the world).
    pub fn lon_lat_to_world(&self, lon_deg: f64, lat_deg: f64) -> Result<[f64; 2], UtmError> {
        let [easting, northing] = self.lon_lat_to_utm(lon_deg, lat_deg)?;
        Ok(self.to_world(easting, northing))
    }

    /// The window's extent in world coordinates, to the outer edge of its outer samples (half
    /// a spacing beyond them): `[x_min, x_max, z_min, z_max]`.
    pub fn extent(&self) -> [f64; 4] {
        let half = self.spacing_m / 2.0;
        let [x0, z0] = self.to_world(self.first[0], self.first[1]);
        // The last sample lies east and south of the first, so at a larger x and z.
        let [x1, z1] = self.to_world(
            self.first[0] + f64::from(self.cols.saturating_sub(1)) * self.spacing_m,
            self.first[1] - f64::from(self.rows.saturating_sub(1)) * self.spacing_m,
        );
        [
            x0.min(x1) - half,
            x0.max(x1) + half,
            z0.min(z1) - half,
            z0.max(z1) + half,
        ]
    }

    /// Whether a world position `[x, z]` lies over the window.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        let [x_min, x_max, z_min, z_max] = self.extent();
        x >= x_min && x <= x_max && z >= z_min && z <= z_max
    }
}

impl GeoTiff {
    /// The UTM zone of the raster's CRS: WGS 84 / UTM by its EPSG code (32601 to 32660 and
    /// 32701 to 32760), or a user-defined CRS that says it is WGS 84 / UTM (GeographicTypeGeoKey
    /// 4326 and a ProjectionGeoKey of 16001 to 16060 or 16101 to 16160). Any other CRS, none
    /// at all, or one that says less, is an error that names the EPSG code.
    pub fn utm_zone(&self) -> Result<UtmZone, String> {
        let unsupported = |code: u16| {
            format!(
                "the GeoTIFF is in EPSG:{code}, which the geodata importer does not support: it \
                 reads WGS 84 / UTM only (EPSG 32601 to 32660 in the north and 32701 to 32760 \
                 in the south); reproject the raster first (for example gdalwarp -t_srs \
                 EPSG:32631)"
            )
        };
        match self.crs {
            GeoCrs::Projected(Some(code)) => {
                UtmZone::from_epsg(code).ok_or_else(|| unsupported(code))
            }
            GeoCrs::Projected(None) => {
                let zone = match (self.geographic, self.projection) {
                    (Some(4326), Some(method)) => UtmZone::from_method(method),
                    _ => None,
                };
                zone.ok_or_else(|| {
                    format!(
                        "the GeoTIFF's projected CRS is user-defined (ProjectedCSTypeGeoKey \
                         32767): the geodata importer reads such a CRS only as WGS 84 / UTM, \
                         with GeographicTypeGeoKey 4326 and a ProjectionGeoKey of 16001 to \
                         16060 or 16101 to 16160; this one names geographic EPSG {} and \
                         projection EPSG {}. Reproject the raster to an EPSG code first (for \
                         example gdalwarp -t_srs EPSG:32631)",
                        self.geographic.map_or("none".into(), |c| c.to_string()),
                        self.projection.map_or("none".into(), |c| c.to_string()),
                    )
                })
            }
            GeoCrs::Geographic(code) => Err(code.map_or_else(
                || {
                    "the GeoTIFF is in a geographic coordinate system (degrees, not metres): \
                     reproject it to WGS 84 / UTM first (for example gdalwarp -t_srs EPSG:32631)"
                        .to_string()
                },
                unsupported,
            )),
            GeoCrs::None => Err(
                "the GeoTIFF states no coordinate reference system (it has no \
                 GeoKeyDirectoryTag): the geodata importer needs WGS 84 / UTM (EPSG 32601 to \
                 32660 and 32701 to 32760); georeference the raster first (for example \
                 gdal_edit.py -a_srs EPSG:32631)"
                    .into(),
            ),
        }
    }

    /// The frame of the whole raster, its centre sample the world's origin: what
    /// [`Self::frame_of`] makes for all of it.
    pub fn frame(&self) -> Result<GeoFrame, String> {
        let zone = self.utm_zone()?;
        self.frame_of(zone, self.cols, self.rows, 0, 0)
    }

    /// The frame of a window of the raster: `cols` by `rows` samples from sample (`column`,
    /// `row`) on, the centre sample of the window the world's origin. The raster must say
    /// where it lies (ModelTiepointTag), how far apart its samples are (ModelPixelScaleTag)
    /// with square cells, and not place them by a matrix (ModelTransformationTag, not read);
    /// the window must lie inside the raster; both must be odd. An error names what is
    /// missing or wrong.
    pub fn frame_of(
        &self,
        zone: UtmZone,
        cols: u32,
        rows: u32,
        column: u32,
        row: u32,
    ) -> Result<GeoFrame, String> {
        if self.matrix {
            return Err(
                "the GeoTIFF places its raster with a ModelTransformationTag (34264), a 4 x 4 \
                 matrix; the geodata importer reads a ModelTiepointTag (33922) with a \
                 ModelPixelScaleTag (33550) instead. Rewrite the raster's georeference (for \
                 example gdal_translate -a_ullr with its corner coordinates)"
                    .into(),
            );
        }
        let Some(tie) = self.tie else {
            return Err(
                "the GeoTIFF states no ModelTiepointTag (33922): it may say how far apart its \
                 samples are, but not where they lie; the geodata importer needs both (for \
                 example gdal_edit.py -a_ullr with the raster's corner coordinates)"
                    .into(),
            );
        };
        let (Some(sx), Some(sy)) = (self.spacing_m, self.spacing_northing_m) else {
            return Err(
                "the GeoTIFF states no ModelPixelScaleTag (33550) with two spacings: it does \
                 not say how far apart its samples are; the geodata importer needs it (for \
                 example gdal_edit.py -a_ullr with the raster's corner coordinates)"
                    .into(),
            );
        };
        if (sx - sy).abs() > SQUARE * sx {
            return Err(format!(
                "the GeoTIFF's samples are {sx} m apart along x and {sy} m along z \
                 (ModelPixelScaleTag): not square; resample the raster first (for example \
                 gdalwarp -tr {sx} {sx})"
            ));
        }
        if cols % 2 != 1 || rows % 2 != 1 {
            return Err(format!(
                "a window of the raster is {cols} by {rows} samples; both must be odd, so \
                 that its centre is a sample"
            ));
        }
        let last = column.checked_add(cols).zip(row.checked_add(rows));
        if last.is_none_or(|(c, r)| c > self.cols || r > self.rows) {
            return Err(format!(
                "the window of {cols} by {rows} samples from sample ({column}, {row}) does \
                 not fit in the raster's {} by {} samples",
                self.cols, self.rows
            ));
        }
        // PixelIsArea, the default, puts a sample at its pixel's centre; PixelIsPoint at its
        // corner.
        let half = if self.point_samples { 0.0 } else { 0.5 };
        let position = |c: f64, r: f64| {
            [
                tie.easting + (c - tie.column + half) * sx,
                tie.northing - (r - tie.row + half) * sx,
            ]
        };
        let first = position(f64::from(column), f64::from(row));
        let centre = position(
            f64::from(column + (cols - 1) / 2),
            f64::from(row + (rows - 1) / 2),
        );
        Ok(GeoFrame {
            zone,
            origin: centre,
            first,
            spacing_m: sx,
            cols,
            rows,
        })
    }
}
