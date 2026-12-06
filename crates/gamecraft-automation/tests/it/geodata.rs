//! `geodata.import`: a digital elevation model (a projected GeoTIFF in WGS 84 / UTM) and a
//! hand-written OpenStreetMap extract to a new project of cells, with records of both
//! sources beside the licences the user gives; `geodata.to_world` projects longitude and
//! latitude into that world. Bad input (a geographic CRS, an unsupported EPSG code, a raster
//! without a tie point, a truncated extract, a coordinate that is not a number, a PBF file,
//! a folder that is not empty, a missing licence) is an error that names the file and the
//! place, never a panic.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use crate::fixtures;

use common::{TempDir, host_in};
use fixtures::{DOUBLE, Raster, Sample, geo_keys};
use gamecraft_math::utm::{UtmZone, WGS84};
use gamecraft_project::geodata::provenance::GeoSource;
use gamecraft_project::geotiff::GeoFrame;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

/// The UTM easting and northing of 3 degrees east, 45 degrees north, by the engine's own
/// projection: the origin of the DEM below. Everything else is placed in metres from there.
fn origin() -> [f64; 2] {
    WGS84
        .forward(UtmZone::new(31, false).unwrap(), 3.0, 45.0)
        .map(|(e, n)| [e, n])
        .unwrap()
}

/// The world's `[x, z]` of a WGS 84 point, by the engine's own projection.
fn world_of(lon: f64, lat: f64) -> [f64; 2] {
    let frame = GeoFrame {
        zone: UtmZone::new(31, false).unwrap(),
        origin: origin(),
        first: [0.0, 0.0],
        spacing_m: 10.0,
        cols: 10,
        rows: 10,
    };
    frame.lon_lat_to_world(lon, lat).unwrap()
}

/// A GeoTIFF of `cols` by `cols` samples of 10 m, heights rising 2 m per sample towards the
/// east, in WGS 84 / UTM `epsg` (32631 by default), its centre sample at the origin, with
/// its tie point when `tie` is set, PixelIsArea (the sample at the pixel's centre).
fn dem(tie: bool, epsg: u16, cols: usize) -> Vec<u8> {
    let mut raster = Raster::new(cols, cols, Sample::F32);
    raster.pixel_scale = Some([10.0, 10.0, 0.0]);
    raster.geo_keys = geo_keys(&[(1024, 1), (3072, epsg)]);
    let half = (cols as f64 - 1.0) / 2.0;
    let origin = origin();
    if tie {
        raster.extra.push((
            33922,
            DOUBLE,
            doubles(&[
                0.0,
                0.0,
                0.0,
                origin[0] - (half + 0.5) * 10.0,
                origin[1] + (half + 0.5) * 10.0,
                0.0,
            ]),
        ));
    }
    let values: Vec<f32> = (0..cols * cols)
        .map(|i| (10.0 + 2.0 * (i % cols) as f64) as f32)
        .collect();
    fixtures::write(&raster, &values)
}

