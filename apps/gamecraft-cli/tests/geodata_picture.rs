//! A picture of a place made by `project import-geodata`: a digital elevation model of a
//! hill and a valley, an extract with two roads, two groups of buildings and a lake. The
//! world is drawn with `gamecraft-cli render` from two cameras; the pictures go to
//! `GAMECRAFT_OUT_DIR` for a person to look at (design/geodata.md). Skips without a GPU.

// Test code: clippy.toml allows these inside #[test] functions only.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use gamecraft_math::Portable;
use serde_json::json;
use std::path::PathBuf;

/// Whether this machine can draw; prints why not, or fails when a GPU is required.
fn has_gpu(error: &str) -> bool {
    if error.contains("no GPU was found") {
        assert!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
            "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {error}"
        );
        println!("skipped: no GPU adapter on this machine");
        return false;
    }
    true
}

/// Decodes a PNG into (width, height, whether any two pixels differ).
fn decode(bytes: &[u8]) -> (u32, u32, bool) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let data = &buf[..info.buffer_size()];
    let step = info.color_type.samples();
    let first = &data[..step];
    let varied = data.chunks_exact(step).any(|p| p != first);
    (info.width, info.height, varied)
}

/// The ground of the place, metres, at `x` east and `z` south of the origin: a slope rising
/// to the east, a broad hill in the north-west and a valley in the south-east.
fn ground(x: f64, z: f64) -> f64 {
    let bump =
        |dx: f64, dz: f64, spread: f64| (-(dx * dx + dz * dz) / (2.0 * spread * spread)).pexp();
    35.0 + 0.015 * x + 22.0 * bump(x + 320.0, z + 260.0, 260.0)
        - 14.0 * bump(x - 180.0, z - 40.0, 150.0)
}

/// The UTM northing of 3 degrees east, 51 degrees north (zone 31 N): the origin of the DEM.
const ORIGIN_N: f64 = 5_649_824.888;
/// Metres per 0.0001 of a degree at 51 degrees north.
const M_PER_DEG_LAT: f64 = 111_320.0;
const M_PER_DEG_LON: f64 = 69_900.0;

/// The extract, in progress: nodes, then the ways over them.
struct Extract {
    text: String,
    next: i64,
}

impl Extract {
    fn new() -> Extract {
        Extract {
            text: String::from(
                "<?xml version='1.0' encoding='UTF-8'?>\n<osm version=\"0.6\" generator=\"test\">\n",
            ),
            next: 1,
        }
    }

    /// A node `x` east and `z` south of the origin; its id.
    fn node(&mut self, x: f64, z: f64) -> i64 {
        let id = self.next;
        self.next += 1;
        let lat = 51.0 - z / M_PER_DEG_LAT;
        let lon = 3.0 + x / M_PER_DEG_LON;
        self.text.push_str(&format!(
            "<node id=\"{id}\" lat=\"{lat:.9}\" lon=\"{lon:.9}\"/>\n"
        ));
        id
    }

    /// A way over `nodes` with tags.
    fn way(&mut self, nodes: &[i64], tags: &[(&str, &str)]) -> i64 {
        let id = self.next;
        self.next += 1;
        self.text.push_str(&format!("<way id=\"{id}\">"));
        for node in nodes {
            self.text.push_str(&format!("<nd ref=\"{node}\"/>"));
        }
        for (key, value) in tags {
            self.text
                .push_str(&format!("<tag k=\"{key}\" v=\"{value}\"/>"));
        }
        self.text.push_str("</way>\n");
        id
    }

    /// A closed ring of a rectangle around (`x`, `z`), `width` by `depth`, turned by `yaw`
    /// degrees.
    fn block(&mut self, x: f64, z: f64, width: f64, depth: f64, yaw: f64, tags: &[(&str, &str)]) {
        let (sin, cos) = (yaw.to_radians().psin(), yaw.to_radians().pcos());
        let mut nodes = Vec::new();
        for (dx, dz) in [
            (-width / 2.0, -depth / 2.0),
            (width / 2.0, -depth / 2.0),
            (width / 2.0, depth / 2.0),
            (-width / 2.0, depth / 2.0),
        ] {
            let px = x + dx * cos - dz * sin;
            let pz = z + dx * sin + dz * cos;
            nodes.push(self.node(px, pz));
        }
        nodes.push(nodes[0]);
        self.way(&nodes, tags);
    }

