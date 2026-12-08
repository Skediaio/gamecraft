//! Sheets on a real GPU: a tile map on the ground and flat sprites beside it are seen from
//! above, a wall of tiles and standing sprites from the side, and every cell and every sprite
//! is the colour of its frame, with the transparent corner of a frame showing what is behind
//! and a flip moving it; a box in front hides a sprite (depth-tested against the scene). A
//! changed cell costs its chunk of the map one write and no rebuild, a sprite follows its
//! entity, a flip-book steps through its frames with the picture's clock, and a sheet's image
//! that is missing or broken is a problem line, never a crash; nothing is left behind. The
//! GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The first two
//! tests write `out/sprites2d-<view>.png` for a person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, HeightField, Shape, ShapeKind, Sheet, Sprite,
    SpriteAlpha, SpriteFacing, SpriteFilter, Terrain, TerrainSource, TileMap, TilePlane, World,
};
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

const W: u32 = 480;
const H: u32 = 360;
const IMAGE: &str = "sprites/town.png";

/// The eight frames' colours, in order: red, green, blue, yellow, magenta, cyan, white, orange.
const COLOURS: [[u8; 3]; 8] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
    [255, 128, 0],
];

/// A flat world of 400 m at noon, and its height field.
fn flat() -> (World, HeightField) {
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m: 400.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    (world, hf)
}

fn sheet() -> Sheet {
    Sheet::new(IMAGE, [4, 2])
}

fn add(world: &mut World, name: &str, at: [f64; 3], components: Vec<Component>) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

fn tile_map(plane: TilePlane, cells: [u32; 2], cell_m: [f64; 2], tiles: Vec<i32>) -> Component {
    Component::TileMap(TileMap::new("town", plane, cells, cell_m, tiles))
}

/// A ground map of 4 x 3 cells a metre, row-major frames, a centimetre over the ground.
fn ground() -> Component {
    tile_map(
        TilePlane::Ground,
        [4, 3],
        [1.0, 1.0],
        (0..12).map(|i| i % 8).collect(),
    )
}

/// A sheet of 64 x 32 pixels cut into 4 x 2 frames of 16 px: each frame one colour, with a
/// transparent 4 x 4 corner at its top-left.
fn sheet_png() -> Vec<u8> {
    sheet_of(COLOURS)
}

/// The same sheet with other colours for its frames.
fn sheet_of(colours: [[u8; 3]; 8]) -> Vec<u8> {
    let (side_x, side_y, cell) = (64u32, 32u32, 16u32);
    let mut px = vec![0u8; (side_x * side_y * 4) as usize];
    for frame in 0..8u32 {
        let (c, r) = (frame % 4, frame / 4);
        for y in 0..cell {
            for x in 0..cell {
                let at = (((r * cell + y) * side_x + c * cell + x) * 4) as usize;
                let clear = x < 4 && y < 4;
                let [red, g, b] = colours[frame as usize];
                px[at..at + 4].copy_from_slice(&[red, g, b, if clear { 0 } else { 255 }]);
            }
        }
    }
    encode_png(&px, side_x, side_y).unwrap()
}

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
        time_s,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// A picture of `world` after one warm-up picture (the first after a sync differs from the
/// next ones: the environment settles). A problem line about a sheet fails the test.
fn settled(r: &mut WorldRenderer, world: &World, hf: &HeightField, camera: Camera) -> Picture {
    let problems = r.sync(world, Some(hf));
    assert!(
        !problems
            .iter()
            .any(|p| p.contains("sheet") || p.contains("sprite")),
        "unexpected sheet problems: {problems:?}"
    );
    let _ = picture(r, camera, 0.0);
    picture(r, camera, 0.0)
}

/// Where a world point lands in the picture (x, y in pixels), through the camera's own
/// projection.
fn at(camera: &Camera, point: [f64; 3]) -> (usize, usize) {
    let [x, y] = camera
        .project(point, f64::from(W) / f64::from(H))
        .unwrap_or_else(|| panic!("{point:?} is not in front of the camera"));
    (
        ((x + 1.0) * 0.5 * f64::from(W)).round() as usize,
        ((1.0 - y) * 0.5 * f64::from(H)).round() as usize,
    )
}

