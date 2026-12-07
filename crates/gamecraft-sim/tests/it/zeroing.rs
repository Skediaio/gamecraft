//! A launcher's sight and its zero (`docs/design/ballistics.md`, *The sight*): the bore below
//! the sight line, the elevation that zeroes the shot, what behaviours and held facings do
//! with it, and that none of it is hashed.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_shape, settle};
use gamecraft_sim::aim::{ZERO_TOLERANCE_M, aim_point_at, zero_elevation_deg};
use gamecraft_sim::combat::aim_direction;
use gamecraft_sim::{EventKind, Face, Input, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
    ShapeKind, Tags, Terrain, TerrainSource, World,
};

/// The 5.56 mm M855 from a 508 mm barrel: 922 m/s, G7 0.151 lb/in2, without spread.
fn m855() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.004,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.04,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 800.0,
        sight_height_m: None,
        zero_m: None,
        diameter_mm: None,
        penetrator: 1.0,
        tissue_depth_m: None,
        parts: None,
        ejects: None,
        drops: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        ..Launcher::default()
    }
}

/// The M855 with a sight 6.5 cm over the bore, zeroed at `zero_m`.
fn zeroed(zero_m: f64) -> Launcher {
    Launcher {
        sight_height_m: Some(0.065),
        zero_m: Some(zero_m),
        ..m855()
    }
}

/// A big flat range (1024 m) in still standard air.
fn range_world() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A launcher on a post at the origin: its sight line passes 1.5 m up.
fn add_gun(w: &mut World, launcher: Launcher) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A screen 40 m wide and 30 m tall across the line of fire, its near face exactly `range_m`
/// north of the origin.
fn add_screen(w: &mut World, range_m: f64) -> EntityId {
    add_shape(
        w,
        ShapeKind::Box,
        [40.0, 30.0, 0.01],
        [0.0, 0.0, -(range_m + 0.005)],
        0.0,
        true,
    )
}

/// A character with `extra` components at `at`.
fn soldier(w: &mut World, name: &str, at: [f64; 3], extra: Vec<Component>) -> EntityId {
    let mut components = vec![
        Component::Character(crate::common::at_rest(Character::default())),
        Component::Health(Health::default()),
    ];
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Steps until the first hit on anything (at most `seconds`) and hands back its point.
fn first_hit_point(sim: &mut Sim, seconds: f64) -> [f64; 3] {
    let hit = first_hit(sim, seconds, None);
    match hit {
        EventKind::Hit { point, .. } => point,
        other => panic!("not a hit: {other:?}"),
    }
}

/// Steps until the first hit (at most `seconds`), on `on` when given, and hands it back.
fn first_hit(sim: &mut Sim, seconds: f64, on: Option<EntityId>) -> EventKind {
    for _ in 0..(seconds * 60.0) as u32 {
        sim.step(1);
        let found = sim.take_events().into_iter().find_map(|e| match e.kind {
            EventKind::Hit { target, .. } if on.is_none_or(|id| target == Some(id)) => Some(e.kind),
            _ => None,
        });
        if let Some(found) = found {
            return found;
        }
    }
    panic!(
        "no hit within {seconds} s; projectiles: {:?}",
        sim.projectiles()
    );
}

/// Where a level shot of `launcher` from the post passes a screen `range_m` away, over its
/// sight line, metres.
fn height_over_sight(launcher: Launcher, range_m: f64) -> f64 {
    let mut w = range_world();
    let gun = add_gun(&mut w, launcher);
    add_screen(&mut w, range_m);
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    first_hit_point(&mut sim, 3.0)[1] - 1.5
}

/// A guard of team red at the origin with `launcher`, facing north, and a blue character
/// `range_m` north of it.
fn standoff(launcher: Launcher, range_m: f64) -> (World, EntityId, EntityId) {
    let mut w = range_world();
    w.environment.time_of_day_h = 12.0;
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![
            Component::Launcher(launcher),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                reaction_s: 0.5,
                aim_error_mrad: 0.0,
                ..Behaviour::default()
            }),
        ],
    );
    let blue = soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -range_m],
        vec![Component::Tags(Tags {
            tags: vec!["team:blue".into()],
        })],
    );
    (w, guard, blue)
}

