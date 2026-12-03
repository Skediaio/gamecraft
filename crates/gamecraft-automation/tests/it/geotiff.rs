//! `terrain.import` of a GeoTIFF: every sample format, compression and layout gives the
//! heightmap of the same samples imported from raw; the file's spacing sets the scale; no-data
//! samples, a geographic CRS and a file that is not a plain elevation raster are refused.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
#[path = "../geotiff/fixtures.rs"]
mod fixtures;

use common::{TempDir, host_in};
use fixtures::{Compression, GEOGRAPHIC, PROJECTED, Raster, Sample, Tok, Zlib};
use serde_json::{Value, json};
use std::fs;

/// A host on a new world that may read and write in `dir`.
fn host(dir: &TempDir) -> gamecraft_automation::Host {
    let mut h = host_in(dir);
    ok(&mut h, "file.new", json!({"name": "Map", "seed": 1}));
    h
}

fn run(h: &mut gamecraft_automation::Host, command: &str, params: Value) -> Result<Value, String> {
    let reply = common::execute(h, command, params);
    if reply["ok"] == true {
        Ok(reply["result"].clone())
    } else {
        Err(reply["error"]
            .as_str()
            .unwrap_or("no error text")
            .to_string())
    }
}

fn ok(h: &mut gamecraft_automation::Host, command: &str, params: Value) -> Value {
    run(h, command, params).unwrap_or_else(|e| panic!("{command} should succeed: {e}"))
}

fn ground(h: &mut gamecraft_automation::Host, x: f64, z: f64) -> f64 {
    ok(h, "query.ground_height", json!({"x": x, "z": z}))["height_m"]
        .as_f64()
        .unwrap()
}

/// Writes `bytes` to `name` in `dir` and imports it.
fn import(
    dir: &TempDir,
    h: &mut gamecraft_automation::Host,
    name: &str,
    bytes: &[u8],
    more: Value,
) -> Result<Value, String> {
    fs::write(dir.join(name), bytes).unwrap();
    let mut params = json!({"path": name});
    for (key, value) in more.as_object().unwrap() {
        params[key] = value.clone();
    }
    run(h, "terrain.import", params)
}

/// A raster's values, row-major.
type Values = Vec<f32>;

/// The test's values of a raster: whole numbers that fit 16 bits, different on every sample.
fn values(sample: Sample, cols: usize, rows: usize) -> Values {
    (0..rows)
        .flat_map(|r| (0..cols).map(move |c| raw(sample, c, r)))
        .collect()
}

fn raw(sample: Sample, c: usize, r: usize) -> f32 {
    let n = (c * 131 + r * 7 + (c * r) % 13) % 3000;
    match sample {
        Sample::U16 => n as f32,
        Sample::I16 => n as f32 - 1500.0,
        Sample::F32 => n as f32 * 0.37 - 5.5,
    }
}

/// The same sample in metres, as both imports must give it.
fn metres(sample: Sample, raw: f32) -> f64 {
    match sample {
        Sample::U16 => f64::from(raw) * 0.5 - 10.0,
        Sample::I16 => f64::from(raw) * 0.25 + 3.0,
        Sample::F32 => f64::from(raw),
    }
}

/// `scale_m` and `offset_m` of the raw 16-bit samples, for the GeoTIFF's import.
fn scale(sample: Sample) -> Value {
    match sample {
        Sample::U16 => json!({"scale_m": 0.5, "offset_m": -10.0}),
        Sample::I16 => json!({"scale_m": 0.25, "offset_m": 3.0}),
        Sample::F32 => json!({}),
    }
}

/// The same for the raw file: the 16-bit file takes them too, the text and the floats hold
/// metres.
fn raw_scale(sample: Sample) -> Value {
    match sample {
        Sample::U16 => scale(sample),
        _ => json!({}),
    }
}