fn doubles(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The extract: a road 40 m east along the origin's latitude, a building of 10 m by 10 m of
/// two levels south-east of it, a lake north-east (at 45 degrees north a 0.0001 of a degree
/// of latitude is 11 m and of longitude 7.9 m), a way with a node the file does not hold
/// and a road far outside the map.
const OSM: &str = "<?xml version='1.0' encoding='UTF-8'?>
<osm version=\"0.6\" generator=\"test\">
  <bounds minlat=\"44.999\" minlon=\"2.999\" maxlat=\"45.001\" maxlon=\"3.001\"/>
  <node id=\"1\" lat=\"45.0\" lon=\"3.0\"/>
  <node id=\"2\" lat=\"45.0\" lon=\"3.000254\"/>
  <node id=\"3\" lat=\"45.0\" lon=\"3.000508\"/>
  <way id=\"100\"><nd ref=\"1\"/><nd ref=\"2\"/><nd ref=\"3\"/><tag k=\"highway\" v=\"secondary\"/></way>
  <node id=\"10\" lat=\"44.999865\" lon=\"3.00019\"/>
  <node id=\"11\" lat=\"44.999865\" lon=\"3.000318\"/>
  <node id=\"12\" lat=\"44.999955\" lon=\"3.000318\"/>
  <node id=\"13\" lat=\"44.999955\" lon=\"3.00019\"/>
  <way id=\"101\"><nd ref=\"10\"/><nd ref=\"11\"/><nd ref=\"12\"/><nd ref=\"13\"/><nd ref=\"10\"/><tag k=\"building\" v=\"yes\"/><tag k=\"building:levels\" v=\"2\"/></way>
  <node id=\"20\" lat=\"45.000135\" lon=\"3.000382\"/>
  <node id=\"21\" lat=\"45.000135\" lon=\"3.000508\"/>
  <node id=\"22\" lat=\"45.000045\" lon=\"3.000508\"/>
  <node id=\"23\" lat=\"45.000045\" lon=\"3.000382\"/>
  <way id=\"102\"><nd ref=\"20\"/><nd ref=\"21\"/><nd ref=\"22\"/><nd ref=\"23\"/><nd ref=\"20\"/><tag k=\"natural\" v=\"water\"/><tag k=\"name\" v=\"Mill Pond\"/></way>
  <way id=\"103\"><nd ref=\"1\"/><nd ref=\"99\"/><nd ref=\"3\"/><tag k=\"highway\" v=\"track\"/></way>
  <node id=\"30\" lat=\"46.0\" lon=\"3.0\"/>
  <node id=\"31\" lat=\"46.0\" lon=\"3.001\"/>
  <way id=\"104\"><nd ref=\"30\"/><nd ref=\"31\"/><tag k=\"highway\" v=\"residential\"/></way>
  <way id=\"105\"><nd ref=\"1\"/><nd ref=\"2\"/><tag k=\"landuse\" v=\"grass\"/></way>
</osm>
";

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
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

fn write_sources(dir: &TempDir) {
    fs::write(dir.join("hill.tif"), dem(true, 32631, 9)).unwrap();
    fs::write(dir.join("hill.osm"), OSM).unwrap();
}

fn licences() -> (Value, Value) {
    (
        json!({"license": "CC-BY-4.0", "author": "The survey", "source_url": "https://example.org/hill", "title": "Hill"}),
        json!({"license": "ODbL-1.0", "author": "OpenStreetMap contributors", "source_url": "https://www.openstreetmap.org/copyright", "title": "Hill extract"}),
    )
}

/// The parameters of an import of the two sources into `dir/hill`.
fn params() -> Value {
    let (dem_license, osm_license) = licences();
    json!({
        "dem": "hill.tif",
        "osm": "hill.osm",
        "path": "hill",
        "id": "hill",
        "name": "Hill",
        "cell_size_m": 64,
        "dem_license": dem_license,
        "osm_license": osm_license,
    })
}

fn ground(h: &mut gamecraft_automation::Host, x: f64, z: f64) -> f64 {
    ok(h, "query.ground_height", json!({"x": x, "z": z}))["height_m"]
        .as_f64()
        .unwrap()
}

fn one(h: &mut gamecraft_automation::Host, component: &str) -> Value {
    let found = ok(h, "entity.find", json!({"component": component}));
    assert_eq!(found["total"], 1, "{component}: {found}");
    ok(
        h,
        "entity.get",
        json!({"id": found["entities"][0]["id"].clone()}),
    )
}

/// The component of `kind` of an `entity.get` answer.
fn component(entity: &Value, kind: &str) -> Value {
    entity["components"]
        .as_array()
        .and_then(|list| list.iter().find(|c| c["type"] == kind))
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} component: {entity}"))
}

