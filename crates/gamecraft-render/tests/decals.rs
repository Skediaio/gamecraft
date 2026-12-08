//! Decals on a real GPU. A poster on a wall and a stain on the ground are seen from 2 m and
//! from 50 m, the poster also from the side (60 degrees off its normal, from 12 m and 60 m),
//! without fighting the surface they lie on: their pixels are counted against the same decals
//! floated 5 cm off the surface, after one warm-up picture. A decal on a wall is seen at 50,
//! 400 and 1 500 m, blended and cut out, without fighting at any distance and with as many
//! pixels when the camera moves by a centimetre, and at 2 m, from the side, it sits on its wall
//! (its picture is that of a decal lifted a millimetre, not of one floated 5 cm). A moved
//! entity moves its decal, a walking character's too without a rebuild; decals are one item
//! per image, blend, tint and opacity and leave nothing behind; an image that is missing or
//! broken is a problem line, never a crash; a decal is drawn as far as a model of its size; a
//! decal with `repeat_m` repeats its image along a wall's foot, twenty bars where one image
//! stretched would be one. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The first test writes `out/render-decals-<surface>-<distance>m.png`,
//! the second `out/render-decals-<distance>m.png` (the blended and the cut-out decal side by
//! side on a wall 50, 400 and 1 500 m away) and `out/render-decals-edge-2m.png`, the tide mark
//! `out/render-decals-wall-base.png`, the walker `out/render-decals-walker.png`, for a person
//! to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Character, Component, Decal, DecalBlend, EntityDraft, EntityId, HeightField, Shape, ShapeKind,
    Terrain, TerrainSource, World,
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

/// Flat ground of `size_m` metres round the origin at noon, `cell_m` metres a cell, and its
/// height field.
fn flat_of(size_m: f64, cell_m: f64) -> (World, HeightField) {
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m,
        cell_m,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    (world, hf)
}