    /// A multipolygon relation over ways with roles and tags.
    fn relation(&mut self, ways: &[(i64, &str)], tags: &[(&str, &str)]) -> i64 {
        let id = self.next;
        self.next += 1;
        self.text.push_str(&format!("<relation id=\"{id}\">"));
        for (way, role) in ways {
            self.text.push_str(&format!(
                "<member type=\"way\" ref=\"{way}\" role=\"{role}\"/>"
            ));
        }
        for (key, value) in tags {
            self.text
                .push_str(&format!("<tag k=\"{key}\" v=\"{value}\"/>"));
        }
        self.text.push_str("</relation>\n");
        id
    }

    /// A closed ring through `points` (metres east and south of the origin); its way.
    fn ring(&mut self, points: &[(f64, f64)], tags: &[(&str, &str)]) -> i64 {
        let nodes: Vec<i64> = points.iter().map(|(x, z)| self.node(*x, *z)).collect();
        let mut closed = nodes.clone();
        closed.push(nodes[0]);
        self.way(&closed, tags)
    }

    fn finish(self) -> String {
        self.text + "</osm>\n"
    }
}

/// The extract: a main road across the map with a gentle wave, a road crossing it, a village
/// of fifteen houses along the main road and an L-shaped house at its east end, a hamlet of
/// three blocks in the valley and a house around a courtyard, a lake in the valley, a wood and
/// a railway (both skipped).
fn extract() -> String {
    let mut osm = Extract::new();
    let mut main = Vec::new();
    for i in 0..49 {
        let x = -600.0 + f64::from(i) * 25.0;
        main.push(osm.node(x, 40.0 + 25.0 * (x / 140.0).psin()));
    }
    osm.way(&main, &[("highway", "secondary"), ("name", "Hill Road")]);
    let mut crossing = Vec::new();
    for i in 0..25 {
        let z = -600.0 + f64::from(i) * 25.0;
        crossing.push(osm.node(-80.0 + 12.0 * (z / 90.0).psin(), z));
    }
    osm.way(&crossing, &[("highway", "residential")]);
    // The village: three rows of five houses on both sides of the main road.
    for row in 0..3 {
        for column in 0..5 {
            let x = -300.0 + f64::from(column) * 60.0;
            let z = match row {
                0 => -55.0,
                1 => -100.0,
                _ => 115.0,
            };
            let levels = if (column + row) % 3 == 0 { "3" } else { "2" };
            osm.block(
                x + 8.0 * f64::from(row),
                z,
                13.0,
                9.5,
                4.0 * (row as i64 - 1) as f64,
                &[("building", "yes"), ("building:levels", levels)],
            );
        }
    }
    // The hamlet in the valley: three bigger blocks, one says its height.
    for (x, z, width, depth, tag) in [
        (150.0, -190.0, 24.0, 14.0, ("building:levels", "2")),
        (195.0, -165.0, 18.0, 12.0, ("building:levels", "4")),
        (120.0, -225.0, 16.0, 16.0, ("height", "11.5")),
    ] {
        osm.block(x, z, width, depth, -12.0, &[("building", "yes"), tag]);
    }
    // An L-shaped house at the village's east end: 20 m by 20 m without its south-west
    // quadrant (x 0 to 10 m, z -110 to -100).
    osm.ring(
        &[
            (0.0, -120.0),
            (20.0, -120.0),
            (20.0, -100.0),
            (10.0, -100.0),
            (10.0, -110.0),
            (0.0, -110.0),
        ],
        &[
            ("building", "yes"),
            ("name", "The Wing"),
            ("building:levels", "2"),
        ],
    );
    // A house around a courtyard, south of the hamlet: a multipolygon with an inner ring.
    let court_outer = osm.ring(
        &[
            (130.0, -280.0),
            (190.0, -280.0),
            (190.0, -240.0),
            (130.0, -240.0),
        ],
        &[],
    );
    let court_inner = osm.ring(
        &[
            (150.0, -268.0),
            (170.0, -268.0),
            (170.0, -258.0),
            (150.0, -258.0),
        ],
        &[],
    );
    osm.relation(
        &[(court_outer, "outer"), (court_inner, "inner")],
        &[
            ("type", "multipolygon"),
            ("building", "yes"),
            ("name", "The Quad"),
            ("building:levels", "3"),
        ],
    );
    // The lake: an ellipse of sixteen points in the valley, south of the road along its
    // north shore.
    let mut lake = Vec::new();
    for i in 0..16 {
        let angle = f64::from(i) * 22.5;
        let (sin, cos) = (angle.to_radians().psin(), angle.to_radians().pcos());
        lake.push(osm.node(180.0 + 110.0 * cos, 130.0 + 70.0 * sin));
    }
    lake.push(lake[0]);
    osm.way(&lake, &[("natural", "water"), ("name", "Mill Pond")]);
    // A wood and a railway: not imported, counted.
    osm.block(
        -420.0,
        -330.0,
        260.0,
        170.0,
        20.0,
        &[("landuse", "forest"), ("name", "The Hill Wood")],
    );
    let mut rail = Vec::new();
    for i in 0..9 {
        rail.push(osm.node(
            -600.0 + f64::from(i) * 150.0,
            330.0 + 40.0 * (f64::from(i) / 2.5).psin(),
        ));
    }
    osm.way(&rail, &[("railway", "rail")]);
    osm.finish()
}