#[test]
fn a_dem_and_an_extract_become_a_project_with_the_ground_roads_buildings_and_water() {
    let dir = TempDir::new("geodata-import");
    write_sources(&dir);
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Before", "seed": 1}));
    let answer = ok(&mut h, "geodata.import", params());

    // The frame: zone 31 N, the DEM's centre sample the origin, 80 m across.
    assert_eq!(answer["frame"]["epsg"], 32631);
    assert_eq!(answer["frame"]["zone"], "31N");
    let origin = origin();
    assert!(near(
        answer["frame"]["origin_easting_m"].as_f64().unwrap(),
        origin[0],
        1e-6
    ));
    assert!(near(
        answer["frame"]["origin_northing_m"].as_f64().unwrap(),
        origin[1],
        1e-6
    ));
    assert_eq!(answer["frame"]["window_m"], 80.0);
    assert_eq!(
        answer["frame"]["extent_m"],
        json!([-40.0, 40.0, -40.0, 40.0])
    );
    assert_eq!(answer["dem"]["sample_format"], "f32");
    assert_eq!(answer["dem"]["raster_type"], "area");
    assert_eq!(answer["dem"]["min_height_m"], 10.0);
    assert_eq!(answer["dem"]["max_height_m"], 26.0);
    assert_eq!(answer["osm"]["nodes"], 13);
    assert_eq!(answer["osm"]["ways"], 6);
    assert_eq!(answer["osm"]["dropped"]["ways_unusable"], 1);
    assert_eq!(
        answer["counts"],
        json!({"roads": 1, "buildings": 1, "water": 1, "entities": 3})
    );
    assert_eq!(answer["other_counts"]["roads_outside_frame"], 1);
    assert_eq!(answer["other_counts"]["buildings_as_prisms"], 1);
    assert_eq!(answer["other_counts"]["buildings_as_boxes"], Value::Null);
    assert_eq!(answer["skipped"], json!({"landuse": 1}));
    assert_eq!(answer["warnings"], json!([]));
    assert_eq!(answer["id"], "hill");
    assert_eq!(answer["cell_size_m"], 64.0);
    assert_eq!(answer["path"], dir.join("hill").display().to_string());

    // The terrain is the DEM: 18 m at the origin, 26 m 40 m east, a road that follows it.
    assert!(near(ground(&mut h, 0.0, 0.0), 18.0, 1e-6));
    assert!(near(ground(&mut h, 40.0, 0.0), 26.0, 1e-3));
    assert!(near(ground(&mut h, -40.0, 13.0), 10.0, 1e-3));

    // The road: from the origin 40 m east, 9.5 m wide, lying on the ground.
    let road = one(&mut h, "road");
    assert_eq!(road["layer"], "roads");
    let position: Vec<f64> = serde_json::from_value(road["position"].clone()).unwrap();
    let road_data = component(&road, "road");
    let points: Vec<[f64; 2]> = serde_json::from_value(road_data["points"].clone()).unwrap();
    assert!(points.len() == 3, "{points:?}");
    let expected_end = world_of(3.000508, 45.0);
    assert!(
        near(points[2][0], expected_end[0], 0.05) && near(points[2][1], expected_end[1], 0.05),
        "{points:?} vs {expected_end:?}"
    );
    assert!(near(position[1], 18.0, 1e-3), "{position:?}");
    assert_eq!(road_data["width_m"], 9.5);
    assert_eq!(road_data["tier"], 0);

    // The building: a prism over its own square outline, 10 m by 10 m and 6 m high (two
    // levels), standing on the lowest ground under its outline, in the layer `buildings`.
    let building = one(&mut h, "shape");
    assert_eq!(building["layer"], "buildings");
    let position: Vec<f64> = serde_json::from_value(building["position"].clone()).unwrap();
    let shape = component(&building, "shape");
    assert_eq!(shape["kind"], "prism", "{shape}");
    assert_eq!(shape["height_m"], 6.0);
    assert!(
        shape.get("holes").is_none(),
        "no holes are written: {shape}"
    );
    let outline: Vec<[f64; 2]> = serde_json::from_value(shape["outline"].clone()).unwrap();
    assert_eq!(outline.len(), 4, "{outline:?}");
    let (mut lo, mut hi) = (outline[0], outline[0]);
    for p in &outline {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    assert!(
        near(hi[0] - lo[0], 10.0, 0.3) && near(hi[1] - lo[1], 10.0, 0.3),
        "{outline:?}"
    );
    let centre = world_of(3.000254, 44.99991);
    assert!(
        near(position[0] + (lo[0] + hi[0]) / 2.0, centre[0], 0.3)
            && near(position[2] + (lo[1] + hi[1]) / 2.0, centre[1], 0.3),
        "{position:?} {outline:?} vs {centre:?}"
    );
    assert!(
        near(position[1], 21.0, 0.2),
        "the western points are at x = 15 m, ground 21 m: {position:?}"
    );
    // The ground under the box's centre is a metre higher: the slope is 2 m per 10 m, and
    // the box is 10 m wide.
    let under = ground(&mut h, position[0], position[2]);
    assert!(
        near(under - position[1], 1.0, 0.3),
        "ground {under} under {position:?}"
    );

    // The lake: a flat surface at the median height of its shore, in the layer `water`.
    let lake = one(&mut h, "water");
    assert_eq!(lake["layer"], "water");
    let position: Vec<f64> = serde_json::from_value(lake["position"].clone()).unwrap();
    assert!(
        near(position[1], 25.0, 0.2),
        "the shore's median over x = 30 to 40 m: {position:?}"
    );
    assert_eq!(lake["name"], "Mill Pond", "the `name` tag names the entity");
    let outline: Vec<[f64; 2]> =
        serde_json::from_value(component(&lake, "water")["outline"].clone()).unwrap();
    assert_eq!(outline.len(), 4, "{outline:?}");
    assert!(near(ground(&mut h, 35.0, -10.0) - position[1], 0.0, 0.2));

    // Longitude and latitude into the world.
    let placed = ok(
        &mut h,
        "geodata.to_world",
        json!({"points": [[3.0, 45.0], [3.000254, 45.0]]}),
    );
    assert_eq!(placed["epsg"], 32631);
    let a: Vec<f64> = serde_json::from_value(placed["points"][0].clone()).unwrap();
    let b: Vec<f64> = serde_json::from_value(placed["points"][1].clone()).unwrap();
    assert!(near(a[0], 0.0, 0.01) && near(a[1], 0.0, 0.01));
    assert!(near(b[0], 20.0, 0.05), "{b:?}");

    // The records: both sources with their licences, and the credits name them.
    // The records: both sources with their licences. The credits write the DEM's line (CC BY,
    // one of the licences the engine knows) and list the extract with its author and source
    // among the licences a game shows as each asks (ODbL is not one of the three).
    let credits = ok(&mut h, "asset.credits", json!({}));
    let text = credits["text"].as_str().unwrap();
    assert!(
        text.contains("The survey") && text.contains("Hill"),
        "{text}"
    );
    let entry = |list: &str, path: &str| -> Value {
        credits[list]
            .as_array()
            .and_then(|list| list.iter().find(|a| a["path"] == path))
            .cloned()
            .unwrap_or_else(|| panic!("no {path} in {credits}"))
    };
    assert_eq!(entry("assets", "geodata/dem.json")["license"], "CC-BY-4.0");
    let osm = entry("other", "geodata/osm.json");
    assert_eq!(osm["license"], "ODbL-1.0");
    assert_eq!(osm["author"], "OpenStreetMap contributors");
    assert_eq!(osm["source_url"], "https://www.openstreetmap.org/copyright");
    let dem_text = fs::read_to_string(dir.join("hill/assets/geodata/dem.json")).unwrap();
    let dem_record = GeoSource::parse(&dem_text, "dem.json").unwrap();
    assert_eq!(dem_record.frame.unwrap().epsg, 32631);
    assert_eq!(dem_record.details["window"]["cols"], 9);
    let osm_text = fs::read_to_string(dir.join("hill/assets/geodata/osm.json")).unwrap();
    let osm_record = GeoSource::parse(&osm_text, "osm.json").unwrap();
    assert_eq!(osm_record.details["nodes"], 13);
    assert!(
        fs::read_to_string(dir.join("hill/assets/geodata/osm.json.license.json"))
            .unwrap()
            .contains("ODbL-1.0")
    );
    assert!(
        fs::read_to_string(dir.join("hill/assets/geodata/dem.json.license.json"))
            .unwrap()
            .contains("CC-BY-4.0")
    );

    // The project is open, in cells, and opens again with the same ground and entities.
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["default_layer"], "main");
    assert!(
        dir.join("hill/worlds/main/layers/roads/0_0.json").is_file(),
        "{}",
        dir.join("hill/worlds/main/layers").display()
    );
    assert!(dir.join("hill/worlds/main/terrain/heightmap/").is_dir());
    let mut h = host_in(&dir);
    let opened = ok(&mut h, "project.open", json!({"path": "hill"}));
    assert_eq!(opened["entities"], 3, "{opened}");
    assert!(
        opened["terrain"]["heightmap"]["error"].is_null(),
        "{opened}"
    );
    assert!(near(ground(&mut h, 0.0, 0.0), 18.0, 1e-6));
    assert_eq!(
        ok(&mut h, "entity.find", json!({"component": "shape"}))["total"],
        1
    );
    let placed = ok(&mut h, "geodata.to_world", json!({"points": [[3.0, 45.0]]}));
    assert!(near(placed["points"][0][0].as_f64().unwrap(), 0.0, 0.01));
}

