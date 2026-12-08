//! Cables on a real GPU: a red cable between two poles is drawn as a tube across the picture,
//! and nothing is red without it; when the entity one end hangs on moves, the cable follows
//! without the scene being rebuilt; when that entity is gone, the cable is not drawn and the
//! renderer says so. The pictures are written to `out/render-cables*.png`. The GPU tests skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The curve, the ends and the
//! grouping are tested without a GPU in `src/cables.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, Picture, PictureRequest, WorldRenderer, cables, encode_png, headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, EntityId, Terrain, TerrainSource, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

fn flat() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    (world, hf)
}

/// A yard with two bare entities, `Pole a` at the origin (id 1) and `Pole b` at `b` (id 2), and
/// with `cable` a red line from 6 m above the one to 6 m above the other, hanging 1.5 m.
fn yard(b: [f64; 3], cable: bool) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    for (name, at) in [("Pole a", [0.0, 0.0, 0.0]), ("Pole b", b)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                ..EntityDraft::default()
            })
            .unwrap();
    }
    if cable {
        let component: Component = serde_json::from_value(serde_json::json!({
            "type": "cable",
            "from_entity": 1,
            "from": [0, 6, 0],
            "to_entity": 2,
            "to": [0, 6, 0],
            "sag_m": 1.5,
            "radius_m": 0.15,
            "color": [1, 0, 0],
        }))
        .unwrap();
        world
            .add_entity(EntityDraft {
                name: "Line".into(),
                position: [4.0, 0.0, 0.0],
                components: vec![component],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world.validate().unwrap();
    (world, hf)
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(name),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

/// How many pixels are red (far more red than green): the cable's colour, nowhere else.
fn red(p: &[u8]) -> usize {
    red_by(p.as_chunks::<4>().0.iter())
}

/// How many of these pixels are red.
fn red_by<'a>(pixels: impl Iterator<Item = &'a [u8; 4]>) -> usize {
    pixels
        .filter(|px| f64::from(px[0]) > 1.6 * f64::from(px[1]) + 25.0)
        .count()
}

/// The red pixels left and right of the picture's middle column.
fn red_halves(p: &Picture) -> (usize, usize) {
    let (w, half) = (p.width as usize, p.width as usize / 2);
    let mut left = 0;
    let mut right = 0;
    for row in p.rgba.as_chunks::<4>().0.chunks_exact(w) {
        left += red_by(row[..half].iter());
        right += red_by(row[half..].iter());
    }
    (left, right)
}

/// The camera: 14 m south of the cable, looking at its middle (x = 4, y = 5).
const CAMERA: Camera = Camera {
    position: [4.0, 5.0, 14.0],
    target: [4.0, 5.0, 0.0],
    fov_y_deg: 55.0,
};

#[test]
fn a_cable_is_drawn_as_a_tube_and_follows_its_end_without_a_rebuild() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // Without the cable: nothing red.
    let (bare, hf) = yard([8.0, 0.0, 0.0], false);
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let without = picture(&mut r, CAMERA);
    assert_eq!(red(&without.rgba), 0);

    // With it: a red band from x = 0 to x = 8, the same on the left of the picture as on the
    // right (the camera looks at its middle).
    let (mut world, hf) = yard([8.0, 0.0, 0.0], true);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let drawn = picture(&mut r, CAMERA);
    save("render-cables.png", &drawn);
    // A close-up of its lowest piece, to look at the tube by (no assertion: a picture).
    save(
        "render-cables-close.png",
        &picture(
            &mut r,
            Camera {
                position: [4.0, 4.6, 1.2],
                target: [4.0, 4.5, 0.0],
                fov_y_deg: 55.0,
            },
        ),
    );
    let (left, right) = red_halves(&drawn);
    assert!(
        left > 150 && right > 150,
        "left {left}, right {right}: the cable is not drawn"
    );
    assert!(
        (left as f64 / right as f64 - 1.0).abs() < 0.25,
        "left {left}, right {right}: not the middle of the cable"
    );
    // The cable is 24 pieces of a tube of 32 triangles, all in view: the triangles it adds.
    assert_eq!(
        drawn.stats.forward_triangles - without.stats.forward_triangles,
        (cables::SEGMENTS * cables::TUBE_TRIANGLES) as u64,
        "triangles the cable adds"
    );

    // The end's entity moves west (bare: nothing of it is drawn, so nothing is rebuilt), and
    // the cable follows: now from x = 0 to x = -4, all of it left of the middle.
    let builds = r.rebuild_count();
    world
        .place_entity(EntityId(2), [-4.0, 0.0, 0.0], 0.0)
        .unwrap();
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), builds, "a moved end is not a rebuild");
    let moved = picture(&mut r, CAMERA);
    save("render-cables-moved.png", &moved);
    let (left, right) = red_halves(&moved);
    assert!(
        left > 100 && right * 10 < left,
        "left {left}, right {right}: the cable did not follow its end"
    );

    // The end's entity is gone: the cable is not drawn, and the renderer says why. A bare
    // entity is not drawn either, so this is still no rebuild.
    world.remove_entity(EntityId(2));
    let problems = r.sync(&world, Some(&hf));
    assert_eq!(r.rebuild_count(), builds);
    assert_eq!(
        problems,
        vec![
            "Cable 3 (\"Line\") is not drawn: entity 2, where it ends, is not in the world; \
             aim it at an entity that exists with entity.set_component {type: \"cable\"}, or \
             remove it with entity.remove_component {type: \"cable\"}."
        ]
    );
    let gone = picture(&mut r, CAMERA);
    save("render-cables-end-gone.png", &gone);
    assert_eq!(red(&gone.rgba), 0, "a cable without its end is not drawn");
}