/// The chest of the character `id` as the simulation aims at it.
fn chest(sim: &Sim, id: EntityId) -> [f64; 3] {
    aim_point_at(
        sim.world().entity(id).unwrap(),
        &sim.posture(id).copied().unwrap_or_default(),
    )
}

#[test]
fn a_zeroed_shot_crosses_the_sight_line_at_its_zero() {
    // The solver's own criterion: back on the sight line at the zero range.
    let at_zero = height_over_sight(zeroed(300.0), 300.0);
    println!("over the sight line at 300 m: {at_zero:.5} m");
    assert!(at_zero.abs() <= ZERO_TOLERANCE_M, "at 300 m: {at_zero}");
    // An independent bracket (computed paths of the point-mass model): about 12 cm high at
    // 100 m, 16 at 150 to 200 m, 41 cm low at 400 m and 1.15 m at 500 m.
    for (range_m, low, high) in [
        (100.0, 0.10, 0.14),
        (150.0, 0.14, 0.18),
        (200.0, 0.14, 0.18),
        (400.0, -0.43, -0.39),
        (500.0, -1.20, -1.10),
    ] {
        let at = height_over_sight(zeroed(300.0), range_m);
        println!("over the sight line at {range_m} m: {at:.4} m");
        assert!((low..=high).contains(&at), "{range_m} m: {at}");
    }
    // Near the muzzle the path is within 3 cm of the sight line: the near zero.
    let near = height_over_sight(zeroed(300.0), 25.0);
    assert!(near.abs() <= 0.03, "at 25 m: {near}");

    // Without a sight the same shot is 67 cm low at 300 m: the bore was the sight line.
    let low = height_over_sight(m855(), 300.0);
    assert!((-0.695..=-0.655).contains(&low), "{low}");
    // A sight without a zero only lowers the bore: 6.5 cm lower along the same path.
    let unzeroed = height_over_sight(
        Launcher {
            sight_height_m: Some(0.065),
            zero_m: None,
            ..m855()
        },
        300.0,
    );
    assert!(
        ((low - unzeroed) - 0.065).abs() < 0.005,
        "{low} vs {unzeroed}"
    );

    // The 7.62x39 M43 (718 m/s, G7 136 kg/m2), zeroed the same way: about 24 cm high at
    // 100 m, 29 at 200 m, 75 cm low at 400 m.
    let m43 = Launcher {
        muzzle_velocity_mps: 718.0,
        mass_kg: 0.0079,
        ballistic_coefficient: 136.0,
        ..zeroed(300.0)
    };
    for (range_m, want, tolerance) in [
        (100.0, 0.24, 0.03),
        (200.0, 0.29, 0.03),
        (400.0, -0.75, 0.05),
    ] {
        let at = height_over_sight(m43.clone(), range_m);
        println!("M43 over the sight line at {range_m} m: {at:.4} m");
        assert!((at - want).abs() <= tolerance, "M43 at {range_m} m: {at}");
    }
}

#[test]
fn the_bore_is_the_sight_point_lowered_by_the_sight_height() {
    // A character: the sight line passes through its eyes, the bore 6.5 cm below them, raised
    // over the level look by the elevation of the zero.
    let mut w = range_world();
    let shooter = soldier(
        &mut w,
        "shooter",
        [0.0, 0.0, 0.0],
        vec![Component::Launcher(zeroed(300.0))],
    );
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let eye = sim.eye(shooter).unwrap();
    sim.fire(shooter, Some(0.0), Some(0.0)).unwrap();
    let p = sim.projectiles()[0].clone();
    let bore = [eye[0], eye[1] - 0.065, eye[2]];
    assert_eq!(p.position, bore, "{p:?} vs {bore:?}");
    let elevation = sim.zero_elevation_deg(shooter, &zeroed(300.0));
    assert!(elevation > 0.13 && elevation < 0.15, "{elevation}");
    let raised = aim_direction(0.0, elevation);
    for i in 0..3 {
        assert!((p.velocity[i] / 922.0 - raised[i]).abs() < 1e-12, "{p:?}");
    }
    // The flash is told at the bore.
    let told: Vec<_> = sim.take_fired();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].point, bore);

    // Without a sight the bore is the eye, as it always was.
    let mut w = range_world();
    let shooter = soldier(
        &mut w,
        "shooter",
        [0.0, 0.0, 0.0],
        vec![Component::Launcher(m855())],
    );
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let eye = sim.eye(shooter).unwrap();
    sim.fire(shooter, Some(0.0), Some(0.0)).unwrap();
    assert_eq!(sim.projectiles()[0].position, eye);

    // Anything else: the sight line passes `muzzle_height_m` up, the bore below it.
    let mut w = range_world();
    let gun = add_gun(&mut w, zeroed(300.0));
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let p = sim.projectiles()[0].clone();
    assert!((p.position[1] - 1.435).abs() < 1e-12, "{p:?}");
    assert_eq!(sim.take_fired()[0].point, p.position);
}

