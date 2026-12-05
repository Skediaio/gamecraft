//! A small GeoTIFF of float heights for the tests: one strip, uncompressed, little-endian,
//! with its pixel scale, its tie point and the GeoKeys of a projected CRS.

use std::path::Path;

/// A tag: its id, its TIFF type, its count and its value (at most four bytes, inline) or the
/// offset of its values.
fn tag(out: &mut Vec<u8>, id: u16, kind: u16, count: u32, value: &[u8]) {
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    assert!(value.len() <= 4, "a tag's inline value is four bytes");
    out.extend_from_slice(value);
    out.resize(out.len() + 4 - value.len(), 0);
}

/// Writes `cols` by `rows` float samples of `height(column, row)`, `spacing_m` apart, the
/// centre of the first pixel at `tie` (`[i, j, k, x, y, z]`: pixel (i, j) at (x, y)), in WGS
/// 84 / UTM `epsg`.
pub fn write_dem(
    path: &Path,
    cols: u32,
    rows: u32,
    spacing_m: f64,
    epsg: u16,
    tie: [f64; 6],
    height: impl Fn(u32, u32) -> f32,
) {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    let samples = cols as usize * rows as usize * 4;
    let ifd_at = 8 + samples as u32;
    out.extend_from_slice(&ifd_at.to_le_bytes());
    for r in 0..rows {
        for c in 0..cols {
            out.extend_from_slice(&height(c, r).to_le_bytes());
        }
    }
    assert_eq!(out.len(), ifd_at as usize);
    const LONG: u16 = 4;
    const SHORT: u16 = 3;
    const DOUBLE: u16 = 12;
    let count: u16 = 14;
    let scale_at = ifd_at + 2 + 12 * u32::from(count) + 4;
    let tie_at = scale_at + 24;
    let keys_at = tie_at + 48;
    // The directory: ModelTypeProjected and the EPSG code of the projected CRS.
    let keys: Vec<u16> = vec![1, 1, 0, 2, 1024, 0, 1, 1, 3072, 0, 1, epsg];
    out.extend_from_slice(&count.to_le_bytes());
    tag(&mut out, 256, LONG, 1, &cols.to_le_bytes());
    tag(&mut out, 257, LONG, 1, &rows.to_le_bytes());
    tag(&mut out, 258, SHORT, 1, &32u16.to_le_bytes());
    tag(&mut out, 259, SHORT, 1, &1u16.to_le_bytes());
    tag(&mut out, 262, SHORT, 1, &1u16.to_le_bytes());
    tag(&mut out, 273, LONG, 1, &8u32.to_le_bytes());
    tag(&mut out, 277, SHORT, 1, &1u16.to_le_bytes());
    tag(&mut out, 278, LONG, 1, &rows.to_le_bytes());
    tag(&mut out, 279, LONG, 1, &(samples as u32).to_le_bytes());
    tag(&mut out, 284, SHORT, 1, &1u16.to_le_bytes());
    tag(&mut out, 339, SHORT, 1, &3u16.to_le_bytes());
    tag(&mut out, 33550, DOUBLE, 3, &scale_at.to_le_bytes());
    tag(&mut out, 33922, DOUBLE, 6, &tie_at.to_le_bytes());
    tag(
        &mut out,
        34735,
        SHORT,
        keys.len() as u32,
        &keys_at.to_le_bytes(),
    );
    out.extend_from_slice(&0u32.to_le_bytes());
    for value in [spacing_m, spacing_m, 0.0] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for value in tie {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for value in keys {
        out.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}