/// The pixel at (x, y) and the one pixel around it on each side that differs least from
/// `want` (an edge of a quad lands between pixels).
fn pixel(p: &Picture, x: usize, y: usize, want: [u8; 3]) -> [u8; 3] {
    let read = |x: usize, y: usize| -> [u8; 3] {
        let at = ((y.min(H as usize - 1) * W as usize) + x.min(W as usize - 1)) * 4;
        [p.rgba[at], p.rgba[at + 1], p.rgba[at + 2]]
    };
    let best = |a: [u8; 3], b: [u8; 3]| {
        let d = |c: [u8; 3]| off(c, want);
        if d(a) <= d(b) { a } else { b }
    };
    let mut found = read(x, y);
    for (dx, dy) in [(1, 0), (usize::MAX, 0), (0, 1), (0, usize::MAX)] {
        found = best(found, read(x.wrapping_add(dx), y.wrapping_add(dy)));
    }
    found
}

/// The pixel's distance from `colour`, the sum over its channels.
fn off(px: [u8; 3], colour: [u8; 3]) -> u32 {
    (0..3).map(|k| u32::from(px[k].abs_diff(colour[k]))).sum()
}

/// Asserts the pixel at `point` is not frame `frame`'s colour (an empty cell, a frame's clear
/// corner): what lies behind shows.
fn hides_frame(p: &Picture, camera: &Camera, point: [f64; 3], frame: usize, what: &str) {
    let (x, y) = at(camera, point);
    let px = pixel(p, x, y, COLOURS[frame]);
    assert!(
        off(px, COLOURS[frame]) > 90,
        "{what} at pixel ({x}, {y}) is {px:?}, the colour of frame {frame}",
    );
}

/// Asserts the pixel at `point` is its frame's `colour`: a picture shows a sheet in its own
/// colours.
fn shows(p: &Picture, camera: &Camera, point: [f64; 3], frame: usize, what: &str) {
    let (x, y) = at(camera, point);
    let px = pixel(p, x, y, COLOURS[frame]);
    assert!(
        off(px, COLOURS[frame]) <= 36,
        "{what} at pixel ({x}, {y}) is {px:?}, not the colour of frame {frame} {:?}",
        COLOURS[frame]
    );
}

/// A camera straight over the origin's surroundings, north up the picture.
fn above() -> Camera {
    Camera {
        position: [5.0, 16.0, 1.5],
        target: [5.0, 0.0, 1.5],
        fov_y_deg: 60.0,
    }
}

