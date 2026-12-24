//! What a shot looks like on the weapon a character is drawn with
//! (`docs/design/animation.md`, *The shot*): the muzzle flash of a held weapon stands at the
//! muzzle as it is drawn, in every stance, near and far; the shot of the mount a character
//! serves leaves the weapon it holds alone. The tests skip without a GPU adapter and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]
mod common;

use common::first_person::{body, eyes, first_person, gpu, save, side, soldier};
use gamecraft_render::held::{Held, carried};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{
    Camera, Effects, Launch, Picture, PictureRequest, Shot, Tracer, TracerLook, WorldRenderer,
};
use gamecraft_sim::stance::Stance;
use gamecraft_world::{Character, EntityId, World};
use glam::DVec3;
use std::collections::BTreeMap;

/// The body of a soldier in `stance`, aiming or not.
fn in_stance(stance: Stance, aiming: bool) -> BodyMotion {
    let posture = stance.posture();
    BodyMotion {
        upright: posture.upright as f32,
        reach_m: posture.reach(&Character::default()) as f32,
        ..body(aiming, 0.0)
    }
}

/// Where the simulation names the muzzle of a character's shot: at its eye.
fn named_muzzle(stance: Stance) -> [f64; 3] {
    let posture = stance.posture();
    let c = Character::default();
    posture.eye([0.0; 3], 0.0, &c)
}

/// The pictures' size: a software adapter takes seconds for each.
const W: u32 = 640;
const H: u32 = 360;

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The soldier seen from outside, its clips faded in: the clock runs from `from_s` for 1 s.
fn seen(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    motion: BodyMotion,
    camera: Camera,
    from_s: f64,
) {
    r.set_bodies(BTreeMap::from([(id, motion)]));
    r.sync(world, Some(hf));
    for i in 0..6 {
        r.advance(camera, from_s + f64::from(i) * 0.2).unwrap();
    }
}

/// Where the muzzle of the weapon in the soldier's hands was drawn last, world metres.
fn drawn_muzzle(r: &WorldRenderer, world: &World, id: EntityId) -> DVec3 {
    let m = carried(world, world.entity(id).unwrap())
        .and_then(|c| c.muzzle_m)
        .expect("the example weapon has a muzzle");
    let weapon = r.hold_of(id).expect("the soldier holds its weapon").weapon;
    weapon.as_dmat4().transform_point3(DVec3::from_array(m))
}

fn pixel_of(camera: &Camera, point: DVec3) -> (f64, f64) {
    let [x, y] = camera
        .project(point.to_array(), f64::from(W) / f64::from(H))
        .expect("the point is in view");
    (
        (x * 0.5 + 0.5) * f64::from(W),
        (0.5 - y * 0.5) * f64::from(H),
    )
}

/// The middle of the pixels a flash lit up: the median column and row of what is near white
/// in `lit` and a good deal darker in `calm`; and how many there are.
fn flash_middle(lit: &Picture, calm: &Picture) -> ((f64, f64), usize) {
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for (i, (a, b)) in lit
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(calm.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        if a[..3].iter().all(|v| *v > 150) && (0..3).any(|k| a[k].saturating_sub(b[k]) > 50) {
            xs.push(i % W as usize);
            ys.push(i / W as usize);
        }
    }
    let n = xs.len();
    assert!(n > 0, "no flash in the picture");
    xs.sort_unstable();
    ys.sort_unstable();
    ((xs[n / 2] as f64 + 0.5, ys[n / 2] as f64 + 0.5), n)
}