/// How many pixels are blue (far more blue than red and than green): the blue wire's colour,
/// which the sky is not.
fn blue(p: &[u8]) -> usize {
    p.as_chunks::<4>()
        .0
        .iter()
        .filter(|px| {
            let (r, g, b) = (f64::from(px[0]), f64::from(px[1]), f64::from(px[2]));
            b > 1.6 * r + 25.0 && b > 1.6 * g + 25.0
        })
        .count()
}

/// Two poles 10 m apart with three wires between them, in three colours and at two heights,
/// seen from 7 m: the picture is for looking at; the counts only say that the wires of a
/// colour are there (the thin dark one is under two pixels wide and is not counted).
#[test]
fn three_wires_between_two_poles_are_drawn_in_their_colours() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    let poles: Vec<EntityId> = [10.0, 20.0]
        .into_iter()
        .map(|x| {
            world
                .add_entity(EntityDraft {
                    name: "Pole".into(),
                    position: [x, 0.0, 0.0],
                    components: vec![Component::Shape(gamecraft_world::Shape {
                        kind: gamecraft_world::ShapeKind::Cylinder,
                        size: [0.3, 8.0, 0.3],
                        color: [0.35, 0.28, 0.2],
                        ..Default::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect();
    let (a, b) = (poles[0], poles[1]);
    for (name, y, z, sag_m, radius_m, color) in [
        ("Top", 7.9, 0.0, 0.8, 0.06, [0.8, 0.05, 0.05]),
        ("Left", 7.3, -0.6, 1.4, 0.06, [0.1, 0.2, 0.9]),
        ("Right", 7.3, 0.6, 1.4, 0.03, [0.05, 0.05, 0.05]),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [15.0, 0.0, 0.0],
                components: vec![Component::Cable(gamecraft_world::Cable {
                    from_entity: Some(a),
                    from: [0.0, y, z],
                    to_entity: Some(b),
                    to: [0.0, y, z],
                    sag_m,
                    radius_m,
                    color,
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world.validate().unwrap();
    let problems = r.sync(&world, Some(&hf));
    assert_eq!(problems, Vec::<String>::new(), "{problems:?}");
    let camera = Camera {
        position: [15.0, 4.5, 7.0],
        target: [15.0, 7.0, 0.0],
        fov_y_deg: 60.0,
    };
    let p = picture(&mut r, camera);
    save("render-cables-poles.png", &p);
    assert!(red(&p.rgba) > 30, "the red wire: {}", red(&p.rgba));
    assert!(blue(&p.rgba) > 30, "the blue wire: {}", blue(&p.rgba));
}