/// A camera south of the origin, looking north at what stands between x = -2 and x = 12.
fn side() -> Camera {
    Camera {
        position: [5.0, 1.5, 9.0],
        target: [5.0, 1.5, 0.0],
        fov_y_deg: 60.0,
    }
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The meadow from above: the ground map of 4 x 3 cells at the origin and two flat sprites
/// 2 x 1 m at x = 8 (z = -1 and z = 4), the second one flipped left to right.
fn meadow() -> (World, HeightField) {
    let (mut world, hf) = flat();
    world.sheets.insert("town".into(), sheet());
    add(&mut world, "Ground", [0.0, 0.02, 0.0], vec![ground()]);
    // Lying flat, readable from above with its top to the north: pitched a right angle back.
    let flat = |frame: u32, flip_x: bool| {
        let mut s = Sprite::new("town", frame, [2.0, 1.0]);
        s.flip_x = flip_x;
        s.filter = SpriteFilter::Nearest;
        Component::Sprite(s)
    };
    world
        .add_entity(EntityDraft {
            name: "Stain".into(),
            position: [8.0, 0.02, -1.0],
            pitch_deg: -90.0,
            components: vec![flat(4, false)],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Stain flipped".into(),
            position: [8.0, 0.02, 4.0],
            pitch_deg: -90.0,
            components: vec![flat(5, true)],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// The street from the side: a wall map 4 m wide and 3 m tall standing at the origin (its top
/// 3 m up), a tree card at x = 6 and a sign at x = 9, both 1 x 2 m standing on the ground.
fn street() -> (World, HeightField) {
    let (mut world, hf) = flat();
    world.sheets.insert("town".into(), sheet());
    add(
        &mut world,
        "Facade",
        [0.0, 3.0, 0.0],
        vec![tile_map(
            TilePlane::Wall,
            [4, 3],
            [1.0, 1.0],
            (0..12).map(|i| i % 8).collect(),
        )],
    );
    add(
        &mut world,
        "Tree",
        [6.0, 0.0, 0.0],
        vec![Component::Sprite(
            Sprite::new("town", 6, [1.0, 2.0])
                .standing()
                .facing(SpriteFacing::Cylindrical),
        )],
    );
    let mut sign = Sprite::new("town", 2, [1.0, 2.0]).standing();
    sign.flip_y = true;
    sign.alpha = SpriteAlpha::Cutout;
    add(
        &mut world,
        "Sign",
        [9.0, 0.0, 0.0],
        vec![Component::Sprite(sign)],
    );
    (world, hf)
}

#[test]
fn a_tile_map_on_the_ground_and_flat_sprites_are_seen_from_above_in_their_frames_colours() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(IMAGE, sheet_png());
    let (world, hf) = meadow();
    let cam = above();
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "nothing to say about a world whose sheets are handed over"
    );
    assert_eq!((r.sprite_count(), r.tile_map_count()), (2, 1));
    let p = settled(&mut r, &world, &hf, cam);
    // Every cell of the ground map: the colour of its frame, a metre apart.
    for row in 0..3 {
        for column in 0..4 {
            let frame = (row * 4 + column) % 8;
            shows(
                &p,
                &cam,
                [column as f64 + 0.5, 0.02, row as f64 + 0.5],
                frame,
                &format!("cell ({column}, {row})"),
            );
        }
    }
    // An empty cell shows the ground, not a frame.
    let mut empty = world.clone();
    let ground = empty
        .entities()
        .find(|e| e.name == "Ground")
        .map(|e| e.id)
        .unwrap();
    empty
        .entity_mut(ground)
        .unwrap()
        .tile_map_mut()
        .unwrap()
        .tiles[5] = -1;
    let q = settled(&mut r, &empty, &hf, cam);
    let (x, y) = at(&cam, [1.5, 0.02, 1.5]);
    assert!(
        off(pixel(&q, x, y, COLOURS[5]), COLOURS[5]) > 90,
        "an empty cell still shows a frame: {:?}",
        pixel(&q, x, y, COLOURS[5])
    );
    // The two flat sprites: magenta and cyan, and the transparent corner of the frame at
    // the top left of the first (north-west), at the top right of the flipped one.
    shows(&p, &cam, [8.0, 0.02, -1.0], 4, "the stain");
    shows(
        &p,
        &cam,
        [7.75, 0.02, -1.0],
        4,
        "the stain, under its clear corner",
    );
    let (x, y) = at(&cam, [7.25, 0.02, -1.375]);
    let corner = pixel(&p, x, y, COLOURS[4]);
    assert!(
        off(corner, COLOURS[4]) > 90,
        "the frame's transparent corner is drawn: {corner:?}"
    );
    // One width of the image to the east of that corner, the flipped one is clear too.
    let (x, y) = at(&cam, [8.75, 0.02, 3.625]);
    let corner = pixel(&p, x, y, COLOURS[5]);
    assert!(
        off(corner, COLOURS[5]) > 90,
        "the flipped frame's corner is drawn: {corner:?}"
    );
    shows(&p, &cam, [8.0, 0.02, 4.0], 5, "the flipped stain");
    shows(
        &p,
        &cam,
        [7.25, 0.02, 3.625],
        5,
        "the flipped stain, under its clear corner",
    );
    save("sprites2d-topdown.png", &p);
}

#[test]
fn a_wall_of_tiles_and_standing_sprites_are_seen_from_the_side_and_a_box_hides_a_sprite() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(IMAGE, sheet_png());
    let (mut world, hf) = street();
    let cam = side();
    let p = settled(&mut r, &world, &hf, cam);
    assert_eq!((r.sprite_count(), r.tile_map_count()), (2, 1));
    // The wall: columns to +x, rows down from 3 m.
    for row in 0..3 {
        for column in 0..4 {
            let frame = (row * 4 + column) % 8;
            shows(
                &p,
                &cam,
                [column as f64 + 0.5, 3.0 - row as f64 - 0.5, 0.0],
                frame,
                &format!("wall cell ({column}, {row})"),
            );
        }
    }
    // The tree card, white, its corner clear at its top left; the sign, blue and cut out,
    // its corner at its bottom left (flipped top to bottom).
    shows(&p, &cam, [6.0, 1.0, 0.0], 6, "the tree");
    let (x, y) = at(&cam, [5.625, 1.875, 0.0]);
    let corner = pixel(&p, x, y, COLOURS[6]);
    assert!(
        off(corner, COLOURS[6]) > 90,
        "the tree's corner is drawn: {corner:?}"
    );
    shows(&p, &cam, [9.0, 1.0, 0.0], 2, "the sign");
    let (x, y) = at(&cam, [8.625, 0.125, 0.0]);
    let corner = pixel(&p, x, y, COLOURS[2]);
    assert!(
        off(corner, COLOURS[2]) > 90,
        "the sign's corner is drawn: {corner:?}"
    );
    save("sprites2d-side.png", &p);
    // A box between the camera and the tree hides it: the sprites are depth-tested against
    // the scene.
    let screen = add(
        &mut world,
        "Screen",
        [6.0, 1.0, 0.5],
        vec![Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [1.6, 2.4, 0.2],
            color: [0.5, 0.5, 0.5],
            solid: true,
            ..Shape::default()
        })],
    );
    let q = settled(&mut r, &world, &hf, cam);
    let (x, y) = at(&cam, [6.0, 1.0, 0.0]);
    let hidden = pixel(&q, x, y, [128, 128, 128]);
    assert!(
        off(hidden, COLOURS[6]) > 120,
        "the tree is drawn over the box in front of it: {hidden:?}"
    );
    // And the tree is back when the box goes.
    world.remove_entity(screen);
    let q = settled(&mut r, &world, &hf, cam);
    shows(&q, &cam, [6.0, 1.0, 0.0], 6, "the tree again");
}