#[test]
fn a_window_of_the_dem_around_an_origin_becomes_the_terrain() {
    let dir = TempDir::new("geodata-window");
    fs::write(dir.join("big.tif"), dem(true, 32631, 21)).unwrap();
    let mut h = host_in(&dir);
    let (dem_license, _) = licences();
    // A window of 8 intervals (80 m) around a point 60 m east and 30 m south of the centre:
    // 85 m is 8.5 intervals, rounded down to 8.
    let origin = origin();
    let answer = ok(
        &mut h,
        "geodata.import",
        json!({
            "dem": "big.tif",
            "path": dir.join("hill").display().to_string(),
            "id": "hill",
            "name": "Hill",
            "window_m": 85,
            "origin_easting_northing": [origin[0] + 60.0, origin[1] - 30.0],
            "dem_license": dem_license,
        }),
    );
    assert_eq!(answer["frame"]["window_m"], 80.0);
    assert!(near(
        answer["frame"]["origin_easting_m"].as_f64().unwrap(),
        origin[0] + 60.0,
        1e-6
    ));
    assert!(near(
        answer["frame"]["origin_northing_m"].as_f64().unwrap(),
        origin[1] - 30.0,
        1e-6
    ));
    assert_eq!(answer["dem"]["cols"], 21);
    assert!(answer["osm"].is_null());
    assert_eq!(answer["counts"]["entities"], 0);
    // The ground rises 2 m per sample east: the origin's sample is column 16 of 21 (six
    // east of the centre's 10), so it holds 10 + 2 x 16 m.
    assert!(near(ground(&mut h, 0.0, 0.0), 42.0, 1e-6));
    assert!(near(ground(&mut h, 30.0, 0.0), 48.0, 1e-3));
    // The same window by longitude and latitude: the origin lands on the nearest sample.
    let answer = ok(
        &mut h,
        "geodata.import",
        json!({
            "dem": "big.tif",
            "path": dir.join("hill2").display().to_string(),
            "id": "hill2",
            "name": "Hill 2",
            "window_m": 80,
            "origin_lon_lat": [3.000254, 44.99973],
            "dem_license": dem_license,
        }),
    );
    let point = world_of(3.000254, 44.99973);
    let easting = answer["frame"]["origin_easting_m"].as_f64().unwrap();
    let northing = answer["frame"]["origin_northing_m"].as_f64().unwrap();
    assert!(
        near(easting, origin[0] + point[0], 5.0) && near(northing, origin[1] - point[1], 5.0),
        "{easting} {northing} vs {point:?}"
    );
}