#[test]
fn the_elevation_of_a_zero() {
    let e = zero_elevation_deg(922.0, 135.0, 0.065, 300.0);
    // 8.5 minutes of arc for the 5.56 at 300 m (a computed reference).
    println!("M855, sight 6.5 cm, zero 300 m: {e} deg = {} MOA", e * 60.0);
    assert!((e - 0.1413).abs() < 0.01, "{e}");
    // Farther, slower or over a lower sight takes more.
    assert!(zero_elevation_deg(922.0, 135.0, 0.065, 400.0) > e);
    assert!(zero_elevation_deg(880.0, 135.0, 0.065, 300.0) > e);
    assert!(zero_elevation_deg(922.0, 135.0, 0.005, 300.0) < e);
    assert!(zero_elevation_deg(718.0, 136.0, 0.065, 300.0) > e);
    // A carbine's red dot, 2.9 cm over the bore: 8.1 minutes of arc.
    let carbine = zero_elevation_deg(922.0, 135.0, 0.029, 300.0);
    assert!((carbine - 0.1345).abs() < 0.01, "{carbine}");
    // Beyond the round's reach there is no zero: the bore stays level. Nonsense gives no
    // elevation either, and never a NaN.
    assert_eq!(zero_elevation_deg(100.0, 200.0, 0.065, 1500.0), 0.0);
    assert_eq!(zero_elevation_deg(922.0, 135.0, 0.065, 0.0), 0.0);
    assert_eq!(zero_elevation_deg(922.0, 135.0, 0.065, -5.0), 0.0);
    for (mv, bc, h, zero) in [
        (f64::NAN, 135.0, 0.065, 300.0),
        (922.0, f64::NAN, 0.065, 300.0),
        (0.0, 135.0, 0.065, 300.0),
        (-922.0, 135.0, 0.065, 300.0),
        (922.0, 135.0, f64::NAN, 300.0),
        (922.0, 135.0, 0.065, f64::NAN),
        (922.0, 135.0, 0.065, f64::INFINITY),
        (f64::INFINITY, 135.0, 0.065, 300.0),
        (922.0, 0.0, 0.065, 300.0),
    ] {
        let e = zero_elevation_deg(mv, bc, h, zero);
        assert!(e.is_finite(), "({mv}, {bc}, {h}, {zero}): {e}");
    }
}

#[test]
fn a_behaviour_with_a_zeroed_launcher_aims_as_close_as_without() {
    let mut results = Vec::new();
    for launcher in [zeroed(300.0), m855()] {
        let (w, guard, blue) = standoff(launcher, 100.0);
        let mut sim = Sim::new(w).unwrap();
        let shot = match first_hit(&mut sim, 5.0, Some(blue)) {
            EventKind::Hit { point, shooter, .. } => {
                assert_eq!(shooter, guard);
                point
            }
            other => panic!("{other:?}"),
        };
        let chest = chest(&sim, blue);
        results.push(shot[1] - chest[1]);
    }
    // The vacuum allowance from the bore, less the elevation: half a centimetre under the
    // chest at 100 m, as the shot without a zero is. A double allowance passes 30 cm over it.
    println!("behaviour's shot at 100 m, zeroed then not: {results:?}");
    for over in &results {
        assert!(over.abs() <= 0.05, "{over}");
    }
}

