//! Decals on a real GPU. A poster on a wall and a stain on the ground are seen from 2 m and
//! from 50 m, the poster also from the side (60 degrees off its normal, from 12 m and 60 m),
//! without fighting the surface they lie on: their pixels are counted against the same decals
//! floated 5 cm off the surface, after one warm-up picture. A moved entity moves its decal, a walking
//! character's too without a rebuild; decals are one item per image, blend, tint and opacity
//! and leave nothing behind; an image that is missing or broken is a problem line, never a
//! crash; nothing is drawn beyond the draw distance. The GPU tests skip without an adapter
//! (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The first test writes
//! `out/render-decals-<surface>-<distance>m.png` and the second `out/render-decals-walker.png`
//! for a person to look at.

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

/// A grey wall 8 m wide, 4 m tall and 1 m thick at (0, 0, 4): its south face is z = 4.5
/// (south is +Z), lit at noon.
fn wall() -> Component {
    Component::Shape(Shape {
        visible: true,
        kind: ShapeKind::Box,
        size: [8.0, 4.0, 1.0],
        color: [0.5, 0.5, 0.5],
        solid: true,
        ..Shape::default()
    })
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

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// A picture of `world` after one warm-up picture (the first after a sync differs from the
/// next ones: the environment settles). A problem line about a decal fails the test.
fn settled(r: &mut WorldRenderer, world: &World, hf: &HeightField, camera: Camera) -> Picture {
    let problems = r.sync(world, Some(hf));
    assert!(
        !problems.iter().any(|p| p.contains("ecal")),
        "unexpected decal problems: {problems:?}"
    );
    let _ = picture(r, camera);
    picture(r, camera)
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
fn nothing_is_drawn_beyond_the_draw_distance() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("decals/stain.png", stain_png(64));
    // A stain 60 m square, so that it is many pixels even far away.
    let (mut world, hf) = flat();
    add(
        &mut world,
        "Stain",
        [30.0, 0.0, 0.0],
        vec![stain("decals/stain.png", 60.0)],
    );
    let (bare, _) = flat();
    for (distance, drawn) in [(150.0, true), (260.0, false)] {
        let cam = camera(Surface::Ground, distance);
        let reference = settled(&mut r, &bare, &hf, cam);
        let with = settled(&mut r, &world, &hf, cam);
        let count = changed(&reference, &with, 12);
        if drawn {
            assert!(count >= 40, "{distance} m: {count} pixels");
        } else {
            assert_eq!(count, 0, "{distance} m: the stain is still drawn");
        }
    }
}
