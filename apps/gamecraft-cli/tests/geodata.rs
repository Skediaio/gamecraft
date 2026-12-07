//! `project import-geodata`: a digital elevation model (a GeoTIFF in WGS 84 / UTM) and an
//! OpenStreetMap extract become a project of cells with the ground, a road, a building and
//! water; `project info` and `run` open it; a missing flag, a licence not given, an
//! unsupported CRS, a broken extract and a folder that is not empty are mistakes that say so.

// Test code: clippy.toml allows these inside #[test] functions only.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::json;

/// The OpenStreetMap readers' test fixture: the PBF writer of the hand-written extract
/// (`crates/gamecraft-project/tests/fixtures/extract.rs`).
#[path = "../../../crates/gamecraft-project/tests/fixtures/extract.rs"]
mod pbf;

/// The UTM northing of 3 degrees east, 45 degrees north (zone 31 N): the origin of the DEM.
const ORIGIN_N: f64 = 4_982_950.4;

/// The extract around the origin (at 45 degrees north 0.0001 of a degree of latitude is 11 m
/// and of longitude 7.9 m): a road 40 m east along the origin's latitude, a building of 10 m
/// by 10 m of two levels south-east of it, a lake north-east, a way with a node the file does
/// not hold, a road far outside and an area of grass.
const OSM: &str = r#"<?xml version='1.0' encoding='UTF-8'?>
<osm version="0.6" generator="test">
  <node id="1" lat="45.0" lon="3.0"/>
  <node id="2" lat="45.0" lon="3.000254"/>
  <node id="3" lat="45.0" lon="3.000508"/>
  <way id="100"><nd ref="1"/><nd ref="2"/><nd ref="3"/><tag k="highway" v="secondary"/></way>
  <node id="10" lat="44.999865" lon="3.00019"/>
  <node id="11" lat="44.999865" lon="3.000318"/>
  <node id="12" lat="44.999955" lon="3.000318"/>
  <node id="13" lat="44.999955" lon="3.00019"/>
  <way id="101"><nd ref="10"/><nd ref="11"/><nd ref="12"/><nd ref="13"/><nd ref="10"/><tag k="building" v="yes"/><tag k="building:levels" v="2"/></way>
  <node id="20" lat="45.000135" lon="3.000382"/>
  <node id="21" lat="45.000135" lon="3.000508"/>
  <node id="22" lat="45.000045" lon="3.000508"/>
  <node id="23" lat="45.000045" lon="3.000382"/>
  <way id="102"><nd ref="20"/><nd ref="21"/><nd ref="22"/><nd ref="23"/><nd ref="20"/><tag k="natural" v="water"/><tag k="name" v="Mill Pond"/></way>
  <way id="103"><nd ref="1"/><nd ref="99"/><nd ref="3"/><tag k="highway" v="track"/></way>
  <node id="30" lat="46.0" lon="3.0"/>
  <node id="31" lat="46.0" lon="3.001"/>
  <way id="104"><nd ref="30"/><nd ref="31"/><tag k="highway" v="residential"/></way>
  <way id="105"><nd ref="1"/><nd ref="2"/><tag k="landuse" v="grass"/></way>
</osm>
"#;

/// The flags of the DEM's licence record: CC BY.
const DEM_LICENCE: &[&str] = &[
    "--dem-licence",
    "CC-BY-4.0",
    "--dem-author",
    "The survey",
    "--dem-source",
    "https://example.org/hill",
];
/// The flags of both licences (the DEM's CC BY, then the extract's ODbL, credited to
/// OpenStreetMap contributors).
const BOTH: &[&str] = &[
    "--dem-licence",
    "CC-BY-4.0",
    "--dem-author",
    "The survey",
    "--dem-source",
    "https://example.org/hill",
    "--osm-licence",
    "ODbL-1.0",
    "--osm-author",
    "OpenStreetMap contributors",
    "--osm-source",
    "https://www.openstreetmap.org/copyright",
];

/// `project import-geodata` of `dem` (and `osm`) with `extra` flags, then `licences`.
fn import(dem: &str, osm: Option<&str>, extra: &[&str], licences: &[&str]) -> Vec<String> {
    let mut args: Vec<&str> = vec!["project", "import-geodata", "--dem", dem];
    if let Some(osm) = osm {
        args.extend(["--osm", osm]);
    }
    args.extend_from_slice(extra);
    args.extend_from_slice(licences);
    args.iter().map(|s| s.to_string()).collect()
}

