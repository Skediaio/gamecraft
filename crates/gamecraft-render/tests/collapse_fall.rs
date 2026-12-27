//! One fall in six moments, with a weapon and gear on the body (`docs/design/death.md`, *The
//! picture*): a soldier of the mannequin, the example weapon in its right hand, a vest and a
//! helmet worn, and a `collapse` block, downed by a round through a real simulation. Six
//! pictures along the fall, from its side: as it stood and was hit, as its knees give, as it is
//! on its way, as it lands, as it settles and at rest. The weapon and the gear follow the body
//! (the card: a look, not a design). The stills are `fall-moment-*.png`, under
//! `GAMECRAFT_OUT_DIR/fall-picture/` when a folder is named. A GPU; the test skips without an
//! adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::soldier::{self, BODY};
use gamecraft_render::collapse_pose::{Fall, OUTSIDE_OK_M};
use gamecraft_render::downpose::Life;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{Component, EntityDraft, EntityId, Health, Launcher, Model, World};
use glam::Vec3;

/// How far a joint may be out of the record's box at rest, metres: the card's oracle.
const OK_M: f32 = OUTSIDE_OK_M;
const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

fn health(current: f64) -> Component {
    Component::Health(Health {
        max: 100.0,
        current,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    })
}

/// A soldier with the weapon in its right hand, a vest and a helmet on, and a `collapse` block:
/// it falls when it goes down.
fn falling_soldier() -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf, id) = soldier::soldier("hand_r");
    let e = world.entity(id).expect("the soldier");
    let mut model = e.model().cloned().unwrap_or_else(|| Model::of(BODY));
    model.wears = vec![soldier::vest_item(), soldier::helmet_item()];
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Model(model));
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Character(gamecraft_world::Character::falling()));
    world.entity_mut(id).unwrap().set_component(health(100.0));
    world.environment.wind_speed_mps = 0.0;
    let (world, hf) = (world, hf);
    (world, hf, id)
}