#[test]
fn rules_and_layers_are_parameters() {
    let dir = TempDir::new("geodata-rules");
    write_sources(&dir);
    let mut h = host_in(&dir);
    let mut p = params();
    p["road_widths_m"] = json!({"secondary": 12.0});
    p["building_height_m"] = json!(15);
    p["layers"] = json!({"roads": "streets", "buildings": "blocks", "water": "rivers"});
    // The building says its levels, so the default does not apply to it; the road's class
    // width does.
    let answer = ok(&mut h, "geodata.import", p);
    assert_eq!(
        answer["other_counts"],
        json!({
            "building_height_levels": 1,
            "buildings_as_prisms": 1,
            "roads_outside_frame": 1,
            "ways_unusable": 1,
        })
    );
    assert_eq!(component(&one(&mut h, "shape"), "shape")["height_m"], 6.0);
    assert_eq!(one(&mut h, "road")["layer"], "streets");
    assert_eq!(one(&mut h, "shape")["layer"], "blocks");
    assert_eq!(one(&mut h, "water")["layer"], "rivers");
    let found = ok(&mut h, "entity.find", json!({"component": "road"}));
    let id = found["entities"][0]["id"].clone();
    let road = ok(&mut h, "entity.get", json!({"id": id}));
    assert_eq!(component(&road, "road")["width_m"], 12.0);
    assert_eq!(answer["records"].as_array().unwrap().len(), 2);
}