#[test]
fn a_dem_and_an_extract_draw_as_a_place() {
    let dir = Temp::new("geodata-picture");
    // The DEM: 129 by 129 samples of 10 m, its centre sample at the origin.
    let side = 129;
    geotiff::write_dem(
        &dir.path("hill.tif"),
        side,
        side,
        10.0,
        32631,
        [0.0, 0.0, 0.0, 500_000.0 - 645.0, ORIGIN_N + 645.0, 0.0],
        |c, r| {
            let metres = |i: u32| (i as i64 - 64) as f64 * 10.0;
            ground(metres(c), metres(r)) as f32
        },
    );
    let osm = extract();
    dir.write("hill.osm", &osm);
    let licences = [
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
    let ran = run_in(
        &dir.0,
        &[
            &[
                "project",
                "import-geodata",
                "--dem",
                "hill.tif",
                "--osm",
                "hill.osm",
                "--into",
                "proj",
                "--id",
                "hill",
                "--name",
                "Hill",
            ][..],
            &licences[..],
        ]
        .concat(),
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let answer = &ran.json_lines()[0];
    assert_eq!(
        answer["counts"],
        json!({"roads": 2, "buildings": 20, "water": 1, "entities": 23}),
        "{answer}"
    );
    assert_eq!(answer["skipped"], json!({"landuse": 1, "railway": 1}));
    assert_eq!(answer["dem"]["cols"], 129);
    println!(
        "geodata: import {} entities in {} s: {}",
        answer["counts"]["entities"],
        answer["seconds"].as_f64().unwrap_or(0.0),
        answer["other_counts"]
    );

    // Four pictures: the whole place from the south-east, the village from the road, and
    // (`footprints-above`, `footprints-eye`) what a building's footprint comes to: the
    // L-shaped house and the house around its courtyard from above, and the L from the
    // south-west at eye level, standing where the notch opens (it is the house's south-west
    // quadrant) and looking into its inside corner.
    for (name, camera) in [
        (
            "hill.png",
            r#"{"position": [560, 300, 760], "target": [-40, 25, -10], "fov_y_deg": 55}"#,
        ),
        (
            "village.png",
            r#"{"position": [70, 95, 190], "target": [-220, 35, -60], "fov_y_deg": 60}"#,
        ),
        (
            "footprints-above.png",
            r#"{"position": [175, 200, -135], "target": [85, 38, -185], "fov_y_deg": 55}"#,
        ),
        (
            "footprints-eye.png",
            r#"{"position": [-8, 41, -92], "target": [8, 41, -107], "fov_y_deg": 55}"#,
        ),
    ] {
        let r = run_in(
            &dir.0,
            &[
                "render", "proj", "--out", name, "--size", "960x540", "--camera", camera,
            ],
        );
        if r.code != 0 && !has_gpu(&r.err) {
            return;
        }
        assert_eq!(r.code, 0, "{}", r.err);
        let info = &r.json_lines()[0];
        assert_eq!(info["renderer"], "gpu", "{info}");
        assert!(
            info["stats"]["triangles"].as_u64().unwrap() > 1000,
            "{info}"
        );
        let bytes = std::fs::read(dir.path(name)).unwrap();
        let (w, h, varied) = decode(&bytes);
        assert_eq!((w, h), (960, 540));
        assert!(varied, "{name} is one flat colour");
        println!("geodata: {name}: {}", info["stats"]);
        // For a person to look at.
        if let Some(out) = std::env::var_os("GAMECRAFT_OUT_DIR") {
            let out: PathBuf = out.into();
            std::fs::create_dir_all(&out).unwrap();
            let kept = out.join(format!("geodata-{name}"));
            std::fs::copy(dir.path(name), &kept).unwrap();
            println!("geodata: the picture is kept as {}", kept.display());
        }
    }
}