#[test]
fn a_hidden_sprite_or_map_leaves_the_picture_and_comes_back_without_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(IMAGE, sheet_png());
    let (mut world, hf) = street();
    let cam = side();
    let p = settled(&mut r, &world, &hf, cam);
    assert_eq!((r.sprite_count(), r.tile_map_count()), (2, 1));
    shows(&p, &cam, [9.0, 1.0, 0.0], 2, "the sign");
    shows(&p, &cam, [1.5, 2.5, 0.0], 1, "the wall's cell (1, 0)");

    // Hidden (what entity.set with visible: false does): gone from the picture and the count,
    // and nothing else is placed again.
    let (facade, sign) = (world.find("Facade").unwrap(), world.find("Sign").unwrap());
    world
        .entity_mut(sign)
        .unwrap()
        .sprite_mut()
        .unwrap()
        .visible = false;
    world
        .entity_mut(facade)
        .unwrap()
        .tile_map_mut()
        .unwrap()
        .visible = false;
    let builds = r.rebuild_count();
    let (writes, _) = r.tile_uploads();
    let q = settled(&mut r, &world, &hf, cam);
    assert_eq!(
        r.rebuild_count(),
        builds,
        "hiding a picture rebuilds nothing"
    );
    assert_eq!(r.tile_uploads().0, writes, "hiding a map writes no tiles");
    assert_eq!((r.sprite_count(), r.tile_map_count()), (1, 0));
    hides_frame(&q, &cam, [9.0, 1.0, 0.0], 2, "the hidden sign");
    hides_frame(
        &q,
        &cam,
        [1.5, 2.5, 0.0],
        1,
        "the hidden wall's cell (1, 0)",
    );
    shows(&q, &cam, [6.0, 1.0, 0.0], 6, "the tree, still drawn");

    // Shown again: both are back where they were.
    world
        .entity_mut(sign)
        .unwrap()
        .sprite_mut()
        .unwrap()
        .visible = true;
    world
        .entity_mut(facade)
        .unwrap()
        .tile_map_mut()
        .unwrap()
        .visible = true;
    let q = settled(&mut r, &world, &hf, cam);
    assert_eq!((r.sprite_count(), r.tile_map_count()), (2, 1));
    shows(&q, &cam, [9.0, 1.0, 0.0], 2, "the sign again");
    shows(&q, &cam, [1.5, 2.5, 0.0], 1, "the wall's cell (1, 0) again");
}

