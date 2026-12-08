//! Depth precision on a real GPU: a box inside a wall does not show through the wall's face,
//! whether it sits a few centimetres behind that face a few metres from the eye or seen from
//! hundreds of metres, and from an overview of a large scene. The tests skip with one printed
//! line when `headless_gpu()` finds no adapter, and fail instead when `GAMECRAFT_REQUIRE_GPU=1`.
//!
//! The numbers in the comments below are the measurements of 2026-11-30, when VisionCraft's
//! buffer was a standard `Depth32Float` (0 to 1). It is reversed-Z since v0.2.4 (2026-12-01)
//! and resolves `2^-24 x distance` at any near plane: better everywhere than those numbers, so
//! every bound here holds with room to spare. The near plane through the eyes is 1 cm since
//! 2026-12-01 (`camera.rs`, `decisions.md`): the reversed buffer resolves the same at any near
//! plane, so the far world holds with it.
//!
//! The box is magenta and the wall grey, so the pixels where the box shows through are counted
//! by colour. Every test first puts the box in front of the wall and counts it, to prove that
//! the box is in view and that the counting sees it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::yaw_of;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Character, Component, EntityDraft, HeightField, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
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

fn shape(kind: ShapeKind, size: [f64; 3], color: [f32; 3]) -> Component {
    Component::Shape(Shape {
        visible: true,
        kind,
        size,
        color,
        solid: true,
        ..Shape::default()
    })
}