#[test]
fn a_dem_that_cannot_be_placed_or_projected_is_refused_by_name() {
    let dir = TempDir::new("geodata-bad-dem");
    let (dem_license, _) = licences();
    let origin = origin();
    let mut n = 0;
    // Imports `file` as the DEM into a new project `p<n>` with `more` added.
    let mut try_it =
        |h: &mut gamecraft_automation::Host, file: &str, more: Value| -> Result<Value, String> {
            n += 1;
            let mut p = json!({
                "dem": file,
                "path": format!("p{n}"),
                "id": format!("p{n}"),
                "name": "Hill",
                "dem_license": dem_license,
            });
            for (key, value) in more.as_object().cloned().unwrap_or_default() {
                p[key] = value;
            }
            run(h, "geodata.import", p)
        };
    let mut h = host_in(&dir);
    // A geographic CRS: degrees, named by its EPSG code.
    let mut raster = Raster::new(9, 9, Sample::F32);
    raster.pixel_scale = Some([10.0, 10.0, 0.0]);
    raster.geo_keys = geo_keys(&[(1024, 2), (2048, 4326)]);
    raster.extra.push((
        33922,
        DOUBLE,
        doubles(&[0.0, 0.0, 0.0, origin[0] - 45.0, origin[1] + 45.0, 0.0]),
    ));
    fs::write(
        dir.join("geo.tif"),
        fixtures::write(&raster, &vec![5.0; 81]),
    )
    .unwrap();
    let error = try_it(&mut h, "geo.tif", json!({})).unwrap_err();
    assert!(
        error.contains("`dem`")
            && error.contains("geographic")
            && error.contains("EPSG:4326")
            && error.contains("degrees"),
        "{error}"
    );
    // Another projected CRS: named by its EPSG code, with what is supported.
    fs::write(dir.join("lambert.tif"), dem(true, 31370, 9)).unwrap();
    let error = try_it(&mut h, "lambert.tif", json!({})).unwrap_err();
    assert!(
        error.contains("EPSG:31370") && error.contains("UTM"),
        "{error}"
    );
    // No CRS at all.
    let mut raster = Raster::new(9, 9, Sample::F32);
    raster.pixel_scale = Some([10.0, 10.0, 0.0]);
    raster.extra.push((
        33922,
        DOUBLE,
        doubles(&[0.0, 0.0, 0.0, origin[0] - 45.0, origin[1] + 45.0, 0.0]),
    ));
    fs::write(
        dir.join("none.tif"),
        fixtures::write(&raster, &vec![5.0; 81]),
    )
    .unwrap();
    let error = try_it(&mut h, "none.tif", json!({})).unwrap_err();
    assert!(error.contains("no coordinate reference system"), "{error}");
    // No tie point.
    fs::write(dir.join("notie.tif"), dem(false, 32631, 9)).unwrap();
    let error = try_it(&mut h, "notie.tif", json!({})).unwrap_err();
    assert!(error.contains("ModelTiepointTag"), "{error}");
    // The southern zones are UTM too: their false northing is kept.
    let mut raster = Raster::new(9, 9, Sample::F32);
    raster.pixel_scale = Some([10.0, 10.0, 0.0]);
    raster.geo_keys = geo_keys(&[(1024, 1), (3072, 32731)]);
    raster.extra.push((
        33922,
        DOUBLE,
        doubles(&[0.0, 0.0, 0.0, 499_955.0, 6_000_045.0, 0.0]),
    ));
    fs::write(
        dir.join("south.tif"),
        fixtures::write(&raster, &vec![5.0; 81]),
    )
    .unwrap();
    let answer = try_it(&mut h, "south.tif", json!({})).unwrap();
    assert_eq!(answer["frame"]["zone"], "31S");
    assert_eq!(answer["frame"]["origin_northing_m"], 6_000_000.0);
    assert!(near(ground(&mut h, 0.0, 0.0), 5.0, 1e-9));
    let south_dir = PathBuf::from(answer["path"].as_str().unwrap());
    // A window that does not fit in the DEM, and one that is no window.
    fs::write(dir.join("big.tif"), dem(true, 32631, 21)).unwrap();
    let error = try_it(
        &mut h,
        "big.tif",
        json!({"window_m": 20, "origin_easting_northing": [origin[0] + 140.0, origin[1]]}),
    )
    .unwrap_err();
    assert!(
        error.contains("does not fit in the DEM's 21 by 21 samples"),
        "{error}"
    );
    let error = try_it(&mut h, "big.tif", json!({"window_m": 5})).unwrap_err();
    assert!(error.contains("no window"), "{error}");
    let error = try_it(&mut h, "big.tif", json!({"window_m": 10})).unwrap_err();
    assert!(error.contains("no window; give at least 20"), "{error}");
    // A DEM that is not a GeoTIFF, and one that is not there.
    fs::write(dir.join("hill.osm"), OSM).unwrap();
    let error = try_it(&mut h, "hill.osm", json!({})).unwrap_err();
    assert!(
        error.contains("hill.osm") && error.contains(".tif"),
        "{error}"
    );
    // A name without the extension is completed with the one that exists.
    let answer = try_it(&mut h, "south", json!({})).unwrap();
    assert_eq!(answer["frame"]["zone"], "31S");
    let error = try_it(&mut h, "missing.tif", json!({})).unwrap_err();
    assert!(error.contains("missing.tif"), "{error}");
    // The target exists and is not empty.
    let again = json!({"path": south_dir, "id": "again"});
    let error = try_it(&mut h, "south.tif", again).unwrap_err();
    assert!(error.contains("exists and is not empty"), "{error}");
    assert!(south_dir.join("assets/geodata/dem.json").is_file());
    // An empty folder is fine, and a relative path inside the roots.
    let error = try_it(
        &mut h,
        "south.tif",
        json!({"path": "fresh", "id": "fresh2"}),
    )
    .unwrap();
    assert_eq!(error["id"], "fresh2");
    // A licence is never assumed; the font licence is not for geodata; the record is whole.
    let bad_licences = [
        (
            json!({"license": "OFL-1.1", "author": "a", "source_url": "b"}),
            "font",
        ),
        (
            json!({"license": "CC-BY-4.0", "author": "a"}),
            "`source_url`",
        ),
        (
            json!({"license": "CC-BY-4.0", "source_url": "b"}),
            "`author`",
        ),
        (json!({"author": "a", "source_url": "b"}), "`license`"),
        (json!(["CC-BY-4.0"]), "must be object"),
    ];
    for (licence, expected) in bad_licences {
        let error = match try_it(&mut h, "south.tif", json!({"dem_license": licence})) {
            Ok(a) => panic!("a bad licence {licence} was taken: {a}"),
            Err(e) => e,
        };
        assert!(
            error.contains("`dem_license`") && error.contains(expected),
            "{licence}: {error}"
        );
    }
    // `osm_license` without `osm`, and two features in one layer.
    let osm_licence = json!({"license": "ODbL-1.0", "author": "a", "source_url": "b"});
    let error = try_it(&mut h, "south.tif", json!({"osm_license": osm_licence})).unwrap_err();
    assert!(
        error.contains("`osm_license` is given without `osm`"),
        "{error}"
    );
    let error = try_it(
        &mut h,
        "south.tif",
        json!({"layers": {"roads": "same", "water": "same"}}),
    )
    .unwrap_err();
    assert!(error.contains("names the same layer twice"), "{error}");
    let error = try_it(
        &mut h,
        "south.tif",
        json!({"layers": {"roads": "bad layer!"}}),
    )
    .unwrap_err();
    assert!(error.contains("`layers.roads`"), "{error}");
    // A parameter of the wrong shape.
    for (key, value) in [
        ("window_m", json!("80")),
        ("window_m", json!(-80)),
        ("origin_lon_lat", json!([3.0])),
        ("origin_lon_lat", json!([181.0, 45.0])),
        ("cell_size_m", json!(3)),
        ("building_height_m", json!(-1)),
    ] {
        let error = try_it(&mut h, "south.tif", json!({key: value})).unwrap_err();
        assert!(error.contains(key), "{key}: {error}");
    }
}