#[test]
fn a_held_entity_facing_aims_a_zeroed_launcher_through_the_elevation() {
    let mut w = range_world();
    let shooter = soldier(
        &mut w,
        "shooter",
        [0.0, 0.0, 0.0],
        vec![Component::Launcher(zeroed(300.0))],
    );
    let target = soldier(&mut w, "target", [0.0, 0.0, -100.0], vec![]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.set_input(
        shooter,
        Input {
            face: Some(Face::Entity {
                id: target,
                pitch: true,
            }),
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    // The pitch it was given is the bore's vacuum allowance less the elevation.
    let me = sim.world().entity(shooter).unwrap();
    let eye = sim.eye(shooter).unwrap();
    let bore = [eye[0], eye[1] - 0.065, eye[2]];
    let elevation = sim.zero_elevation_deg(shooter, me.launcher().unwrap());
    let want =
        gamecraft_sim::behaviour::aim_pitch_deg(bore, chest(&sim, target), 922.0) - elevation;
    assert!((sim.input(shooter).unwrap().pitch_deg - want).abs() < 1e-12);
    let shot = first_hit_point(&mut sim, 5.0);
    let chest = chest(&sim, target);
    assert!((shot[1] - chest[1]).abs() <= 0.05, "{shot:?} vs {chest:?}");
}

/// A zeroed shot flies as the elevation says from the first tick on, and the same world gives
/// the same hashes; the elevation itself is derived: asking for it first, or solving it on
/// another shot, changes no hash.
#[test]
fn the_zero_is_derived_and_never_hashed() {
    let hashes_of = |launcher: Launcher, prime: bool| {
        let mut w = range_world();
        let gun = add_gun(&mut w, launcher.clone());
        let mut sim = Sim::new(w).unwrap();
        if prime {
            sim.zero_elevation_deg(gun, &launcher);
        }
        let mut out = vec![sim.state_hash()];
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
        for _ in 0..4 {
            sim.step(15);
            out.push(sim.state_hash());
        }
        out
    };
    assert_eq!(
        hashes_of(zeroed(300.0), false),
        hashes_of(zeroed(300.0), false)
    );
    assert_eq!(
        hashes_of(zeroed(300.0), true),
        hashes_of(zeroed(300.0), false),
        "the elevation is not state"
    );
    // Another document (the two fields are in its text) is another world: another hash, by
    // the document and by the flight, the same on every run.
    let with = hashes_of(zeroed(300.0), false);
    let without = hashes_of(m855(), false);
    assert_ne!(with[0], without[0], "the documents differ");
    assert_ne!(with[2], without[2], "the flights differ");

    // Both ways of taking a changed world over leave the same state, zero or not.
    let (w, _guard, blue) = standoff(zeroed(300.0), 100.0);
    let mut listed = Sim::new(w.clone()).unwrap();
    let mut whole = Sim::new(w).unwrap();
    listed.step(70);
    whole.step(70);
    let mut changed = listed.world().clone();
    let enemy = changed.entity_mut(blue).unwrap();
    enemy.set_component(Component::Health(Health {
        max: 100.0,
        current: 37.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }));
    listed.replace_world(changed.clone()).unwrap();
    whole.replace_world_whole(changed).unwrap();
    for _ in 0..3 {
        listed.step(20);
        whole.step(20);
    }
    assert_eq!(listed.state_hash(), whole.state_hash());
}

#[test]
fn a_new_zero_on_a_running_world_is_a_new_elevation() {
    let mut w = range_world();
    let gun = add_gun(&mut w, zeroed(300.0));
    add_screen(&mut w, 100.0);
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let first = first_hit_point(&mut sim, 2.0)[1] - 1.5;
    assert!(
        (0.10..0.14).contains(&first),
        "zeroed at 300 m, at 100 m: {first}"
    );
    sim.step(10);
    // The game master zeroes it at 200 m while it plays: the next shot passes 4 cm high.
    let mut changed = sim.world().clone();
    let launcher = changed.entity_mut(gun).unwrap().launcher().unwrap().clone();
    changed
        .entity_mut(gun)
        .unwrap()
        .set_component(Component::Launcher(Launcher {
            zero_m: Some(200.0),
            ..launcher
        }));
    sim.replace_world(changed).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let second = first_hit_point(&mut sim, 2.0)[1] - 1.5;
    assert!(
        (0.02..0.06).contains(&second),
        "zeroed at 200 m, at 100 m: {second}"
    );
}