#[test]
fn a_changed_cell_costs_its_chunk_one_write_and_no_rebuild_and_a_sprite_follows_its_entity() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(IMAGE, sheet_png());
    // A map of 70 x 70 cells: four chunks of 64 x 64.
    let (mut world, hf) = flat();
    world.sheets.insert("town".into(), sheet());
    let map = add(
        &mut world,
        "Field",
        [0.0, 0.02, 0.0],
        vec![tile_map(
            TilePlane::Ground,
            [70, 70],
            [0.5, 0.5],
            vec![0; 70 * 70],
        )],
    );
    let cam = above();
    let _ = settled(&mut r, &world, &hf, cam);
    assert_eq!(r.tile_map_count(), 1);
    let (writes, _) = r.tile_uploads();
    assert_eq!(
        writes, 1,
        "a map's first upload is one write, whatever its chunks"
    );
    let builds = r.rebuild_count();
    // Two cells of the first chunk, one of the chunk east of it and one of the chunk south
    // of it: three writes, no rebuild.
    {
        let tiles = &mut world.entity_mut(map).unwrap().tile_map_mut().unwrap().tiles;
        for index in [0usize, 1, 69, 70 * 69] {
            tiles[index] = 3;
        }
    }
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), builds, "a changed cell rebuilds nothing");
    let p = picture(&mut r, cam, 0.0);
    assert_eq!(r.tile_uploads().0, writes + 3, "a write per chunk changed");
    shows(&p, &cam, [0.25, 0.02, 0.25], 3, "cell (0, 0)");
    // The cells of the two other chunks, each under a camera of its own.
    let over = |at: [f64; 3]| Camera {
        position: [at[0], 16.0, at[2]],
        target: [at[0], 0.0, at[2]],
        fov_y_deg: 60.0,
    };
    let east = over([34.75, 0.0, 0.25]);
    let p = picture(&mut r, east, 0.0);
    shows(&p, &east, [34.75, 0.02, 0.25], 3, "cell (69, 0)");
    hides_frame(&p, &east, [33.25, 0.02, 0.25], 3, "cell (66, 0), untouched");
    let south = over([0.25, 0.0, 34.75]);
    let p = picture(&mut r, south, 0.0);
    shows(&p, &south, [0.25, 0.02, 34.75], 3, "cell (0, 69)");
    let _ = picture(&mut r, cam, 0.0);
    // The same tiles again: nothing is written.
    r.sync(&world, Some(&hf));
    let _ = picture(&mut r, cam, 0.0);
    assert_eq!(r.tile_uploads().0, writes + 3);
    // A sprite on a character that walks: it follows between syncs, and nothing is rebuilt.
    let walker = add(
        &mut world,
        "Walker",
        [8.0, 0.0, 1.5],
        vec![
            Component::Character(Character::default()),
            Component::Sprite(
                Sprite::new("town", 1, [2.0, 2.0])
                    .standing()
                    .facing(SpriteFacing::Camera),
            ),
        ],
    );
    // Seen from a camera that looks down at an angle (as a top-down game does), a card that
    // faces the camera stands over the map: 2 x 2 m, its bottom at the walker's feet, so the
    // point 0.7 m east of the walker and a metre up is on it, clear of the capsule.
    let walk_cam = Camera {
        position: [10.0, 10.0, 16.0],
        target: [10.0, 0.0, 1.5],
        fov_y_deg: 60.0,
    };
    let p = settled(&mut r, &world, &hf, walk_cam);
    assert_eq!(r.sprite_count(), 1);
    let (x, y) = at(&walk_cam, [8.7, 1.0, 1.5]);
    let px = pixel(&p, x, y, COLOURS[1]);
    assert!(off(px, COLOURS[1]) <= 36, "the walker's sprite: {px:?}");
    world.entity_mut(walker).unwrap().position = [12.0, 0.0, 1.5];
    let builds = r.rebuild_count();
    let q = settled(&mut r, &world, &hf, walk_cam);
    assert_eq!(
        r.rebuild_count(),
        builds,
        "a walking character rebuilds nothing"
    );
    assert_eq!(r.tile_uploads().0, writes + 3, "a walk writes no tiles");
    let (x, y) = at(&walk_cam, [12.7, 1.0, 1.5]);
    let px = pixel(&q, x, y, COLOURS[1]);
    assert!(
        off(px, COLOURS[1]) <= 36,
        "the walker's sprite followed: {px:?}"
    );
    let (x, y) = at(&walk_cam, [8.7, 1.0, 1.5]);
    assert!(
        off(pixel(&q, x, y, COLOURS[1]), COLOURS[1]) > 90,
        "the sprite is still drawn where the walker was"
    );
    // A picture that is only a picture moves without a rebuild: the sign, a standing card
    // seen from a camera that looks down at it at an angle, and a map whose entity a script
    // slides (a layer of parallax): the map costs one write, nothing is rebuilt.
    let sign = add(
        &mut world,
        "Sign",
        [4.0, 0.0, 8.0],
        vec![Component::Sprite(Sprite::new("town", 6, [1.0, 1.0]))],
    );
    let slide = add(
        &mut world,
        "Slide",
        [10.0, 0.04, 6.0],
        vec![tile_map(TilePlane::Ground, [2, 2], [1.0, 1.0], vec![5; 4])],
    );
    let _ = settled(&mut r, &world, &hf, cam);
    assert_eq!((r.sprite_count(), r.tile_map_count()), (2, 2));
    let slide_cam = Camera {
        position: [5.0, 9.0, 17.0],
        target: [5.0, 0.5, 8.0],
        fov_y_deg: 60.0,
    };
    let p = picture(&mut r, slide_cam, 0.0);
    shows(&p, &slide_cam, [4.0, 0.5, 8.0], 6, "the sign");
    let before = r.tile_uploads().0;
    world.entity_mut(sign).unwrap().position = [6.0, 0.0, 8.0];
    world.entity_mut(slide).unwrap().position = [12.0, 0.04, 6.0];
    let builds = r.rebuild_count();
    let q = settled(&mut r, &world, &hf, slide_cam);
    assert_eq!(
        r.rebuild_count(),
        builds,
        "a picture that moves rebuilds nothing"
    );
    assert_eq!(
        r.tile_uploads().0,
        before + 1,
        "a map that moves is one write"
    );
    shows(&q, &slide_cam, [6.0, 0.5, 8.0], 6, "the sign, moved");
    hides_frame(&q, &slide_cam, [4.0, 0.5, 8.0], 6, "where the sign was");
    let there = over([12.5, 0.0, 6.5]);
    let p = picture(&mut r, there, 0.0);
    shows(&p, &there, [12.5, 0.04, 6.5], 5, "the slid map");
}