#[test]
fn an_extract_that_cannot_be_read_is_refused_with_its_place() {
    let dir = TempDir::new("geodata-bad-osm");
    fs::write(dir.join("hill.tif"), dem(true, 32631, 9)).unwrap();
    let (dem_license, osm_license) = licences();
    let mut n = 0;
    let mut bad = |text: &[u8], name: &str, h: &mut gamecraft_automation::Host| -> String {
        n += 1;
        let file = format!("{name}.osm");
        fs::write(dir.join(&file), text).unwrap();
        run(
            h,
            "geodata.import",
            json!({
                "dem": "hill.tif",
                "osm": file,
                "path": format!("hill{n}"),
                "id": format!("hill{n}"),
                "name": "Hill",
                "dem_license": dem_license,
                "osm_license": osm_license,
            }),
        )
        .unwrap_err()
    };
    let mut h = host_in(&dir);
    fs::write(dir.join("hill.osm"), OSM).unwrap();
    // A truncated file: the line it ends at.
    let error = bad(
        OSM.split("<way id=\"101\">").next().unwrap().as_bytes(),
        "truncated",
        &mut h,
    );
    assert!(
        error.contains("truncated.osm: line") && error.contains("ends inside"),
        "{error}"
    );
    // A coordinate that is not a number: the node and the line.
    let text = OSM.replace("lat=\"45.0\" lon=\"3.0\"", "lat=\"NaN\" lon=\"3.0\"");
    let error = bad(text.as_bytes(), "nan", &mut h);
    assert!(
        error.contains("nan.osm: line")
            && error.contains("node id=\"1\"")
            && error.contains("not a finite number"),
        "{error}"
    );
    // A PBF file.
    let error = bad(&[0, 0, 0, 20, b'O', b'S', b'M', 0], "pbf", &mut h);
    assert!(
        error.contains("pbf.osm") && error.contains("PBF") && error.contains("osmium"),
        "{error}"
    );
    // An empty file, and a file that is not there.
    let error = bad(b"", "empty", &mut h);
    assert!(
        error.contains("empty.osm") && error.contains("empty"),
        "{error}"
    );
    let error = run(
        &mut h,
        "geodata.import",
        json!({
            "dem": "hill.tif",
            "osm": "nope.osm",
            "path": "hillx",
            "id": "hillx",
            "name": "Hill",
            "dem_license": dem_license,
            "osm_license": osm_license,
        }),
    )
    .unwrap_err();
    assert!(error.contains("nope.osm"), "{error}");
    // Nothing was made for a failed import.
    assert!(!dir.join("hill1").exists());
    // A way that refers to a missing node does not stop the import: it is counted.
    let error_free = ok(
        &mut h,
        "geodata.import",
        json!({
            "dem": "hill.tif",
            "osm": "hill.osm",
            "path": "hill",
            "id": "hill",
            "name": "Hill",
            "dem_license": dem_license,
            "osm_license": osm_license,
        }),
    );
    assert_eq!(error_free["osm"]["dropped"]["ways_unusable"], 1);
}