fn add(world: &mut World, position: [f64; 3], component: Component) {
    world
        .add_entity(EntityDraft {
            position,
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
}

/// Flat ground of `size_m` metres round the origin at noon.
fn flat(size_m: f64, cell_m: f64) -> (World, HeightField) {
    let mut world = World::new("depth", 1);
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

/// A grey wall `wall` (x, y, z) standing on the ground at the origin, its face towards -Z,
/// and, when `gap` is `Some`, a magenta box `inside` centred on x = 0 whose face towards the
/// camera is that many metres behind the wall's (in front of it when negative).
fn wall_and_box(world: &mut World, wall: [f64; 3], inside: [f64; 3], gap: Option<f64>) {
    add(
        world,
        [0.0, 0.0, 0.0],
        shape(ShapeKind::Box, wall, [0.8, 0.8, 0.8]),
    );
    if let Some(gap) = gap {
        add(
            world,
            [
                0.0,
                wall[1] / 2.0 - inside[1] / 2.0,
                -wall[2] / 2.0 + gap + inside[2] / 2.0,
            ],
            shape(ShapeKind::Box, inside, [1.0, 0.0, 1.0]),
        );
    }
}

/// A character standing at `position`, looking along `(dx, dz)`: the one the views through
/// the eyes and over the shoulder are of.
fn looker(world: &mut World, position: [f64; 3], dx: f64, dz: f64) {
    world
        .add_entity(EntityDraft {
            name: "Looker".into(),
            position,
            rotation_y_deg: yaw_of(dx, dz).unwrap(),
            components: vec![Component::Character(Character {
                eye_height_m: 1.7,
                ..Character::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
}

fn picture(r: &mut WorldRenderer, camera: Camera, size: (u32, u32)) -> Picture {
    r.render(&PictureRequest {
        width: size.0,
        height: size.1,
        camera,
        time_s: 1.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// The pixels of `p` that differ from the same picture without the box (`without`), in any
/// colour channel by more than 8: where the box shows. The box sits inside the wall, so it
/// changes nothing else: not a shadow, not the ambient light.
fn box_pixels(p: &Picture, without: &Picture) -> usize {
    p.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(without.rgba.as_chunks::<4>().0.iter())
        .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 8))
        .count()
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set (a
/// test binary built on another machine).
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

/// For each camera, one gap after another: a picture of the scene without the box and one
/// with it, counting the pixels where the box shows and saving the pictures with it. The
/// first gap is negative (the box in front of the wall) and must be seen; every other gap must
/// leave the picture as it was without the box. `views` names the character each view leaves
/// out: a view through a character's eyes leaves its body out, as the window and a picture do.
fn hidden_behind(
    r: &mut WorldRenderer,
    scene: &dyn Fn(&mut World, Option<f64>),
    hf: &HeightField,
    views: &[(&str, Camera, Option<gamecraft_world::EntityId>)],
    size: (u32, u32),
    gaps: &[f64],
    name: &str,
) {
    for (view, camera, hidden) in views {
        r.set_hidden_character(*hidden);
        // The renderer's environment settles over its first frames: draw the scene once first.
        let mut world = World::new("depth", 1);
        scene(&mut world, None);
        r.sync(&world, Some(hf));
        let _ = picture(r, *camera, size);
        let mut counts = Vec::new();
        for &gap in gaps {
            // The same scene without the box, then with it.
            let mut world = World::new("depth", 1);
            scene(&mut world, None);
            let problems = r.sync(&world, Some(hf));
            assert!(problems.is_empty(), "{problems:?}");
            let without = picture(r, *camera, size);
            let mut world = World::new("depth", 1);
            scene(&mut world, Some(gap));
            let problems = r.sync(&world, Some(hf));
            assert!(problems.is_empty(), "{problems:?}");
            let p = picture(r, *camera, size);
            let n = box_pixels(&p, &without);
            println!("{name} {view} gap {gap:+.3} m: {n} pixels of the box show");
            save(&format!("{name}-{view}-{gap:+.3}.png"), &p);
            counts.push(n);
        }
        let (seen, leaks) = (counts[0], &counts[1..]);
        assert!(
            seen > 0,
            "{name} {view}: the box in front of the wall is not seen"
        );
        assert!(
            leaks.iter().all(|&n| n == 0),
            "{name} {view}: the box shows through the wall: {leaks:?} pixels for gaps \
             {gaps:?} (the box in front of the wall: {seen} pixels)"
        );
    }
}

const WALL: [f64; 3] = [8.0, 4.0, 1.0];
const INSIDE: [f64; 3] = [2.0, 2.0, 0.5];

/// The reported case: a box 3 cm inside a wall, seen from 14 m through a character's eyes
/// (1.7 m up), by a camera aimed at the wall and over a character's shoulder. VisionCraft's
/// depth buffer is `Depth32Float`: with the near plane of a camera inside the scene (5 cm) its
/// quantum at 14 m is 0.23 mm. Seen from above (the third-person view) a box 1 mm behind
/// the face still fights it in stripes, each face's depth being rounded at its own vertices,
/// so the closest gap tried is 3 mm: an order of magnitude under the reported 3 cm, at every
/// view.
#[test]
fn a_box_3_cm_inside_a_wall_does_not_show_through_from_14_m() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let hf = flat(64.0, 1.0).1;
    // The character comes first, so that its id is the same with and without the box.
    let scene = |world: &mut World, gap: Option<f64>| {
        // The character the views are of: 14 m from the wall's face.
        looker(world, [0.0, 0.0, -14.5], 0.0, 1.0);
        wall_and_box(world, WALL, INSIDE, gap);
    };
    let mut world = World::new("depth", 1);
    scene(&mut world, None);
    let looker = world.entities().next().unwrap().clone();
    let eyes = Camera::first_person(&looker).unwrap();
    assert!(
        (eyes.position[1] - 1.7).abs() < 1e-9
            && (eyes.target[2] - eyes.position[2] - 10.0).abs() < 1e-9,
        "{eyes:?}"
    );
    hidden_behind(
        &mut r,
        &scene,
        &hf,
        &[
            ("eyes", eyes, Some(looker.id)),
            (
                "aimed",
                Camera {
                    position: [0.0, 1.7, -14.5],
                    target: [0.0, 1.5, -0.5],
                    fov_y_deg: 50.0,
                },
                // At the eyes like the first view: the body is left out there too.
                Some(looker.id),
            ),
            ("boom", Camera::third_person(&looker, 4.0), None),
        ],
        (640, 360),
        &[-0.5, 0.003, 0.03, 0.1],
        "depth-14m",
    );
}

/// The same at 400 m, through a character's eyes: a box 12 cm inside a wall (a door, a
/// window frame, a collision box) seen a little from the side. A float depth buffer in the
/// usual 0..1 range resolves about `near / distance` of its range next to 1: with a near
/// plane of 5 cm that is 19 cm at 400 m, too coarse for 12 cm; the near plane of a
/// first-person view was 10 cm, which resolved 9.6 cm. The buffer is reversed-Z since
/// VisionCraft v0.2.4 and the near plane through the eyes is 1 cm: 0.03 mm at 400 m, whatever
/// the near plane.
#[test]
fn a_box_12_cm_inside_a_wall_does_not_show_through_from_400_m_in_first_person() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let wall = [30.0, 12.0, 1.0];
    let inside = [8.0, 8.0, 0.5];
    let hf = flat(1200.0, 4.0).1;
    // The character 400 m from the wall's face, 50 m to the side: the face is seen at 7 degrees.
    let scene = |world: &mut World, gap: Option<f64>| {
        looker(world, [-50.0, 0.0, -400.5], 50.0, 400.0);
        wall_and_box(world, wall, inside, gap);
    };
    let mut world = World::new("depth", 1);
    scene(&mut world, None);
    let looker = world.entities().next().unwrap().clone();
    hidden_behind(
        &mut r,
        &scene,
        &hf,
        &[(
            "eyes",
            Camera::first_person(&looker).unwrap(),
            Some(looker.id),
        )],
        (1920, 1080),
        &[-0.5, 0.12],
        "depth-400m",
    );
}

/// The same at 2 km, through a character's eyes: the far world of a battlefield seen from a
/// hill, the facade at 30 degrees. This is the far world's side of the trade the near plane
/// through the eyes is (`docs/decisions.md`, 2026-11-30). With the standard depth buffer the
/// near plane of 10 cm resolved `2^-24 x d^2 / near` (`camera.rs`): 2.4 m at 2 km, on the test
/// GPU up to about three times that, so a room 7 m behind a facade stayed hidden; measured with
/// a near plane of 1 cm, which a held weapon drawn to the eye needs, the room showed through in
/// stripes, 882 of its 3044 pixels. The buffer is reversed-Z since VisionCraft v0.2.4 and the
/// near plane through the eyes is 1 cm (`decisions.md`, 2026-12-01): `2^-24 x distance` at any
/// near plane, 0.12 mm at 2 km, and the room stays hidden with the near plane the weapon needs.
/// At 5 km the standard buffer was at its limit (the first pixels of a room 45 m behind a
/// facade show through with 10 cm), so no inset there tells two near planes apart and the test
/// keeps to 2 km. The box in front for the control stands a quarter of the way nearer, far
/// enough to be told from the wall with either buffer.
#[test]
fn a_room_7_m_behind_a_facade_stays_hidden_from_2_km_in_first_person() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let distance = 2000.0;
    let wall = [600.0, 240.0, 40.0];
    let inside = [300.0, 160.0, 10.0];
    let gap = 7.2;
    let hf = flat(6000.0, 12.0).1;
    // The character 2 km from the wall's face, 30 degrees to the side of its normal.
    let side = 0.577 * distance;
    let at = -wall[2] / 2.0 - distance;
    let scene = |world: &mut World, gap: Option<f64>| {
        looker(world, [-side, 0.0, at], side, -at);
        wall_and_box(world, wall, inside, gap);
    };
    let mut world = World::new("depth", 1);
    scene(&mut world, None);
    let looker = world.entities().next().unwrap().clone();
    let eyes = Camera::first_person(&looker).unwrap();
    assert!(
        (eyes.position[2] - at).abs() < 1e-6,
        "the eyes are where the character stands: {:?}",
        eyes.position
    );
    hidden_behind(
        &mut r,
        &scene,
        &hf,
        &[("eyes", eyes, Some(looker.id))],
        (1280, 720),
        &[-distance / 4.0, gap],
        "depth-2km",
    );
}

/// From outside a large scene (an overview, a framing view), a box 12 cm inside a wall 2.7 km
/// away: the near plane comes from the scene's box, not from the distance to the point looked
/// at, so it is hundreds of metres and the depth buffer resolves millimetres there. With the
/// old rule (0.2 % of the distance to the target, at most 2 m) it resolved 21 cm at 2.7 km.
#[test]
fn an_overview_of_a_large_scene_keeps_a_box_inside_a_wall_hidden() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let wall = [200.0, 80.0, 20.0];
    let inside = [60.0, 60.0, 5.0];
    let hf = flat(4000.0, 8.0).1;
    let scene = |world: &mut World, gap: Option<f64>| wall_and_box(world, wall, inside, gap);
    // The eye is 600 m outside the scene's box (the 4 km ground), 600 m up.
    let eye = [60.0, 600.0, -2600.0];
    let target = [0.0, 40.0, -10.0];
    let distance = gamecraft_math::DVec3::from_array(eye).distance(target.into());
    assert!((distance - 2650.0).abs() < 10.0, "{distance}");
    hidden_behind(
        &mut r,
        &scene,
        &hf,
        &[(
            "overview",
            Camera {
                position: eye,
                target,
                fov_y_deg: 50.0,
            },
            None,
        )],
        (1920, 1080),
        &[-0.5, 0.12],
        "depth-2700m",
    );
}