#[test]
fn a_flip_book_steps_through_its_frames_on_the_clock_of_the_picture() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(IMAGE, sheet_png());
    let (mut world, hf) = flat();
    world.sheets.insert("town".into(), sheet());
    add(
        &mut world,
        "Beacon",
        [0.0, 1.0, 0.0],
        vec![Component::Sprite(
            Sprite::new("town", 0, [2.0, 2.0])
                .facing(SpriteFacing::Camera)
                .flip_book(4.0),
        )],
    );
    let cam = side();
    let p = settled(&mut r, &world, &hf, cam);
    let middle = [0.0, 1.0, 0.0];
    shows(&p, &cam, middle, 0, "the beacon at 0 s");
    for (time, frame) in [(0.25, 1), (0.5, 2), (0.75, 3), (1.0, 4), (10.25, 1)] {
        // No sync in between: the clock of the picture alone steps the frames.
        let p = picture(&mut r, cam, time);
        shows(&p, &cam, middle, frame, &format!("the beacon at {time} s"));
    }
    // A still sprite shows its own frame at any clock.
    let beacon = world.entities().find(|e| e.name == "Beacon").unwrap().id;
    world.entity_mut(beacon).unwrap().sprite_mut().unwrap().fps = 0.0;
    let p = settled(&mut r, &world, &hf, cam);
    let p2 = picture(&mut r, cam, 7.5);
    shows(&p, &cam, middle, 0, "the still beacon before");
    shows(&p2, &cam, middle, 0, "the still beacon at 7.5 s");
    // A still sprite shows its own frame, whole: east of its middle is red too (frame 0 has
    // its clear corner in the west), never another frame's colour.
    shows(
        &p2,
        &cam,
        [0.75, 1.0, 0.0],
        0,
        "the still beacon, east of its middle",
    );
}