/// The DEM of `cols` by `cols` samples of 10 m around the origin, rising 2 m per sample east,
/// in WGS 84 / UTM `epsg`.
fn write_dem(dir: &Temp, name: &str, cols: u32, epsg: u16, tie: [f64; 6]) {
    geotiff::write_dem(&dir.path(name), cols, cols, 10.0, epsg, tie, |c, _| {
        (10.0 + 2.0 * f64::from(c)) as f32
    });
}

/// The sources of the first test in `dir`.
fn sources(dir: &Temp) {
    write_dem(
        dir,
        "hill.tif",
        9,
        32631,
        [0.0, 0.0, 0.0, 499_955.0, ORIGIN_N + 45.0, 0.0],
    );
    dir.write("hill.osm", OSM);
}

fn strs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

#[test]
fn a_dem_and_an_extract_become_a_project_that_info_and_run_open() {
    let dir = Temp::new("geodata");
    sources(&dir);
    let args = import(
        "hill.tif",
        Some("hill.osm"),
        &[
            "--into",
            "proj",
            "--id",
            "hill",
            "--name",
            "Hill",
            "--cell-size-m",
            "64",
            "--dem-title",
            "Hill",
        ],
        BOTH,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 0, "{}", ran.err);
    let lines = ran.json_lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let answer = &lines[0];
    assert_eq!(answer["id"], "hill");
    assert_eq!(answer["frame"]["epsg"], 32631);
    assert_eq!(answer["frame"]["zone"], "31N");
    assert_eq!(answer["frame"]["window_m"], 80.0);
    assert_eq!(
        answer["counts"],
        json!({"roads": 1, "buildings": 1, "water": 1, "entities": 3})
    );
    assert_eq!(answer["other_counts"]["roads_outside_frame"], 1);
    assert_eq!(answer["skipped"], json!({"landuse": 1}));
    assert!(
        answer["seconds"].as_f64().is_some_and(|s| s >= 0.0),
        "{answer}"
    );
    assert!(dir.path("proj/pack.json").is_file());
    assert!(
        dir.path("proj/assets/geodata/dem.json.license.json")
            .is_file()
            && dir
                .path("proj/assets/geodata/osm.json.license.json")
                .is_file()
    );

    // `project info`: the three layers with one entity each.
    let info = run_in(&dir.0, &["project", "info", "proj"]);
    assert_eq!(info.code, 0, "{}", info.err);
    let info = &info.json_lines()[0];
    assert_eq!(info["entities"], 3, "{info}");
    assert_eq!(info["default_layer"], "main");
    let layers: Vec<&str> = info["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            assert_eq!(l["entities"], 1, "{l}");
            l["name"].as_str().unwrap()
        })
        .collect();
    assert_eq!(layers, vec!["buildings", "roads", "water"]);

    // The ground is the DEM's, the road follows it and the building stands on it.
    let ground = run_in(
        &dir.0,
        &[
            "run",
            "proj",
            "--cmd",
            "query.ground_height",
            "--params",
            r#"{"x": 0, "z": 0}"#,
            "--cmd",
            "query.ground_height",
            "--params",
            r#"{"x": 40, "z": 0}"#,
            "--cmd",
            "entity.find",
            "--params",
            r#"{"component": "shape"}"#,
            "--cmd",
            "entity.find",
            "--params",
            r#"{"name": "mill pond"}"#,
        ],
    );
    assert_eq!(ground.code, 0, "{}", ground.err);
    let lines = ground.json_lines();
    assert_eq!(lines[0]["height_m"], 18.0, "{}", lines[0]);
    assert!((lines[1]["height_m"].as_f64().unwrap() - 26.0).abs() < 1e-3);
    assert_eq!(lines[2]["total"], 1, "{}", lines[2]);
    let building = &lines[2]["entities"][0];
    assert!(
        (building["position"][1].as_f64().unwrap() - 21.0).abs() < 0.2,
        "{building}"
    );
    // The `name` tag names the entity.
    assert_eq!(lines[3]["total"], 1, "{}", lines[3]);
    assert_eq!(lines[3]["entities"][0]["name"], "Mill Pond");
}