/// A flat world of 400 m at noon, and its height field.
fn flat() -> (World, HeightField) {
    flat_of(400.0, 2.0)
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

/// A grey wall `size` metres (x, y, z) at (0, 0, 4): the 8 x 4 x 1 one's south face is
/// z = 4.5 (south is +Z), lit at noon.
fn wall_of(size: [f64; 3]) -> Component {
    Component::Shape(Shape {
        visible: true,
        kind: ShapeKind::Box,
        size,
        color: [0.5, 0.5, 0.5],
        solid: true,
        ..Shape::default()
    })
}

/// A grey wall 8 m wide, 4 m tall and 1 m thick at (0, 0, 4): its south face is z = 4.5
/// (south is +Z), lit at noon.
fn wall() -> Component {
    wall_of([8.0, 4.0, 1.0])
}

/// A poster 3 x 3 m centred 2 m up the wall's south face, `lift` metres off it, showing
/// `image`, blended.
fn poster(image: &str, lift: f64) -> Component {
    Component::Decal(
        Decal::new(image, [3.0, 3.0])
            .at([0.0, 2.0, 0.5 + lift])
            .facing([0.0, 0.0, 1.0]),
    )
}

/// A stain `side` metres square on the ground at the entity's position, `lift` metres above
/// it, showing `image`, cut out.
fn stain(image: &str, side: f64) -> Component {
    let mut d = Decal::new(image, [side, side]);
    d.blend = DecalBlend::Cutout;
    Component::Decal(d)
}

/// The stain with its centre `lift` metres above the ground.
fn stain_lifted(component: Component, lift: f64) -> Component {
    let Component::Decal(mut d) = component else {
        return component;
    };
    d.offset[1] += lift;
    Component::Decal(d)
}

/// How far the control decal floats off its surface: far enough to never fight it at the
/// distances tested (the most it needs there is 2.2 cm), near enough to cover the same pixels
/// (5 % more at 2 m, 0.2 % at 50 m).
const FLOAT_M: f64 = 0.05;

/// A PNG of `side` pixels: magenta with a soft-edged disc (opaque to 20/64 of the side from
/// the centre, half-transparent to 24/64, clear beyond it).
fn poster_png(side: u32) -> Vec<u8> {
    let mut px = vec![0u8; (side * side * 4) as usize];
    let c = f64::from(side) / 2.0;
    let unit = f64::from(side) / 64.0;
    for y in 0..side {
        for x in 0..side {
            let dx = f64::from(x) + 0.5 - c;
            let dy = f64::from(y) + 0.5 - c;
            let r = (dx * dx + dy * dy).sqrt();
            let alpha = if r <= 20.0 * unit {
                255
            } else if r <= 24.0 * unit {
                128
            } else {
                0
            };
            let at = ((y * side + x) * 4) as usize;
            px[at..at + 4].copy_from_slice(&[255, 0, 255, alpha]);
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// A PNG of `side` pixels: red in a centred square of 40/64 of the side, clear around it.
fn stain_png(side: u32) -> Vec<u8> {
    let mut px = vec![0u8; (side * side * 4) as usize];
    let lo = side * 12 / 64;
    let hi = side * 52 / 64;
    for y in lo..hi {
        for x in lo..hi {
            let at = ((y * side + x) * 4) as usize;
            px[at..at + 4].copy_from_slice(&[255, 24, 24, 255]);
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// A PNG of `side` pixels for a tide mark: red in a vertical bar from 24/64 to 40/64 of the
/// width (its middle quarter) over the full height, clear elsewhere. Tiled every 2 m along a
/// wall's foot, it is a red bar 0.5 m wide every 2 m.
fn tide_png(side: u32) -> Vec<u8> {
    let mut px = vec![0u8; (side * side * 4) as usize];
    let lo = side * 24 / 64;
    let hi = side * 40 / 64;
    for y in 0..side {
        for x in lo..hi {
            let at = ((y * side + x) * 4) as usize;
            px[at..at + 4].copy_from_slice(&[255, 24, 24, 255]);
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// How many runs of at least `least` changed pixels `picture` has against `reference` along
/// its row `y`, and how many changed pixels the row holds.
fn runs_along(picture: &Picture, reference: &Picture, y: usize, least: usize) -> (usize, usize) {
    let row = |p: &Picture| -> Vec<bool> {
        p.rgba
            .as_chunks::<4>()
            .0
            .chunks(p.width as usize)
            .nth(y)
            .unwrap()
            .iter()
            .zip(
                reference
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .chunks(p.width as usize)
                    .nth(y)
                    .unwrap(),
            )
            .map(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 12))
            .collect()
    };
    let (mut runs, mut changed, mut run, mut in_run) = (0, 0, 0, false);
    for on in row(picture) {
        if on {
            changed += 1;
            run += 1;
            in_run = true;
        } else if in_run {
            if run >= least {
                runs += 1;
            }
            run = 0;
            in_run = false;
        }
    }
    if in_run && run >= least {
        runs += 1;
    }
    (runs, changed)
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    picture_size(r, camera, (W, H))
}

/// A picture of `world` after one warm-up picture (the first after a sync differs from the
/// next ones: the environment settles), 480 by 360. A problem line about a decal fails the
/// test.
fn settled(r: &mut WorldRenderer, world: &World, hf: &HeightField, camera: Camera) -> Picture {
    settled_size(r, world, hf, camera, (W, H))
}

/// [`settled`] of a picture of `size`.
fn settled_size(
    r: &mut WorldRenderer,
    world: &World,
    hf: &HeightField,
    camera: Camera,
    size: (u32, u32),
) -> Picture {
    let problems = r.sync(world, Some(hf));
    assert!(
        !problems.iter().any(|p| p.contains("ecal")),
        "unexpected decal problems: {problems:?}"
    );
    let _ = picture_size(r, camera, size);
    picture_size(r, camera, size)
}

fn picture_size(r: &mut WorldRenderer, camera: Camera, size: (u32, u32)) -> Picture {
    r.render(&PictureRequest {
        width: size.0,
        height: size.1,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

fn changed(a: &Picture, b: &Picture, threshold: u8) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold))
        .count()
}

#[derive(Clone, Copy, Debug)]
enum Surface {
    /// The poster on the wall, face-on.
    Wall,
    /// The same poster seen from the side, 60 degrees off its normal.
    WallOblique,
    /// The stain on the ground.
    Ground,
}

impl Surface {
    fn name(self) -> &'static str {
        match self {
            Surface::Wall => "wall",
            Surface::WallOblique => "wall-oblique",
            Surface::Ground => "ground",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DecalState {
    /// No decal: the reference.
    Absent,
    /// On its surface, lifted by the renderer's rule.
    OnSurface,
    /// The same decal floated [`FLOAT_M`] off its surface: the control.
    Floated,
}

/// The yard for `surface`, its decal in `state`. Its height field.
fn yard(surface: Surface, state: DecalState) -> (World, HeightField) {
    let (mut world, hf) = flat();
    let lift = if state == DecalState::Floated {
        FLOAT_M
    } else {
        0.0
    };
    match surface {
        Surface::Wall | Surface::WallOblique => {
            add(&mut world, "Wall", [0.0, 0.0, 4.0], vec![wall()]);
            if state != DecalState::Absent {
                add(
                    &mut world,
                    "Poster",
                    [0.0, 0.0, 4.0],
                    vec![poster("decals/poster.png", lift)],
                );
            }
        }
        Surface::Ground => {
            if state != DecalState::Absent {
                add(
                    &mut world,
                    "Stain",
                    [30.0, 0.0, 0.0],
                    vec![stain_lifted(stain("decals/stain.png", 4.0), lift)],
                );
            }
        }
    }
    (world, hf)
}

/// A camera `distance` metres from the decal of `surface`: south of the wall and face-on to
/// the poster, or 60 degrees off to its east and a little above it, and looking down at 45
/// degrees at the stain.
fn camera(surface: Surface, distance: f64) -> Camera {
    match surface {
        Surface::Wall => Camera {
            position: [0.0, 2.0, 4.5 + distance],
            target: [0.0, 2.0, 4.5],
            fov_y_deg: 60.0,
        },
        Surface::WallOblique => Camera {
            position: [
                distance * 0.866,
                2.0 + distance * 0.15,
                4.5 + distance * 0.5,
            ],
            target: [0.0, 2.0, 4.5],
            fov_y_deg: 60.0,
        },
        Surface::Ground => Camera {
            position: [
                30.0,
                distance * std::f64::consts::FRAC_1_SQRT_2,
                -distance * std::f64::consts::FRAC_1_SQRT_2,
            ],
            target: [30.0, 0.0, 0.0],
            fov_y_deg: 60.0,
        },
    }
}

/// A grey wall 100 m wide, 60 m tall and 0.2 m thick at (0, 0, 1500): its south face is
/// z = 1500.1. Thin on purpose: the scene's box ends at an entity's position, not at its
/// footprint (`camera::world_bounds`), so an eye in front of a thick wall is half its thickness
/// outside the scene and its near plane is half that distance, which would cut the wall out of
/// the picture taken from 2 m (`camera.rs`, `NEAR_APPROACH_SHARE`). With this wall that eye is
/// 1.1 m outside the scene (a near plane of 0.55 m) and the nearest part of the wall it sees is
/// 1.08 m away.
const FAR_WALL: [f64; 3] = [100.0, 60.0, 0.2];
const FAR_FACE_Z: f64 = 1500.1;
/// How far up the far wall the posters' centres are, how far either side of the middle each
/// stands, and their side: 40 m square, so that one is drawn until 13 km (its diagonal spans
/// four pixels of the reference view from there).
const FAR_POSTER_Y: f64 = 30.0;
const FAR_POSTER_X: f64 = 25.0;
const FAR_POSTER_SIDE: f64 = 40.0;

/// A 2.4 km world at noon with the far wall in it, and its height field.
fn far_yard() -> (World, HeightField) {
    let (mut world, hf) = flat_of(2400.0, 12.0);
    add(
        &mut world,
        "Wall",
        [0.0, 0.0, 1500.0],
        vec![wall_of(FAR_WALL)],
    );
    (world, hf)
}

/// The far wall with two `FAR_POSTER_SIDE` square decals on its south face, `lift` metres off
/// it, showing `decals/poster.png`: one blended (alpha), left of the middle, and one cut out,
/// right of it. Each is its own item (another blend), and a picture counts them apart: the
/// left half of the picture is the blended one's, the right half the cut-out one's.
fn far_world(lift: f64) -> (World, HeightField) {
    let (mut world, hf) = far_yard();
    for (name, x, blend) in [
        ("Poster", -FAR_POSTER_X, DecalBlend::Alpha),
        ("Poster cut out", FAR_POSTER_X, DecalBlend::Cutout),
    ] {
        let mut d = Decal::new("decals/poster.png", [FAR_POSTER_SIDE, FAR_POSTER_SIDE]);
        d.blend = blend;
        d.offset = [x, FAR_POSTER_Y, FAR_WALL[2] / 2.0 + lift];
        d.normal = [0.0, 0.0, 1.0];
        add(
            &mut world,
            name,
            [0.0, 0.0, 1500.0],
            vec![Component::Decal(d)],
        );
    }
    (world, hf)
}

/// A camera `distance` metres in front of the far wall's face, face-on, aimed at the
/// poster's centre.
fn far_camera(distance: f64) -> Camera {
    Camera {
        position: [0.0, FAR_POSTER_Y, FAR_FACE_Z + distance],
        target: [0.0, FAR_POSTER_Y, FAR_FACE_Z],
        fov_y_deg: 60.0,
    }
}

/// The decals on the far wall, blended and cut out, are seen at 50, 400 and 1 500 m: as many
/// pixels as the same decals floated 5 cm off the wall (they fight nothing), and the same
/// count again with the camera moved by a centimetre (nothing flickers); and at 2 m, from the
/// side, a cut-out one lies on its wall: its edge is where a decal lifted a millimetre has it,
/// not where one floated 5 cm has it. The lift is eight reversed-Z steps of the distance
/// (`decals.rs`): a micrometre at 2 m, 0.7 mm at 1 500 m.
#[test]
fn a_decal_on_a_wall_is_seen_at_50_400_and_1500_m_without_fighting_and_lies_on_it_at_2_m() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("decals/poster.png", poster_png(64));
    let size = (2 * W, 2 * H);
    for distance in [50.0, 400.0, 1500.0] {
        let cam = far_camera(distance);
        // The wall alone: the reference.
        let (w, hf) = far_yard();
        let reference = settled_size(&mut r, &w, &hf, cam, size);
        let (w, hf) = far_world(0.0);
        let on = settled_size(&mut r, &w, &hf, cam, size);
        // The camera moved by a centimetre: the same count again.
        let moved = picture_size(
            &mut r,
            Camera {
                position: [0.0, FAR_POSTER_Y + 0.01, FAR_FACE_Z + distance],
                target: cam.target,
                fov_y_deg: cam.fov_y_deg,
            },
            size,
        );
        // The control: the same world, the decals floated 5 cm off the wall (which moves
        // nothing face-on but proves each is in view and counted).
        let (w, hf) = far_world(FLOAT_M);
        let floated = settled_size(&mut r, &w, &hf, cam, size);
        let mut counts = Vec::new();
        for half in [Half::Left, Half::Right] {
            let (name, count) = (half.name(), poster_pixels(&on, &reference, half));
            let moved_by = poster_pixels(&moved, &reference, half);
            let off = poster_pixels(&floated, &reference, half);
            println!(
                "{name} at {distance} m: {count} pixels on the wall, {moved_by} with the camera \
                 moved a centimetre, {off} floated 5 cm"
            );
            counts.push(count);
            assert!(
                count >= 40,
                "{name} at {distance} m: only {count} pixels of the decal"
            );
            // A centimetre at 50 m is a two-thousandth of the picture, a fifth of a pixel of
            // 360 lines: the count is the same to within a few edge pixels.
            let wobble = 4 + count / 20;
            assert!(
                moved_by.abs_diff(count) <= wobble,
                "{name} at {distance} m: {count} pixels, {moved_by} with the camera moved a \
                 centimetre: the decal flickers"
            );
            assert!(
                count * 100 >= off * 85,
                "{name} at {distance} m: {count} pixels on the wall against {off} floated off \
                 it: the decal fights the wall"
            );
            assert!(
                count * 100 <= off * 115 + 8,
                "{name} at {distance} m: {count} pixels on the wall against {off} floated off it"
            );
        }
        // Cut out where the blended one was: the disc's opaque core, as many pixels.
        let (blended, cut_out) = (counts[0], counts[1]);
        assert!(
            cut_out * 100 >= blended * 85 && cut_out * 100 <= blended * 115 + 8,
            "{distance} m: {cut_out} pixels cut out against {blended} blended"
        );
        save(&format!("render-decals-{}m.png", distance as u32), &on);
    }
    // At 2 m, 60 degrees off the wall, aimed where the cut-out disc's edge is: the image's ring
    // of half alpha reaches 15 m round x = 25, and the cut falls a texel (0.6 m) inside it, at
    // about x = 10.3. A decal lifted a millimetre gives the picture of the one on the wall
    // (its edge moves by a fifth of a pixel, 4.8 mm being a pixel here), where one floated
    // 5 cm moves it by 18 pixels.
    let edge_x = 10.3;
    let edge = Camera {
        position: [edge_x + 2.0 * 0.866, FAR_POSTER_Y, FAR_FACE_Z + 2.0 * 0.5],
        target: [edge_x, FAR_POSTER_Y, FAR_FACE_Z],
        fov_y_deg: 60.0,
    };
    let (w, hf) = far_world(0.0);
    let on = settled_size(&mut r, &w, &hf, edge, size);
    let (w, hf) = far_world(0.001);
    let millimetre = settled_size(&mut r, &w, &hf, edge, size);
    let (w, hf) = far_world(FLOAT_M);
    let floated = settled_size(&mut r, &w, &hf, edge, size);
    let near = changed(&on, &millimetre, 12);
    let far = changed(&on, &floated, 12);
    println!(
        "2 m, 60 degrees off: {near} pixels differ from a lift of a millimetre, {far} from a \
         float of 5 cm"
    );
    save("render-decals-edge-2m.png", &on);
    assert!(far >= 2000, "{far}: the floated decal shows its float");
    assert!(
        near * 10 <= far,
        "{near} pixels differ from a lift of a millimetre against {far} from a float of 5 cm: \
         the decal floats off its wall"
    );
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

/// The halves of a picture of the far wall: the blended poster's and the cut-out one's.
#[derive(Clone, Copy, Debug)]
enum Half {
    Left,
    Right,
}

impl Half {
    fn name(self) -> &'static str {
        match self {
            Half::Left => "blended",
            Half::Right => "cut out",
        }
    }
}

/// How many pixels of `p` differ from `reference` by more than 12 in a colour channel, in the
/// left or the right half of the picture: what a poster on the far wall shows there.
fn poster_pixels(p: &Picture, reference: &Picture, half: Half) -> usize {
    let w = p.width as usize;
    let (from, to) = match half {
        Half::Left => (0, w / 2),
        Half::Right => (w / 2, w),
    };
    p.rgba
        .as_chunks::<4>()
        .0
        .chunks(w)
        .zip(reference.rgba.as_chunks::<4>().0.chunks(w))
        .map(|(row, other)| {
            row[from..to]
                .iter()
                .zip(&other[from..to])
                .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 12))
                .count()
        })
        .sum()
}

#[test]
fn a_decal_on_a_wall_and_on_the_ground_is_seen_from_near_and_far_without_fighting() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("decals/poster.png", poster_png(64));
    r.provide_asset("decals/stain.png", stain_png(64));
    for (surface, distances) in [
        (Surface::Wall, [2.0, 50.0]),
        (Surface::WallOblique, [12.0, 60.0]),
        (Surface::Ground, [2.0, 50.0]),
    ] {
        for distance in distances {
            let cam = camera(surface, distance);
            let (w, hf) = yard(surface, DecalState::Absent);
            let reference = settled(&mut r, &w, &hf, cam);
            let (w, hf) = yard(surface, DecalState::OnSurface);
            let on = settled(&mut r, &w, &hf, cam);
            let count_on = changed(&reference, &on, 12);
            // The control: the same world, the decal floated off its surface.
            let (w, hf) = yard(surface, DecalState::Floated);
            let floated = settled(&mut r, &w, &hf, cam);
            let count_floated = changed(&reference, &floated, 12);
            println!(
                "{} at {distance} m: {count_on} pixels on the surface, {count_floated} floated \
                 off it",
                surface.name()
            );
            save(
                &format!("render-decals-{}-{}m.png", surface.name(), distance as u32),
                &on,
            );
            assert!(
                count_floated >= 40,
                "{} at {distance} m: only {count_floated} pixels floated",
                surface.name()
            );
            assert!(
                count_on * 100 >= count_floated * 85,
                "{} at {distance} m: {count_on} pixels on the surface against {count_floated} \
                 floated off it: the decal fights the surface it lies on",
                surface.name()
            );
            assert!(
                count_on * 100 <= count_floated * 115 + 8,
                "{} at {distance} m: {count_on} pixels on the surface against {count_floated} \
                 floated off it",
                surface.name()
            );
        }
    }
}

#[test]
fn a_moved_entity_moves_its_decal_and_a_walking_character_s_too_without_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("decals/poster.png", poster_png(64));
    r.provide_asset("decals/stain.png", stain_png(64));
    // A static entity: moving it rebuilds, and the poster is where the entity went.
    let (mut world, hf) = flat();
    add(&mut world, "Wall", [0.0, 0.0, 4.0], vec![wall()]);
    let poster_id = add(
        &mut world,
        "Poster",
        [0.0, 0.0, 4.0],
        vec![poster("decals/poster.png", 0.0)],
    );
    let cam = camera(Surface::Wall, 8.0);
    let before = settled(&mut r, &world, &hf, cam);
    world.entity_mut(poster_id).unwrap().position[0] = 2.0;
    let builds = r.rebuild_count();
    let after = settled(&mut r, &world, &hf, cam);
    assert!(
        r.rebuild_count() > builds,
        "a static entity's move rebuilds"
    );
    let moved = changed(&before, &after, 12);
    assert!(
        moved >= 60,
        "{moved} pixels changed: the poster did not move"
    );
    // A walking character: its stain follows it between syncs, and nothing is rebuilt. The
    // character's own body would move anyway, so each picture is counted against the same
    // character without its stain.
    let (mut world, hf) = flat();
    let walker = add(
        &mut world,
        "Walker",
        [30.0, 0.0, 0.0],
        vec![
            Component::Character(Character::default()),
            stain("decals/stain.png", 2.0),
        ],
    );
    let cam = camera(Surface::Ground, 6.0);
    let _ = settled(&mut r, &world, &hf, cam);
    world.entity_mut(walker).unwrap().position = [30.0, 0.0, -3.0];
    let builds = r.rebuild_count();
    let with = settled(&mut r, &world, &hf, cam);
    assert_eq!(
        r.rebuild_count(),
        builds,
        "a character's walk rebuilds nothing"
    );
    // The same character, moved, without its stain.
    let mut without = world.clone();
    without
        .entity_mut(walker)
        .unwrap()
        .remove_component("decal");
    let bare = settled(&mut r, &without, &hf, cam);
    let followed = changed(&bare, &with, 12);
    assert!(
        followed >= 40,
        "{followed} pixels: the stain did not follow"
    );
    save("render-decals-walker.png", &with);
}

/// A wall 40 m long, 3 m tall and half a metre thick at the origin: its south face is z = 0.25.
fn long_wall() -> Component {
    wall_of([40.0, 3.0, 0.5])
}

/// A tide mark 40 m long and 1 m tall at the foot of the long wall's south face, its image
/// repeated every 2 m along it and once up (`repeat_m`): cut out.
fn tide_mark() -> Component {
    let mut d = Decal::new("decals/tide.png", [40.0, 1.0])
        .at([0.0, 0.5, 0.25])
        .facing([0.0, 0.0, 1.0])
        .tiled([2.0, 1.0]);
    d.blend = DecalBlend::Cutout;
    Component::Decal(d)
}

/// A decal with `repeat_m` repeats its image along the quad: the tide mark shows the image's
/// red bar twenty times along the wall's foot, each where a 2 m repeat puts it, not one bar
/// stretched over 40 m. The same image without a repeat is another item (another mesh) over
/// the same texture; when no decal tiles the image any more it is uploaded again, clamping.
#[test]
fn a_tiled_decal_repeats_its_image_along_a_wall_base() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let size = (960, 480);
    let face_on = Camera {
        position: [0.0, 0.5, 25.0],
        target: [0.0, 0.5, 0.25],
        fov_y_deg: 60.0,
    };
    let (mut bare, hf) = flat();
    add(&mut bare, "Wall", [0.0, 0.0, 0.0], vec![long_wall()]);
    let reference = settled_size(&mut r, &bare, &hf, face_on, size);
    let (mut world, _) = flat();
    add(&mut world, "Wall", [0.0, 0.0, 0.0], vec![long_wall()]);
    add(&mut world, "Tide mark", [0.0, 0.0, 0.0], vec![tide_mark()]);
    r.provide_asset("decals/tide.png", tide_png(64));
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!((r.decal_items(), r.decal_instances()), (1, 1));
    let on = settled_size(&mut r, &world, &hf, face_on, size);
    // The picture's middle row is the band's middle (the camera aims at it). Each bar is
    // 0.5 m wide, 8.4 pixels here (16.8 pixels a metre), every 2 m (34 pixels): twenty runs
    // of 8 to 12 pixels each, bar and anti-aliased edges, 160 to 240 in all. The stretched
    // image would be one run of 168 pixels.
    let (runs, in_the_row) = runs_along(&on, &reference, size.1 as usize / 2, 3);
    println!("tide mark at the foot of the wall: {runs} bars, {in_the_row} pixels in the row");
    assert_eq!(runs, 20, "{in_the_row} changed pixels in the middle row");
    assert!(
        (160..=240).contains(&in_the_row),
        "{in_the_row} pixels in the row"
    );
    let bars = changed(&on, &reference, 12);
    println!("tide mark: {bars} pixels over the band");
    assert!((1800..=3600).contains(&bars), "{bars} pixels over the band");
    save("render-decals-wall-base.png", &on);
    // The same image on a plain stain 2 m square on the ground, not tiled: another item
    // (its mesh shows the image once), the same texture, and the bars are as they were.
    add(
        &mut world,
        "Stain",
        [30.0, 0.0, 0.0],
        vec![Component::Decal(Decal::new("decals/tide.png", [2.0, 2.0]))],
    );
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!((r.decal_items(), r.decal_instances()), (2, 2));
    let both = settled_size(&mut r, &world, &hf, face_on, size);
    assert_eq!(
        runs_along(&both, &reference, size.1 as usize / 2, 3),
        (runs, in_the_row)
    );
    // The tide mark removed: nothing tiles the image, it is uploaded again to clamp, and the
    // stain stays.
    let tide_mark_id = world.entities().find(|e| e.name == "Tide mark").unwrap().id;
    world
        .entity_mut(tide_mark_id)
        .unwrap()
        .remove_component("decal")
        .unwrap();
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!((r.decal_items(), r.decal_instances()), (1, 1));
    let (bare_again, _) = flat();
    assert_eq!(r.sync(&bare_again, Some(&hf)), Vec::<String>::new());
    assert_eq!((r.decal_items(), r.decal_instances()), (0, 0));
}

#[test]
fn decals_are_one_item_per_image_blend_and_tint_and_leave_nothing_behind() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let base = r.item_count();
    // Sixty decals in three groups: image A blended, image A cut out, image B tinted red.
    for i in 0..60 {
        let (x, z) = (
            f64::from(i % 10) * 3.0 - 13.5,
            f64::from(i / 10) * 6.0 - 27.0,
        );
        let component = match i % 4 {
            0..=1 => stain("decals/a.png", 2.0),
            2 => Component::Decal(Decal::new("decals/a.png", [2.0, 2.0])),
            _ => {
                let mut d = Decal::new("decals/b.png", [2.0, 2.0]);
                d.tint = [1.0, 0.2, 0.2];
                Component::Decal(d)
            }
        };
        add(
            &mut world,
            &format!("Decal {i}"),
            [x, 0.0, z],
            vec![component],
        );
    }
    r.provide_asset("decals/a.png", stain_png(32));
    r.provide_asset("decals/b.png", poster_png(32));
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.decal_items(), 3, "one item per image, blend and tint");
    assert_eq!(r.decal_instances(), 60);
    assert_eq!(r.item_count(), base + 3, "three items and nothing else");
    // The same bytes again, and a sync that changes nothing: still three items.
    r.provide_asset("decals/a.png", stain_png(32));
    r.sync(&world, Some(&hf));
    assert_eq!((r.decal_items(), r.item_count()), (3, base + 3));
    let p = picture(
        &mut r,
        Camera {
            position: [0.0, 45.0, -45.0],
            target: [0.0, 0.0, -13.0],
            fov_y_deg: 60.0,
        },
    );
    assert!(p.stats.instances >= 60, "{:?}", p.stats);
    // Without decals the scene is as it was.
    let (bare, hf) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    assert_eq!((r.decal_items(), r.decal_instances()), (0, 0));
    assert_eq!(r.item_count(), base, "nothing is left behind");
}

#[test]
fn a_missing_or_broken_image_is_a_problem_line_never_a_crash() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    add(&mut world, "Wall", [0.0, 0.0, 4.0], vec![wall()]);
    add(
        &mut world,
        "Poster 1",
        [0.0, 0.0, 4.0],
        vec![poster("decals/a.png", 0.0)],
    );
    add(
        &mut world,
        "Poster 2",
        [1.0, 0.0, 4.0],
        vec![poster("decals/a.png", 0.0)],
    );
    add(
        &mut world,
        "Stain",
        [30.0, 0.0, 0.0],
        vec![stain("decals/b.png", 4.0)],
    );
    // Nothing handed: one line per image, naming it, how many decals show it and what to do.
    let problems = r.sync(&world, Some(&hf));
    let lines: Vec<&String> = problems
        .iter()
        .filter(|p| p.contains("Decal image"))
        .collect();
    assert_eq!(lines.len(), 2, "{problems:?}");
    let a = lines.iter().find(|l| l.contains("`decals/a.png`")).unwrap();
    assert!(a.contains("2 decals") && a.contains("not handed"), "{a}");
    let b = lines.iter().find(|l| l.contains("`decals/b.png`")).unwrap();
    assert!(b.contains("1 decal ") && b.contains("not handed"), "{b}");
    assert_eq!(r.decal_items(), 0);
    // Broken bytes: refused by name, still no crash; the other image draws.
    r.provide_asset("decals/a.png", b"not an image at all".to_vec());
    r.provide_asset("decals/b.png", stain_png(32));
    let problems = r.sync(&world, Some(&hf));
    let lines: Vec<&String> = problems
        .iter()
        .filter(|p| p.contains("Decal image"))
        .collect();
    assert_eq!(lines.len(), 1, "{problems:?}");
    assert!(
        lines[0].contains("`decals/a.png`") && lines[0].contains("cannot be read"),
        "{}",
        lines[0]
    );
    assert_eq!(r.decal_items(), 1);
    // A cut of a good image is an error up to its middle, and never a panic anywhere.
    let good = poster_png(32);
    for cut in (0..good.len()).step_by(97) {
        r.provide_asset("decals/a.png", good[..cut].to_vec());
        let problems = r.sync(&world, Some(&hf));
        if cut <= good.len() / 2 {
            assert!(
                problems.iter().any(|p| p.contains("cannot be read")),
                "cut {cut}: {problems:?}"
            );
        }
        let _ = picture(&mut r, camera(Surface::Wall, 12.0));
    }
    // The good image at last: everything draws, nothing left to say.
    r.provide_asset("decals/a.png", poster_png(32));
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.decal_items(), 2);
    let p = picture(&mut r, camera(Surface::Wall, 12.0));
    assert!(p.problems.is_empty(), "{:?}", p.problems);
}

#[test]
fn a_decal_is_drawn_as_far_as_a_model_of_its_size() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("decals/stain.png", stain_png(64));
    // The rule: while the diagonal spans four of 1080 pixels of the reference view. A stain
    // 4 m square is drawn until 1 324 m, one of 60 m until 20 km: the old limit of 200 m is
    // gone for anything that is still something to see.
    let four = gamecraft_render::decals::draw_distance_m(4.0, 4.0);
    let sixty = gamecraft_render::decals::draw_distance_m(60.0, 60.0);
    assert!((four - 1323.1).abs() < 1.0, "{four}");
    assert!((sixty - 19847.0).abs() < 10.0, "{sixty}");
    let (bare, hf) = flat();
    for (side, distance, drawn, size) in [
        (60.0, 150.0, true, (W, H)),
        (60.0, 260.0, true, (W, H)),
        (4.0, 230.0, true, (2 * W, 2 * H)),
        (4.0, 1500.0, false, (2 * W, 2 * H)),
    ] {
        let (mut world, _) = flat();
        add(
            &mut world,
            "Stain",
            [30.0, 0.0, 0.0],
            vec![stain("decals/stain.png", side)],
        );
        let cam = camera(Surface::Ground, distance);
        let reference = settled_size(&mut r, &bare, &hf, cam, size);
        let with = settled_size(&mut r, &world, &hf, cam, size);
        let count = changed(&reference, &with, 12);
        println!("a stain of {side} m from {distance} m: {count} pixels");
        if drawn {
            assert!(
                count >= 40,
                "a stain of {side} m at {distance} m: {count} pixels"
            );
        } else {
            assert_eq!(
                count, 0,
                "a stain of {side} m at {distance} m is still drawn"
            );
        }
    }
}