#[test]
fn a_missing_or_broken_sheet_image_is_a_problem_line_never_a_crash_and_nothing_is_left_behind() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = meadow();
    add(
        &mut world,
        "Tree",
        [12.0, 0.0, 1.5],
        vec![Component::Sprite(
            Sprite::new("town", 1, [1.0, 2.0]).standing(),
        )],
    );
    // Nothing handed: one line, naming the image and how many sprites and maps show it.
    let problems = r.sync(&world, Some(&hf));
    let lines: Vec<&String> = problems
        .iter()
        .filter(|p| p.contains("Sheet image"))
        .collect();
    assert_eq!(lines.len(), 1, "{problems:?}");
    assert!(
        lines[0].contains("`sprites/town.png`")
            && lines[0].contains("3 sprites and 1 tile map")
            && lines[0].contains("not handed"),
        "{}",
        lines[0]
    );
    assert_eq!((r.sprite_count(), r.tile_map_count()), (0, 0));
    let cam = above();
    let p = picture(&mut r, cam, 0.0);
    // Broken bytes: refused by name, still no crash; a cut of a good image never panics.
    r.provide_asset(IMAGE, b"not an image at all".to_vec());
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Sheet image") && p.contains("cannot be read")),
        "{problems:?}"
    );
    assert_eq!((r.sprite_count(), r.tile_map_count()), (0, 0));
    let good = sheet_png();
    for cut in (0..good.len()).step_by(97) {
        r.provide_asset(IMAGE, good[..cut].to_vec());
        let _ = r.sync(&world, Some(&hf));
        let _ = picture(&mut r, cam, 0.0);
    }
    assert!(
        p.problems.iter().any(|m| m.contains("Sheet image")),
        "{:?}",
        p.problems
    );
    // The good image at last: everything draws, nothing left to say.
    r.provide_asset(IMAGE, sheet_png());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!((r.sprite_count(), r.tile_map_count()), (3, 1));
    let p = picture(&mut r, cam, 0.0);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    // Without any of it the scene is as it was.
    let (bare, hf) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    assert_eq!((r.sprite_count(), r.tile_map_count()), (0, 0));
    // A sheet the world does not define: said once by its first entity, nothing drawn, no
    // crash in a picture (the world would not validate; a renderer never panics on one).
    let (mut lost, hf) = flat();
    add(
        &mut lost,
        "Orphan",
        [0.0, 0.0, 0.0],
        vec![
            Component::Sprite(Sprite::new("town", 0, [1.0, 1.0])),
            Component::TileMap(TileMap::empty(
                "town",
                TilePlane::Ground,
                [2, 2],
                [1.0, 1.0],
            )),
        ],
    );
    let problems = r.sync(&lost, Some(&hf));
    let lines: Vec<&String> = problems
        .iter()
        .filter(|p| p.contains("which the world does not define"))
        .collect();
    assert_eq!(lines.len(), 1, "{problems:?}");
    assert!(lines[0].contains("\"town\""), "{}", lines[0]);
    let _ = picture(&mut r, cam, 0.0);
}

#[test]
fn a_sheet_cut_again_or_given_another_image_redraws_what_shows_it_without_an_entity_changing() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(IMAGE, sheet_png());
    let (mut world, hf) = meadow();
    let cam = above();
    let p = settled(&mut r, &world, &hf, cam);
    shows(&p, &cam, [1.5, 0.02, 0.5], 1, "cell (1, 0)");
    // The same image cut into eight frames in one row: each frame half as wide, so cell
    // (1, 0), tile 1, shows the east half of the old first frame: red. No entity changed.
    world
        .sheets
        .insert("town".into(), Sheet::new(IMAGE, [8, 1]));
    let q = settled(&mut r, &world, &hf, cam);
    shows(&q, &cam, [1.5, 0.02, 0.5], 0, "cell (1, 0) after the cut");
    // The same cut, another image with green where there was red: handed over under the
    // same path, it is drawn from the next sync on.
    let mut colours = COLOURS;
    colours[0] = [0, 255, 0];
    r.provide_asset(IMAGE, sheet_of(colours));
    let q = settled(&mut r, &world, &hf, cam);
    shows(
        &q,
        &cam,
        [1.5, 0.02, 0.5],
        1,
        "cell (1, 0) with the other image",
    );
    // Most sprites in a picture: what is over the limit is left out and said (a count of
    // work, so no picture is needed).
    let (mut many, hf) = flat();
    many.sheets.insert("town".into(), sheet());
    for i in 0..(gamecraft_render::MAX_SPRITES + 1) {
        add(
            &mut many,
            &format!("Sprite {i}"),
            [i as f64, 0.0, 0.0],
            vec![Component::Sprite(Sprite::new("town", 0, [0.5, 0.5]))],
        );
    }
    let problems = r.sync(&many, Some(&hf));
    assert!(
        problems.iter().any(|p| p.contains("1 sprite was left out")),
        "{problems:?}"
    );
    assert_eq!(r.sprite_count(), gamecraft_render::MAX_SPRITES);
}