/// The content hash of the same samples imported from a raw file (`.u16`, `.f32` or text).
fn raw_content(dir: &TempDir, sample: Sample, cols: usize, rows: usize) -> String {
    let values = values(sample, cols, rows);
    let name = match sample {
        Sample::U16 => "raw.u16",
        Sample::F32 => "raw.f32",
        Sample::I16 => "raw.txt",
    };
    fs::write(dir.join(name), raw_bytes(sample, &values, cols)).unwrap();
    let mut params = json!({"path": name, "cols": cols, "rows": rows});
    for (key, value) in raw_scale(sample).as_object().unwrap() {
        params[key] = value.clone();
    }
    let mut h = host(dir);
    ok(&mut h, "terrain.import", params)["content"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The samples of `values` as the raw format of `sample` holds them.
fn raw_bytes(sample: Sample, values: &[f32], cols: usize) -> Vec<u8> {
    match sample {
        Sample::U16 => values
            .iter()
            .flat_map(|v| (*v as u16).to_le_bytes())
            .collect(),
        Sample::F32 => values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        Sample::I16 => {
            let mut text = String::new();
            for (i, v) in values.iter().enumerate() {
                if i > 0 && i % cols == 0 {
                    text.push('\n');
                } else if i > 0 {
                    text.push(' ');
                }
                text.push_str(&format!("{}", metres(sample, *v)));
            }
            text.push('\n');
            text.into_bytes()
        }
    }
}

/// A layout a raster comes in.
struct Layout {
    name: &'static str,
    /// Tiles of (width, length); strips of `per_strip` rows (`usize::MAX`: all of them).
    tiles: Option<(usize, usize)>,
    per_strip: usize,
    little_endian: bool,
}

fn layouts() -> Vec<Layout> {
    vec![
        Layout {
            name: "one strip",
            tiles: None,
            per_strip: usize::MAX,
            little_endian: true,
        },
        Layout {
            name: "strips of 4 rows",
            tiles: None,
            per_strip: 4,
            little_endian: true,
        },
        Layout {
            name: "strips of 5 rows, big-endian",
            tiles: None,
            per_strip: 5,
            little_endian: false,
        },
        Layout {
            name: "tiles of 16",
            tiles: Some((16, 16)),
            per_strip: 0,
            little_endian: true,
        },
        Layout {
            name: "tiles of 32, big-endian",
            tiles: Some((32, 32)),
            per_strip: 0,
            little_endian: false,
        },
    ]
}

#[test]
fn every_sample_format_compression_and_layout_gives_the_raw_imports_heightmap() {
    let dir = TempDir::new("geotiff");
    let (cols, rows) = (20, 13);
    for sample in [Sample::U16, Sample::I16, Sample::F32] {
        let want = raw_content(&dir, sample, cols, rows);
        let mut h = host(&dir);
        let values = values(sample, cols, rows);
        let (lo, hi) = values
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        for compression in [Compression::None, Compression::Lzw, Compression::Deflate] {
            for zlib in [Zlib::Stored, Zlib::Fixed, Zlib::Dynamic] {
                for Layout {
                    name,
                    tiles,
                    per_strip,
                    little_endian,
                } in layouts()
                {
                    for predictor in [1, 2] {
                        // Each compression with the codings it has; the predictor for integers.
                        let codings = match compression {
                            Compression::None => vec![(Zlib::Stored, 1)],
                            Compression::Lzw => vec![(Zlib::Stored, 1), (Zlib::Stored, 2)],
                            Compression::Deflate => {
                                vec![(Zlib::Stored, 1), (Zlib::Fixed, 2), (Zlib::Dynamic, 2)]
                            }
                        };
                        if !codings.contains(&(zlib, predictor)) {
                            continue;
                        }
                        if sample == Sample::F32 && predictor == 2 {
                            continue;
                        }
                        let mut raster = Raster::new(cols, rows, sample);
                        raster.compression = compression;
                        raster.zlib = zlib;
                        raster.tiles = tiles;
                        raster.rows_per_strip = if per_strip == usize::MAX {
                            rows
                        } else {
                            per_strip
                        };
                        raster.little_endian = little_endian;
                        raster.predictor = predictor;
                        raster.pixel_scale = Some([1.0, 1.0, 0.0]);
                        let bytes = fixtures::write(&raster, &values);
                        let what = format!(
                            "{sample:?} {compression:?} {zlib:?} {name} predictor {predictor}"
                        );
                        let r = import(&dir, &mut h, "dem.tif", &bytes, scale(sample))
                            .unwrap_or_else(|e| panic!("{what}: {e}"));
                        assert_eq!(r["content"], want, "{what}");
                        assert_eq!(r["format"], "geotiff", "{what}");
                        assert_eq!(r["sample_format"], sample.name(), "{what}");
                        assert_eq!(r["compression"], compression.name(), "{what}");
                        assert_eq!(r["min_height_m"], metres(sample, lo), "{what}");
                        assert_eq!(r["max_height_m"], metres(sample, hi), "{what}");
                        assert_eq!(
                            (r["cols"].as_u64(), r["rows"].as_u64()),
                            (Some(20), Some(13))
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_big_lzw_raster_grows_its_codes_and_starts_its_table_again() {
    let dir = TempDir::new("geotiff-lzw");
    let (cols, rows) = (700, 300);
    let mut state = 12345u64;
    let values: Vec<f32> = (0..cols * rows)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 33) % 3000) as f32
        })
        .collect();
    let mut raster = Raster::new(cols, rows, Sample::U16);
    raster.compression = Compression::Lzw;
    raster.rows_per_strip = 37;
    let bytes = fixtures::write(&raster, &values);
    assert!(
        bytes.len() > 300_000,
        "the raster is big enough to fill the table: {}",
        bytes.len()
    );
    let mut h = host(&dir);
    let got = import(&dir, &mut h, "big.tif", &bytes, scale(Sample::U16)).unwrap();
    let mut raw = Vec::new();
    for v in &values {
        raw.extend_from_slice(&(*v as u16).to_le_bytes());
    }
    let want = import(
        &dir,
        &mut h,
        "big.u16",
        &raw,
        json!({"cols": cols, "rows": rows, "scale_m": 0.5, "offset_m": -10.0}),
    )
    .unwrap();
    assert_eq!(got["content"], want["content"]);
}

#[test]
fn deflate_matches_and_dynamic_codes_read() {
    let dir = TempDir::new("geotiff-deflate");
    let mut h = host(&dir);
    // A fixed block with one match that repeats two bytes; the expanded bytes are the samples
    // of a 5 x 2 raster.
    let (stream, data) = fixtures::zlib_fixed(&[
        Tok::Lit(0x12),
        Tok::Lit(0x34),
        Tok::Match {
            length: 18,
            distance: 2,
        },
    ]);
    assert_eq!(data.len(), 20);
    let samples: Vec<f32> = data
        .chunks(2)
        .map(|b| f32::from(u16::from_le_bytes([b[0], b[1]])))
        .collect();
    let mut raster = Raster::new(5, 2, Sample::U16);
    raster.compression = Compression::Deflate;
    raster.coded_chunks = vec![stream];
    let got = import(
        &dir,
        &mut h,
        "match.tif",
        &fixtures::write(&raster, &samples),
        json!({}),
    )
    .unwrap();
    let plain = import(
        &dir,
        &mut h,
        "plain.tif",
        &fixtures::write(&Raster::new(5, 2, Sample::U16), &samples),
        json!({}),
    )
    .unwrap();
    assert_eq!(got["content"], plain["content"]);
    assert_eq!(samples.iter().collect::<Vec<_>>(), vec![&13330.0; 10]);

    // A dynamic block with a long match (two length codes) at a distance with an extra bit.
    let tokens = vec![
        Tok::Lit(1),
        Tok::Lit(2),
        Tok::Lit(3),
        Tok::Lit(4),
        Tok::Lit(5),
        Tok::Match {
            length: 258,
            distance: 5,
        },
        Tok::Match {
            length: 42,
            distance: 5,
        },
        Tok::Lit(9),
    ];
    let (stream, data) = fixtures::zlib_dynamic(&tokens);
    assert_eq!(data.len(), 306);
    let samples: Vec<f32> = data
        .chunks(2)
        .map(|b| f32::from(u16::from_le_bytes([b[0], b[1]])))
        .collect();
    let mut raster = Raster::new(17, 9, Sample::U16);
    raster.compression = Compression::Deflate;
    raster.coded_chunks = vec![stream];
    let got = import(
        &dir,
        &mut h,
        "dynamic.tif",
        &fixtures::write(&raster, &samples),
        json!({}),
    )
    .unwrap();
    let plain = import(
        &dir,
        &mut h,
        "plain.tif",
        &fixtures::write(&Raster::new(17, 9, Sample::U16), &samples),
        json!({}),
    )
    .unwrap();
    assert_eq!(got["content"], plain["content"]);
    assert_eq!(samples[152], 0x0905 as f32);
}

#[test]
fn the_spacing_of_the_file_sets_the_scale_of_the_terrain() {
    let dir = TempDir::new("geotiff-spacing");
    let (cols, rows) = (129, 129);
    let mut raster = Raster::new(cols, rows, Sample::U16);
    raster.pixel_scale = Some([2.0, 2.0, 1.0]);
    raster.geo_keys = fixtures::geo_keys(&PROJECTED);
    let bytes = fixtures::write(&raster, &values(Sample::U16, cols, rows));
    let mut h = host(&dir);
    let r = import(&dir, &mut h, "dem.tif", &bytes, scale(Sample::U16)).unwrap();
    assert_eq!(r["spacing_m"], 2.0);
    assert_eq!(r["cell_m"], 2.0);
    assert_eq!(r["size_m"], 256.0);
    assert_eq!(r["crs"], "projected (EPSG:32631)");
    // The samples lie a node of the field: true scale, 129 samples 2 m apart on 256 m.
    assert_eq!(
        ground(&mut h, -128.0, -128.0),
        metres(Sample::U16, raw(Sample::U16, 0, 0))
    );
    assert_eq!(
        ground(&mut h, 128.0, 128.0),
        metres(Sample::U16, raw(Sample::U16, 128, 128))
    );
    assert_eq!(
        ground(&mut h, 0.0, 0.0),
        metres(Sample::U16, raw(Sample::U16, 64, 64))
    );

    // Values that agree are accepted; one that differs is refused and names both.
    let same = |h: &mut gamecraft_automation::Host, more: Value| {
        import(&dir, h, "dem.tif", &bytes, more).map(|r| (r["cell_m"].clone(), r["size_m"].clone()))
    };
    assert_eq!(
        same(&mut h, json!({"cell_m": 2})).unwrap(),
        (json!(2.0), json!(256.0))
    );
    assert_eq!(
        same(&mut h, json!({"size_m": 256})).unwrap(),
        (json!(2.0), json!(256.0))
    );
    assert_eq!(
        same(&mut h, json!({"cell_m": 2, "size_m": 256})).unwrap(),
        (json!(2.0), json!(256.0))
    );
    let e = import(&dir, &mut h, "dem.tif", &bytes, json!({"cell_m": 5})).unwrap_err();
    assert!(
        e.contains("`cell_m` is 5") && e.contains("2 m apart"),
        "{e}"
    );
    let e = import(&dir, &mut h, "dem.tif", &bytes, json!({"size_m": 512})).unwrap_err();
    assert!(e.contains("`size_m` is 512") && e.contains("256 m"), "{e}");

    // A raster that is not square takes its width; the rows are spread over it.
    let (cols, rows) = (100, 40);
    let mut raster = Raster::new(cols, rows, Sample::U16);
    raster.pixel_scale = Some([0.5, 0.5, 0.0]);
    let bytes = fixtures::write(&raster, &values(Sample::U16, cols, rows));
    let r = import(&dir, &mut h, "wide.tif", &bytes, scale(Sample::U16)).unwrap();
    assert_eq!(
        (r["size_m"].as_f64(), r["cell_m"].as_f64()),
        (Some(49.5), Some(0.5))
    );
    assert_eq!(
        ground(&mut h, -24.75, -24.75),
        metres(Sample::U16, raw(Sample::U16, 0, 0))
    );
    assert_eq!(
        ground(&mut h, 24.75, 24.75),
        metres(Sample::U16, raw(Sample::U16, 99, 39))
    );
    assert_eq!(
        ground(&mut h, -24.75, 24.75),
        metres(Sample::U16, raw(Sample::U16, 0, 39))
    );

    // A spacing outside the range of `cell_m`, or a raster too wide for a terrain: refused.
    let mut raster = Raster::new(100, 100, Sample::U16);
    raster.pixel_scale = Some([90.0, 90.0, 0.0]);
    let bytes = fixtures::write(&raster, &values(Sample::U16, 100, 100));
    let e = import(&dir, &mut h, "coarse.tif", &bytes, json!({})).unwrap_err();
    assert!(e.contains("90 m apart") && e.contains("0.25 to 64"), "{e}");
    let e = import(&dir, &mut h, "coarse.tif", &bytes, json!({"cell_m": 30})).unwrap_err();
    assert!(
        e.contains("`cell_m` is 30") && e.contains("90 m apart"),
        "{e}"
    );
    let mut raster = Raster::new(2049, 100, Sample::U16);
    raster.pixel_scale = Some([30.0, 30.0, 0.0]);
    let bytes = fixtures::write(&raster, &values(Sample::U16, 2049, 100));
    let e = import(&dir, &mut h, "far.tif", &bytes, json!({})).unwrap_err();
    assert!(e.contains("61440 m") && e.contains("16384"), "{e}");

    // Without a spacing the terrain keeps its size and cell, as for the raw formats.
    let bytes = fixtures::write(
        &Raster::new(129, 129, Sample::U16),
        &values(Sample::U16, 129, 129),
    );
    let r = import(
        &dir,
        &mut h,
        "plain.tif",
        &bytes,
        json!({"scale_m": 0.5, "offset_m": -10.0, "size_m": 1024}),
    )
    .unwrap();
    assert_eq!(r["spacing_m"], Value::Null);
    assert_eq!(
        (r["size_m"].as_f64(), r["cell_m"].as_f64()),
        (Some(1024.0), Some(0.5))
    );
    assert_eq!(
        ground(&mut h, -512.0, -512.0),
        metres(Sample::U16, raw(Sample::U16, 0, 0))
    );
    assert_eq!(
        ground(&mut h, 512.0, 512.0),
        metres(Sample::U16, raw(Sample::U16, 128, 128))
    );
    let r = import(
        &dir,
        &mut h,
        "plain.tif",
        &bytes,
        json!({"scale_m": 0.5, "offset_m": -10.0}),
    )
    .unwrap();
    assert_eq!(
        (r["size_m"].as_f64(), r["cell_m"].as_f64()),
        (Some(1024.0), Some(0.5))
    );
}

#[test]
fn a_geographic_crs_is_refused_with_a_sentence_that_says_to_reproject() {
    let dir = TempDir::new("geotiff-crs");
    let mut raster = Raster::new(8, 8, Sample::F32);
    raster.pixel_scale = Some([0.008333333333333333, 0.008333333333333333, 0.0]);
    raster.geo_keys = fixtures::geo_keys(&GEOGRAPHIC);
    let bytes = fixtures::write(&raster, &values(Sample::F32, 8, 8));
    let mut h = host(&dir);
    let e = import(&dir, &mut h, "degrees.tif", &bytes, json!({})).unwrap_err();
    assert!(
        e.contains("geographic")
            && e.contains("degrees")
            && e.contains("reproject")
            && e.contains("4326"),
        "{e}"
    );
    // Only a geographic key says it, the model type is left out.
    raster.geo_keys = fixtures::geo_keys(&[(2048, 4326)]);
    let e = import(
        &dir,
        &mut h,
        "degrees.tif",
        &fixtures::write(&raster, &values(Sample::F32, 8, 8)),
        json!({}),
    )
    .unwrap_err();
    assert!(e.contains("geographic"), "{e}");
    // A plain raster's spacing from here on: two metres (16 m wide).
    raster.pixel_scale = Some([2.0, 2.0, 0.0]);
    // Geocentric is refused too.
    raster.geo_keys = fixtures::geo_keys(&[(1024, 3)]);
    let e = import(
        &dir,
        &mut h,
        "geocentric.tif",
        &fixtures::write(&raster, &values(Sample::F32, 8, 8)),
        json!({}),
    )
    .unwrap_err();
    assert!(e.contains("geocentric"), "{e}");
    // A projected CRS in feet is refused: units are not assumed.
    raster.geo_keys = fixtures::geo_keys(&[(1024, 1), (3072, 32767), (9098, 9002)]);
    let e = import(
        &dir,
        &mut h,
        "feet.tif",
        &fixtures::write(&raster, &values(Sample::F32, 8, 8)),
        json!({}),
    )
    .unwrap_err();
    assert!(e.contains("feet"), "{e}");

    // No keys at all is a plain raster of heights, as the raw formats are.
    raster.geo_keys = Vec::new();
    let r = import(
        &dir,
        &mut h,
        "plain.tif",
        &fixtures::write(&raster, &values(Sample::F32, 8, 8)),
        json!({}),
    )
    .unwrap();
    assert_eq!(r["crs"], "none");
    // A user-defined projected CRS in metres.
    raster.geo_keys = fixtures::geo_keys(&[(1024, 1), (3072, 32767), (9098, 9001)]);
    let r = import(
        &dir,
        &mut h,
        "metres.tif",
        &fixtures::write(&raster, &values(Sample::F32, 8, 8)),
        json!({}),
    )
    .unwrap();
    assert_eq!(r["crs"], "projected");
}

#[test]
fn no_data_samples_are_refused_and_name_the_place() {
    let dir = TempDir::new("geotiff-nodata");
    let (cols, rows) = (6, 4);
    let mut v = values(Sample::I16, cols, rows);
    v[3 * cols + 5] = -9999.0;
    v[cols + 2] = -9999.0;
    let mut raster = Raster::new(cols, rows, Sample::I16);
    raster.nodata = Some("-9999".into());
    raster.compression = Compression::Lzw;
    let bytes = fixtures::write(&raster, &v);
    let mut h = host(&dir);
    let before = import(
        &dir,
        &mut h,
        "good.tif",
        &fixtures::write(
            &Raster::new(cols, rows, Sample::I16),
            &values(Sample::I16, cols, rows),
        ),
        scale(Sample::I16),
    )
    .unwrap();
    let e = import(&dir, &mut h, "gaps.tif", &bytes, scale(Sample::I16)).unwrap_err();
    assert!(
        e.contains("no-data")
            && e.contains("-9999")
            && e.contains("2 samples")
            && e.contains("column 3, row 2")
            && e.contains("fill"),
        "{e}"
    );
    // The last good import stays.
    let r = import(
        &dir,
        &mut h,
        "good.tif",
        &fixtures::write(
            &Raster::new(cols, rows, Sample::I16),
            &values(Sample::I16, cols, rows),
        ),
        scale(Sample::I16),
    )
    .unwrap();
    assert_eq!(r["content"], before["content"]);

    // A no-data value nothing holds is fine: the tag only matters where a sample holds it.
    fs::write(dir.join("tagged.tif"), {
        let mut raster = Raster::new(cols, rows, Sample::I16);
        raster.nodata = Some("-9999".into());
        fixtures::write(&raster, &values(Sample::I16, cols, rows))
    })
    .unwrap();
    let r = import(
        &dir,
        &mut h,
        "tagged.tif",
        &fs::read(dir.join("tagged.tif")).unwrap(),
        scale(Sample::I16),
    )
    .unwrap();
    assert_eq!(r["content"], before["content"]);

    // Floats: NaN named as no-data, and refused as not finite when nothing names it.
    let mut v = values(Sample::F32, cols, rows);
    v[0] = f32::NAN;
    let mut raster = Raster::new(cols, rows, Sample::F32);
    raster.nodata = Some("nan".into());
    let e = import(
        &dir,
        &mut h,
        "nan.tif",
        &fixtures::write(&raster, &v),
        json!({}),
    )
    .unwrap_err();
    assert!(
        e.contains("no-data") && e.contains("1 sample") && e.contains("column 1, row 1"),
        "{e}"
    );
    raster.nodata = None;
    let e = import(
        &dir,
        &mut h,
        "nan.tif",
        &fixtures::write(&raster, &v),
        json!({}),
    )
    .unwrap_err();
    assert!(e.contains("column 1, row 1") && e.contains("finite"), "{e}");
    v[0] = f32::INFINITY;
    let e = import(
        &dir,
        &mut h,
        "inf.tif",
        &fixtures::write(&raster, &v),
        json!({}),
    )
    .unwrap_err();
    assert!(e.contains("column 1, row 1") && e.contains("finite"), "{e}");
    // An unsigned no-data value at the top of the range.
    let mut v = values(Sample::U16, cols, rows);
    v[cols * rows - 1] = 65535.0;
    let mut raster = Raster::new(cols, rows, Sample::U16);
    raster.nodata = Some("65535".into());
    let e = import(
        &dir,
        &mut h,
        "top.tif",
        &fixtures::write(&raster, &v),
        json!({}),
    )
    .unwrap_err();
    assert!(e.contains("65535") && e.contains("column 6, row 4"), "{e}");
}

#[test]
fn a_file_that_is_not_a_plain_elevation_raster_is_refused() {
    let dir = TempDir::new("geotiff-bad");
    let mut h = host(&dir);
    let good = values(Sample::U16, 6, 4);
    let base = Raster::new(6, 4, Sample::U16);
    let mut bad = |name: &str, bytes: Vec<u8>, more: Value, needles: &[&str]| {
        let e = import(&dir, &mut h, name, &bytes, more)
            .err()
            .unwrap_or_else(|| panic!("{name} should be refused"));
        for needle in needles {
            assert!(e.contains(needle), "{name}: {needle} not in: {e}");
        }
    };
    // Not a TIFF at all, and a BigTIFF.
    bad(
        "pgm.tif",
        b"P5\n6 4\n255\n...........".to_vec(),
        json!({}),
        &["TIFF"],
    );
    bad(
        "big.tif",
        b"II+\x00\x08\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00\x00".to_vec(),
        json!({}),
        &["BigTIFF"],
    );
    bad("short.tif", b"II*\x00".to_vec(), json!({}), &["cut short"]);
    bad(
        "noimage.tif",
        b"II*\x00\x08\x00\x00\x00\x00\x00\x00\x00".to_vec(),
        json!({}),
        &["no image"],
    );
    // Other shapes of raster.
    let mut raster = base.clone();
    raster.bits = Some(8);
    raster.omit = vec![339];
    bad(
        "eight.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["8-bit"],
    );
    let mut raster = base.clone();
    raster.bits = Some(32);
    raster.sample_format = Some(2);
    bad(
        "int32.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["32-bit signed"],
    );
    let mut raster = base.clone();
    raster.bits = Some(16);
    raster.sample_format = Some(3);
    bad(
        "half.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["16-bit float"],
    );
    let mut raster = base.clone();
    raster.sample_format_tag = false;
    raster.sample = Sample::F32;
    bad(
        "default.tif",
        fixtures::write(&raster, &values(Sample::F32, 6, 4)),
        json!({}),
        &["32-bit unsigned"],
    );
    let mut raster = base.clone();
    raster.samples_per_pixel = 3;
    bad(
        "bands.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["3 band"],
    );
    let mut raster = base.clone();
    raster.compression_code = Some(7);
    bad(
        "jpeg.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["JPEG", "compression"],
    );
    raster.compression_code = Some(32773);
    bad(
        "packbits.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["PackBits"],
    );
    let mut raster = base.clone();
    raster.predictor = 3;
    bad(
        "predictor.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["predictor"],
    );
    let mut raster = base.clone();
    raster.photometric = 0;
    bad(
        "white.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["min-is-white"],
    );
    let mut raster = base.clone();
    raster.photometric = 2;
    bad(
        "rgb.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["PhotometricInterpretation"],
    );
    let mut raster = base.clone();
    raster.omit = vec![279];
    bad(
        "nocounts.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["byte counts"],
    );
    let mut raster = base.clone();
    raster.tiles = Some((16, 16));
    raster.omit = vec![323];
    bad(
        "notiled.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["TileLength"],
    );
    let wide = Raster::new(3000, 4, Sample::U16);
    bad(
        "wide.tif",
        fixtures::write(&wide, &values(Sample::U16, 3000, 4)),
        json!({}),
        &["3000", "2049"],
    );
    // Corrupt data: cut short, a wrong checksum, nonsense codes.
    let mut lzw = base.clone();
    lzw.compression = Compression::Lzw;
    let bytes = fixtures::write(&lzw, &good);
    bad(
        "cut.tif",
        bytes[..bytes.len() - 2].to_vec(),
        json!({}),
        &["LZW"],
    );
    let mut deflate = base.clone();
    deflate.compression = Compression::Deflate;
    let mut bytes = fixtures::write(&deflate, &good);
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    bad("checksum.tif", bytes, json!({}), &["Deflate", "corrupt"]);
    let mut raster = base.clone();
    raster.compression = Compression::Deflate;
    raster.coded_chunks = vec![vec![0x78, 0x01, 0x07, 0, 0, 0, 0]];
    bad(
        "btype.tif",
        fixtures::write(&raster, &good),
        json!({}),
        &["Deflate"],
    );
    // The old Deflate code 32946 is Deflate too.
    let mut raster = base.clone();
    raster.compression = Compression::Deflate;
    raster.compression_code = Some(32946);
    raster.zlib = Zlib::Dynamic;
    let r = import(
        &dir,
        &mut h,
        "old.tif",
        &fixtures::write(&raster, &good),
        json!({}),
    )
    .unwrap();
    assert_eq!(r["compression"], "deflate");
    // Parameters: a `format` that is no GeoTIFF's name, a PGM named .tif, `scale_m` on floats.
    fs::write(dir.join("pgm.tif"), b"P5\n#c\n6 4\n65535\n").unwrap();
    let e = import(
        &dir,
        &mut h,
        "pgm.tif",
        b"P5 6 4 65535\n",
        json!({"format": "geotiff"}),
    )
    .unwrap_err();
    assert!(e.contains("TIFF"), "{e}");
    let e = import(
        &dir,
        &mut h,
        "pgm.tif",
        b"P5 6 4 65535\n",
        json!({"format": "tiff"}),
    )
    .unwrap_err();
    assert!(e.contains("geotiff"), "{e}");
    let floats = fixtures::write(&Raster::new(6, 4, Sample::F32), &values(Sample::F32, 6, 4));
    let e = import(&dir, &mut h, "floats.tif", &floats, json!({"scale_m": 2.0})).unwrap_err();
    assert!(e.contains("`scale_m`") && e.contains("f32"), "{e}");
    // `.tiff` and an explicit `format` read the same file, and `cols` is not needed.
    let r = import(
        &dir,
        &mut h,
        "plain.tiff",
        &fixtures::write(&base, &good),
        json!({"scale_m": 0.5}),
    )
    .unwrap();
    assert_eq!(r["cols"], 6);
    let r = import(
        &dir,
        &mut h,
        "plain.bin",
        &fixtures::write(&base, &good),
        json!({"format": "geotiff", "scale_m": 0.5, "size_m": 8}),
    )
    .unwrap();
    assert_eq!(r["cols"], 6);
    assert_eq!(
        ground(&mut h, -4.0, -4.0),
        f64::from(raw(Sample::U16, 0, 0)) * 0.5
    );
    assert_eq!(
        ground(&mut h, 4.0, 4.0),
        f64::from(raw(Sample::U16, 5, 3)) * 0.5
    );
}

#[test]
fn the_spec_names_the_format() {
    let dir = TempDir::new("geotiff-spec");
    let h = host(&dir);
    let spec = h
        .command_docs()
        .into_iter()
        .find(|d| d.id == "terrain.import")
        .expect("the command is listed");
    let format = spec
        .params
        .iter()
        .find(|p| p.name == "format")
        .expect("the format parameter");
    let allowed = &format.allowed;
    assert!(allowed.iter().any(|a| a == "geotiff"), "{allowed:?}");
    assert!(format.doc.contains("geotiff"));
    let path = spec.params.iter().find(|p| p.name == "path").unwrap();
    assert!(path.doc.contains(".tif"), "{}", path.doc);
}