/// The flash of a soldier's shot is at the muzzle its weapon is drawn with, to a few
/// centimetres (or pixels, from afar), whatever its stance, from 3 m and from 45 m; not at the
/// point the simulation names, which is at its eye.
#[test]
fn a_soldier_s_flash_is_at_the_drawn_muzzle_in_every_stance_near_and_far() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let near = Camera {
        position: [-3.0, 1.1, -0.5],
        target: [0.0, 0.8, -0.5],
        fov_y_deg: 45.0,
    };
    // Twenty degrees over the ground, so that the land is behind the flash and not the sky.
    let far = Camera {
        position: [-42.0, 15.0, -0.5],
        target: [0.0, 0.8, -0.5],
        fov_y_deg: 38.0,
    };
    let mut wrong = Vec::new();
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(Vec::new());
    let mut start = 0.0;
    for (stance, aiming) in [
        (Stance::Stand, false),
        (Stance::Stand, true),
        (Stance::Crouch, false),
        (Stance::Crouch, true),
        (Stance::Prone, false),
    ] {
        seen(
            &mut r,
            &world,
            &hf,
            id,
            in_stance(stance, aiming),
            near,
            start,
        );
        for (from, camera) in [("near", near), ("far", far)] {
            let calm = picture(&mut r, camera, start + 1.0);
            r.shot(id, Shot::Fire, start + 1.0, named_muzzle(stance), None);
            let lit = picture(&mut r, camera, start + 1.0);
            r.playback_mut_for_test().clear();
            let muzzle = drawn_muzzle(&r, &world, id);
            let name = format!("{stance:?}-{}-{from}", if aiming { "aimed" } else { "hip" });
            save(&format!("flash-{name}.png"), &lit);
            let ((x, y), n) = flash_middle(&lit, &calm);
            let want = pixel_of(&camera, muzzle);
            let off = (x - want.0).hypot(y - want.1);
            // Pixels to a metre at the muzzle.
            let a_metre = {
                let up = pixel_of(&camera, muzzle + DVec3::Y * 0.1);
                (up.0 - want.0).hypot(up.1 - want.1) * 10.0
            };
            let named = (DVec3::from_array(named_muzzle(stance)) - muzzle).length();
            println!(
                "{name}: {n} pixels round ({x:.0}, {y:.0}), the muzzle drawn at ({:.0}, {:.0}): \
                 {off:.1} px, {:.3} m; the simulation's is {named:.2} m off it",
                want.0,
                want.1,
                off / a_metre
            );
            if off > (0.05 * a_metre).max(2.0) {
                wrong.push(format!("{name}: {:.2} m off", off / a_metre));
            }
        }
        start += 2.0;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The streak of a soldier's round leaves the muzzle its weapon is drawn with and comes onto
/// its true path over [`gamecraft_render::TRACER_CONVERGE_M`]; a streak nobody's weapon is
/// named for is drawn from the point the simulation has, at the soldier's eye.
#[test]
fn a_soldier_s_tracer_leaves_the_drawn_muzzle() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let camera = Camera {
        position: [-3.0, 1.1, -1.0],
        target: [0.0, 1.1, -1.0],
        fov_y_deg: 45.0,
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(Vec::new());
    seen(&mut r, &world, &hf, id, body(false, 0.0), camera, 0.0);
    let calm = picture(&mut r, camera, 1.0);
    let muzzle = drawn_muzzle(&r, &world, id);
    // A round 30 m out whose streak still reaches back to the simulation's muzzle.
    let launch = named_muzzle(Stance::Stand);
    let streak = Tracer {
        from: launch,
        to: [launch[0], launch[1], launch[2] - 30.0],
        age_s: 0.0,
        look: TracerLook::DEFAULT,
    };
    // The row the streak is in, half a metre ahead of the drawn muzzle.
    let (column, row) = pixel_of(&camera, muzzle - DVec3::Z * 0.5);
    let mut row_of = |launches: Vec<Launch>, name: &str| {
        r.set_effects(&Effects {
            tracers: vec![streak],
            launches,
            ..Effects::default()
        });
        let lit = picture(&mut r, camera, 1.0);
        save(&format!("tracer-{name}.png"), &lit);
        let rows: Vec<usize> = (0..H as usize)
            .filter(|y| {
                let i = (y * W as usize + column as usize) * 4;
                (0..3).any(|k| lit.rgba[i + k].abs_diff(calm.rgba[i + k]) > 12)
            })
            .collect();
        assert!(!rows.is_empty(), "{name}: a streak at column {column:.0}");
        rows[rows.len() / 2] as f64 + 0.5
    };
    let named = row_of(Vec::new(), "of-nobody");
    let drawn = row_of(
        vec![Launch {
            tracer: 0,
            shooter: id,
            at: launch,
        }],
        "of-the-soldier",
    );
    println!(
        "the muzzle's px, row {row:.0}: a streak of nobody at {named}, the soldier's at {drawn}"
    );
    // Half a metre out it has come a thirtieth of the way back to its path.
    let gap = named - row;
    assert!(
        gap.abs() > 15.0,
        "the simulation's muzzle is off the weapon's"
    );
    assert!(
        (drawn - (row + gap * 0.05)).abs() < 3.0,
        "{drawn}, not {row}"
    );
}

/// A round from the mount a character serves: its flash shows at the mount's muzzle, and the
/// weapon in the character's own hands plays no clip and is not kicked, seen from outside and
/// through its eyes. The view itself still springs, as the gunner feels its gun.
#[test]
fn the_shot_of_a_mount_leaves_the_weapon_in_the_hands_alone() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mount_muzzle = [0.0, 1.8, -3.0];
    let after = 1.02;
    // From outside.
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(Vec::new());
    seen(&mut r, &world, &hf, id, body(false, 0.0), side(), 0.0);
    r.mount_shot(id, Shot::Fire, 1.0, mount_muzzle, None);
    let drawn = r.playback().shots_drawn(after);
    println!("from outside: {drawn:?}, plays {:?}", r.playback().plays());
    assert_eq!((drawn.flashes, drawn.kicks, drawn.clips), (1, 0, 0));
    assert!(r.recoil_deg(id, after) > 0.1, "the view springs");
    // Through its eyes: the weapon is held where it was.
    let mut r = adapter.renderer();
    let camera = eyes(0.0, 0.0);
    first_person(
        &mut r,
        &world,
        &hf,
        id,
        Held::settled(false),
        body(false, 0.0),
        camera,
    );
    let before = r.held_muzzle().unwrap();
    r.mount_shot(id, Shot::Fire, 1.2, mount_muzzle, None);
    r.advance(camera, 1.22).unwrap();
    let now = r.held_muzzle().unwrap();
    let moved = (DVec3::from_array(now) - DVec3::from_array(before)).length();
    println!("through its eyes: the held muzzle moved {moved:.4} m");
    assert!(moved < 1e-4, "{moved} m");
    // Its own shot does kick it.
    r.shot(id, Shot::Fire, 1.3, named_muzzle(Stance::Stand), None);
    r.advance(camera, 1.32).unwrap();
    let kicked = (DVec3::from_array(r.held_muzzle().unwrap()) - DVec3::from_array(before)).length();
    assert!(kicked > 5e-3, "{kicked} m");
}