#[test]
fn the_terrain_alone_with_a_window_and_rules() {
    let dir = Temp::new("geodata-terrain");
    write_dem(
        &dir,
        "big.tif",
        21,
        32631,
        [0.0, 0.0, 0.0, 499_895.0, ORIGIN_N + 105.0, 0.0],
    );
    dir.write("hill.osm", OSM);
    // Without the extract only the terrain is made, in the world of `--world`, from a window
    // of 60 m (six intervals) around a point 20 m east of the centre.
    let origin = format!("500020,{ORIGIN_N}");
    let args = import(
        "big.tif",
        None,
        &[
            "--into",
            "proj",
            "--id",
            "hill",
            "--world",
            "hill",
            "--window-m",
            "60",
            "--origin-utm",
            &origin,
        ],
        DEM_LICENCE,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 0, "{}", ran.err);
    let answer = &ran.json_lines()[0];
    assert_eq!(answer["frame"]["window_m"], 60.0);
    assert_eq!(answer["counts"]["entities"], 0);
    assert!(answer["osm"].is_null());
    assert_eq!(answer["world"], "hill");
    assert!(dir.path("proj/worlds/hill/world.json").is_file());
    // Rules: the road's class width and a layer's name.
    let args = import(
        "big.tif",
        Some("hill.osm"),
        &[
            "--into",
            "proj2",
            "--id",
            "hill",
            "--road-width",
            "secondary=12",
            "--layer",
            "roads=streets",
        ],
        BOTH,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 0, "{}", ran.err);
    let answer = &ran.json_lines()[0];
    assert_eq!(answer["counts"]["roads"], 1, "{answer}");
    let info = run_in(&dir.0, &["project", "info", "proj2"]);
    let lines = info.json_lines();
    let names: Vec<&str> = lines[0]["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["buildings", "streets", "water"]);
}

#[test]
fn a_pbf_extract_imports_the_project_the_xml_extract_does() {
    let dir = Temp::new("geodata-pbf");
    sources(&dir);
    std::fs::write(dir.path("hill.osm.pbf"), pbf::hill_pbf(&pbf::Writer::new())).unwrap();
    let args = import(
        "hill.tif",
        Some("hill.osm.pbf"),
        &["--into", "proj", "--id", "hill", "--name", "Hill"],
        BOTH,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 0, "{}", ran.err);
    let answer = &ran.json_lines()[0];
    assert!(
        answer["osm"]["file"]
            .as_str()
            .unwrap()
            .ends_with("hill.osm.pbf"),
        "{}",
        answer["osm"]["file"]
    );
    assert_eq!(answer["osm"]["nodes"], 13);
    assert_eq!(
        answer["counts"],
        json!({"roads": 1, "buildings": 1, "water": 1, "entities": 3})
    );
    assert_eq!(answer["skipped"], json!({"landuse": 1}));
    assert!(dir.path("proj/pack.json").is_file());
    // The same project as the .osm of the same extract: the world file, byte for byte.
    let args = import(
        "hill.tif",
        Some("hill.osm"),
        &["--into", "proj-xml", "--id", "hill", "--name", "Hill"],
        BOTH,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 0, "{}", ran.err);
    let xml = &ran.json_lines()[0];
    for key in ["counts", "other_counts", "skipped", "warnings"] {
        assert_eq!(answer[key], xml[key], "{key}");
    }
    assert_eq!(answer["osm"]["dropped"], xml["osm"]["dropped"]);
    assert_eq!(
        std::fs::read(dir.path("proj/worlds/main/world.json")).unwrap(),
        std::fs::read(dir.path("proj-xml/worlds/main/world.json")).unwrap()
    );
    // A file of a compression the reader does not decode: exit 1, the file and the way out.
    std::fs::write(
        dir.path("lzma.osm.pbf"),
        pbf::hill_pbf(&pbf::Writer {
            compression: pbf::Compression::Lzma,
            ..pbf::Writer::new()
        }),
    )
    .unwrap();
    let args = import(
        "hill.tif",
        Some("lzma.osm.pbf"),
        &["--into", "made", "--id", "x"],
        BOTH,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(
        ran.err.contains("lzma.osm.pbf: block 1 (OSMHeader)")
            && ran.err.contains("lzma_data")
            && ran.err.contains("--pbf-compression=none"),
        "{}",
        ran.err
    );
    assert!(!dir.path("made").exists());
}

#[test]
fn a_mistake_on_the_command_line_or_in_the_sources_says_what_and_where() {
    let dir = Temp::new("geodata-mistakes");
    sources(&dir);
    // A missing or malformed flag is a mistake of the command line (exit 2).
    let made = ["--into", "made", "--id", "x"];
    for (extra, said) in [
        (vec![], "--into"),
        (vec!["--into", "made"], "--id"),
        (made.to_vec(), "--osm-licence"),
        (
            [made.to_vec(), vec!["--osm-licence", "ODbL-1.0"]].concat(),
            "--osm-author",
        ),
        (
            [
                made.to_vec(),
                vec!["--osm-licence", "ODbL-1.0", "--osm-author", "a"],
            ]
            .concat(),
            "--osm-source",
        ),
        (
            [
                made.to_vec(),
                vec![
                    "--osm-licence",
                    "ODbL-1.0",
                    "--osm-author",
                    "a",
                    "--osm-source",
                    "b",
                ],
            ]
            .concat(),
            "--dem-licence",
        ),
        (
            [made.to_vec(), vec!["--cell-size-m", "big"]].concat(),
            "--cell-size-m big",
        ),
        (
            [made.to_vec(), vec!["--origin", "3"]].concat(),
            "two numbers",
        ),
        (
            [
                made.to_vec(),
                vec!["--origin", "3,45", "--origin-utm", "1,2"],
            ]
            .concat(),
            "not both",
        ),
        (
            [made.to_vec(), vec!["--layer", "trees=wood"]].concat(),
            "roads, buildings and water",
        ),
        (
            [made.to_vec(), vec!["--road-width", "service"]].concat(),
            "secondary=12",
        ),
        (
            [
                made.to_vec(),
                vec!["--road-width", "a=1", "--road-width", "a=2"],
            ]
            .concat(),
            "given twice",
        ),
    ] {
        // Without the licences the command line is still checked in this order.
        let licences: &[&str] = if said == "--dem-licence" {
            &[]
        } else {
            DEM_LICENCE
        };
        let args = import("hill.tif", Some("hill.osm"), &extra, licences);
        let ran = run_in(&dir.0, &strs(&args));
        assert_eq!(ran.code, 2, "{args:?}: {}", ran.err);
        assert!(ran.err.contains(said), "{args:?}: {}", ran.err);
    }
    // A flag without its value, the last on the line.
    let mut args = import("hill.tif", Some("hill.osm"), &made, &[]);
    args.push("--into".to_string());
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("`--into` needs a value"), "{}", ran.err);
    // A positional is not taken.
    let args = import(
        "hill.tif",
        Some("hill.osm"),
        &["--into", "made", "--id", "x", "extra"],
        BOTH,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("unexpected argument"), "{}", ran.err);
    // A source that cannot be read: exit 1, and the place.
    write_dem(
        &dir,
        "lambert.tif",
        9,
        31370,
        [0.0, 0.0, 0.0, 150_000.0, 200_000.0, 0.0],
    );
    dir.write(
        "truncated.osm",
        OSM.split("<way id=\"101\">").next().unwrap(),
    );
    for (dem, osm, said) in [
        ("lambert.tif", Some("hill.osm"), "EPSG:31370"),
        ("hill.tif", Some("truncated.osm"), "truncated.osm: line"),
        ("nope.tif", Some("hill.osm"), "nope.tif"),
    ] {
        let args = import(dem, osm, &["--into", "made", "--id", "x"], BOTH);
        let ran = run_in(&dir.0, &strs(&args));
        assert_eq!(ran.code, 1, "{args:?}: {}", ran.err);
        assert!(ran.err.contains(said), "{args:?}: {}", ran.err);
    }
    assert!(!dir.path("made").exists(), "a failed import makes nothing");
    // Files in another folder are read with the folder they share as the root.
    std::fs::create_dir_all(dir.path("maps")).unwrap();
    std::fs::rename(dir.path("hill.tif"), dir.path("maps/hill.tif")).unwrap();
    std::fs::create_dir_all(dir.path("out")).unwrap();
    let args = import(
        "maps/hill.tif",
        Some("hill.osm"),
        &["--into", "out/proj", "--id", "hill"],
        BOTH,
    );
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.json_lines()[0]["counts"]["entities"], 3);
    // The same folder again: it exists and is not empty.
    let ran = run_in(&dir.0, &strs(&args));
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("exists and is not empty"), "{}", ran.err);
    // The help lists the action.
    let help = run_in(&dir.0, &["project", "import-geodata", "--help"]);
    assert_eq!(help.code, 0);
    assert!(help.out.contains("import-geodata") && help.out.contains("--osm-licence"));
    let unknown = run_in(&dir.0, &["project", "import"]);
    assert_eq!(unknown.code, 2);
    assert!(unknown.err.contains("import-geodata"), "{}", unknown.err);
}