#[test]
fn to_world_needs_a_project_made_by_the_importer() {
    let dir = TempDir::new("geodata-to-world");
    let mut h = host_in(&dir);
    let error = run(&mut h, "geodata.to_world", json!({"points": [[3.0, 45.0]]})).unwrap_err();
    assert!(error.contains("no project is open"), "{error}");
    ok(
        &mut h,
        "project.new",
        json!({"path": "plain", "id": "plain", "name": "Plain"}),
    );
    let error = run(&mut h, "geodata.to_world", json!({"points": [[3.0, 45.0]]})).unwrap_err();
    assert!(
        error.contains("geodata.to_world needs a project made by geodata.import"),
        "{error}"
    );
    write_sources(&dir);
    let mut h = host_in(&dir);
    ok(&mut h, "geodata.import", params());
    let error = run(&mut h, "geodata.to_world", json!({"points": []})).unwrap_err();
    assert!(error.contains("give 1 to 4096"), "{error}");
    let error = run(&mut h, "geodata.to_world", json!({"points": [[3.0]]})).unwrap_err();
    assert!(error.contains("not [lon, lat]"), "{error}");
    let error = run(
        &mut h,
        "geodata.to_world",
        json!({"points": [[181.0, 45.0]]}),
    )
    .unwrap_err();
    assert!(
        error.contains("longitude") && error.contains("181"),
        "{error}"
    );
}