/// A gun right by `who`, on the side `from_deg` of it, that downs with one round.
fn gun(world: &mut World, who: EntityId, from_deg: f64) -> EntityId {
    let at = world.entity(who).map_or([0.0; 3], |e| e.position);
    let f = gamecraft_math::yaw_forward(from_deg);
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [at[0] + 0.36 * f.x, at[1], at[2] + 0.36 * f.z],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                dispersion_mrad: 0.0,
                damage_per_joule: 1.0,
                muzzle_height_m: 1.1,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// What a host hands the renderer for the soldier.
fn motion(sim: &Sim, who: EntityId) -> BodyMotion {
    let e = sim.world().entity(who).expect("the soldier");
    let fallen = sim.fallen(who);
    BodyMotion {
        upright: if fallen.is_some() { 0.0 } else { 1.0 },
        reach_m: 1.5,
        life: Life::of(
            sim.downed(who).is_some_and(|d| !d.is_dead()),
            e.is_down(),
            sim.up_since_tick(who),
        ),
        fall: fallen.map(|f| Fall::of(f, e.rotation_y_deg)),
        ..soldier::body(1.0, false, 0.0)
    }
}

fn clock(sim: &Sim) -> f64 {
    f64::from(u32::try_from(sim.tick()).unwrap_or(u32::MAX)) * DT
}

fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64, name: &str) -> Picture {
    let p = r
        .render(&PictureRequest {
            width: WIDTH,
            height: HEIGHT,
            camera,
            time_s,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let dir = PathBuf::from(dir).join("fall-picture");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(
            &path,
            gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
        println!("wrote {}", path.display());
    }
    p
}

/// From the soldier's right side, low: the fall seen sideways.
fn side() -> Camera {
    Camera {
        position: [-3.6, 1.5, 0.2],
        target: [0.0, 0.7, 0.0],
        fov_y_deg: 50.0,
    }
}

/// How far the worst canonical joint of the soldier is out of its box, read from the palette.
fn worst_out(r: &WorldRenderer, who: EntityId) -> (f32, String) {
    let palette = r.character_palette(who).expect("the body is posed");
    let fall = r.character_fall(who).expect("it has fallen");
    let data = gamecraft_render::model::parse(
        &soldier::read("examples/characters/mannequin.glb"),
        &|_: &str| None,
    )
    .expect("the mannequin reads");
    let sk = data.rig.expect("a rig").skeleton;
    let rest = sk.rig.rest_space();
    let half = fall.size * 0.5;
    let mut worst = (-1.0f32, String::new());
    for (name, _) in gamecraft_project::canonical::JOINTS {
        if name == gamecraft_project::canonical::ROOT {
            continue;
        }
        let Some(joint) = sk.joint(name) else {
            continue;
        };
        let bind = rest[sk.joints[joint].node].transform_point3(Vec3::ZERO);
        let at = palette[joint].transform_point3(bind);
        let out = (at.abs() - half).max(Vec3::ZERO).max_element();
        if out > worst.0 {
            worst = (out, format!("{name} at {at:?}"));
        }
    }
    worst
}

/// One fall in six moments, the weapon and the gear on the body; at rest every joint inside the
/// box the simulation laid and 0.05 m of it.
#[test]
fn one_fall_in_six_moments_with_a_weapon_and_gear() {
    let Some((_guard, adapter)) = soldier::gpu() else {
        return;
    };
    // The body, the weapon, the vest and the helmet provided.
    let mut r = soldier::gear_renderer(&adapter);

    let (mut world, hf, who) = falling_soldier();
    let gun = gun(&mut world, who, 30.0);
    let mut sim = Sim::new(world).unwrap();
    let camera = side();

    // The moments: the tick before the round, the tick it is down, a third of the swing, two
    // thirds, when it has landed, and at rest.
    let mut taken = 0;
    sim.step(1);
    let before = sim.world().clone();
    r.sync(&before, Some(&hf));
    r.set_bodies(BTreeMap::from([(who, motion(&sim, who))]));
    still(&mut r, camera, clock(&sim), "fall-moment-0-hit.png");
    taken += 1;
    sim.fire(gun, Some(210.0), Some(0.0)).unwrap();
    sim.step(1);
    let since = sim.fallen(who).expect("it fell").since_tick;
    let down_s = sim.fallen(who).expect("it fell").down_s();
    let moments: [(f64, &str); 5] = [
        (0.0, "fall-moment-1-down.png"),
        (down_s / 3.0, "fall-moment-2-gives.png"),
        (2.0 * down_s / 3.0, "fall-moment-3-way.png"),
        (down_s, "fall-moment-4-landed.png"),
        (down_s + 0.6, "fall-moment-5-settles.png"),
    ];
    for (after_s, name) in moments {
        let at_tick = since + (after_s / DT).round() as u64;
        while sim.tick() < at_tick {
            sim.step(1);
        }
        let world = sim.world().clone();
        r.sync(&world, Some(&hf));
        r.set_bodies(BTreeMap::from([(who, motion(&sim, who))]));
        still(&mut r, camera, clock(&sim), name);
        taken += 1;
    }
    // At rest.
    for _ in 0..900 {
        if sim
            .fallen(who)
            .is_some_and(|f| f.stage == FallStage::Resting)
        {
            break;
        }
        sim.step(1);
    }
    let world = sim.world().clone();
    r.sync(&world, Some(&hf));
    r.set_bodies(BTreeMap::from([(who, motion(&sim, who))]));
    still(&mut r, camera, clock(&sim), "fall-moment-6-rest.png");
    taken += 1;
    // Close, at the head and the hand: for the eye.
    let fall = r.character_fall(who).expect("fallen");
    let head_end = fall.instance().transform_point3(Vec3::new(0.0, 0.0, 0.8));
    still(
        &mut r,
        Camera {
            position: [
                f64::from(head_end.x) + 1.2,
                0.9,
                f64::from(head_end.z) + 0.2,
            ],
            target: [f64::from(head_end.x), 0.15, f64::from(head_end.z)],
            fov_y_deg: 45.0,
        },
        clock(&sim),
        "fall-moment-7-head.png",
    );
    let hand_end = fall.instance().transform_point3(Vec3::new(0.0, 0.0, -0.3));
    still(
        &mut r,
        Camera {
            position: [
                f64::from(hand_end.x) + 1.4,
                1.0,
                f64::from(hand_end.z) + 0.1,
            ],
            target: [f64::from(hand_end.x), 0.15, f64::from(hand_end.z)],
            fov_y_deg: 45.0,
        },
        clock(&sim),
        "fall-moment-8-hand.png",
    );
    assert_eq!(taken, 7, "six moments of the fall, and the one before it");
    assert_eq!(
        sim.fallen(who).map(|f| f.stage),
        Some(FallStage::Resting),
        "it rests"
    );
    let (out, worst) = worst_out(&r, who);
    assert!(out <= OK_M, "at rest {worst} is {out} m out of its box");
}
