//! A launcher's setting and the care of a wound in one tick (`sim.step` does the settings of
//! the tick first, then the care): a press of the fire mode and a tourniquet done take effect
//! together, and the state hash tells the two of them from each alone.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Input, Sim, Treat};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, FireMode, Health, HitZone, HitZones, Launcher,
    Terrain, TerrainSource, World,
};

/// A launcher that declares three fire modes (`weapon_settings.rs`).
fn rifle() -> Launcher {
    Launcher {
        barrel_m: None,
        reference_barrel_m: None,
        velocity_per_barrel_m: None,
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
        sight_height_m: Some(0.065),
        zero_m: Some(100.0),
        zeros_m: Some(vec![100.0, 200.0, 300.0]),
        fire_modes: Some(vec![FireMode::Safe, FireMode::Semi, FireMode::Auto]),
        diameter_mm: None,
        penetrator: 1.0,
        tissue_depth_m: None,
        penetration_mm: None,
        penetration_ref_mps: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        burst_shots: None,
        parts: None,
        ejects: None,
        drops: None,
        ammo: None,
        loadout: None,
        pattern: None,
        chamber: false,
        reload_empty_s: None,
        raise_s: None,
        recoil: None,
        rest: None,
        start_mode: None,
    }
}

/// A big flat world without wind, and a standing character at the origin with the rifle and
/// the body's default zones.
fn range_and_shooter() -> (World, EntityId) {
    let mut w = World::new("range", 11);
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    let who = w
        .add_entity(EntityDraft {
            name: "shooter".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
                Component::HitZones(HitZones {
                    zones: HitZone::defaults().to_vec(),
                }),
                Component::Launcher(rifle()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, who)
}

/// A self-aided tourniquet on the right leg that takes one tick (the seconds are whole ticks,
/// rounded up).
fn one_tick_tourniquet(who: EntityId) -> Treat {
    Treat::tourniquet(who, "leg_right", 0.001)
}

/// One tick of the world, with the tourniquet asked for and the press of the fire mode set
/// as asked; the events since the start are taken and their names kept: the `treating` the
/// application is said with, then those of the tick.
fn one_tick(world: &World, who: EntityId, care: bool, press: bool) -> (Sim, Vec<&'static str>) {
    let mut sim = Sim::new(world.clone()).unwrap();
    if care {
        sim.treat(who, one_tick_tourniquet(who)).unwrap();
    }
    if press {
        sim.set_input(
            who,
            Input {
                fire_mode: true,
                ..Input::default()
            },
        )
        .unwrap();
    }
    sim.step(1);
    let names = sim.take_events().iter().map(|e| e.kind.name()).collect();
    (sim, names)
}

#[test]
fn a_press_of_the_fire_mode_and_a_tourniquet_take_effect_in_one_tick_and_the_hash_tells_them_apart()
{
    let (world, who) = range_and_shooter();
    assert_eq!(one_tick_tourniquet(who).ticks(), 1, "one tick");

    let (nothing, names) = one_tick(&world, who, false, false);
    assert_eq!(names, Vec::<&str>::new(), "{names:?}");
    assert_eq!(nothing.fire_mode(who), Some(FireMode::Safe));
    assert_eq!(nothing.tourniquets(who).count(), 0);

    let (only_press, _) = one_tick(&world, who, false, true);
    assert_eq!(only_press.fire_mode(who), Some(FireMode::Semi));
    assert_eq!(only_press.tourniquets(who).count(), 0);

    let (only_care, names) = one_tick(&world, who, true, false);
    assert_eq!(names, ["treating", "treated"], "{names:?}");
    assert_eq!(only_care.fire_mode(who), Some(FireMode::Safe));
    assert_eq!(only_care.tourniquets(who).count(), 1);

    // Both in one tick: the care's event of the tick, the zone closed, and the mode stepped.
    let (both, names) = one_tick(&world, who, true, true);
    assert_eq!(names, ["treating", "treated"], "{names:?}");
    assert_eq!(both.fire_mode(who), Some(FireMode::Semi));
    assert_eq!(both.tourniquets(who).count(), 1);
    assert!(both.treating(who).is_none(), "done, nothing being applied");

    // The hash says each of the four ticks from the others.
    let hashes = [
        nothing.state_hash(),
        only_press.state_hash(),
        only_care.state_hash(),
        both.state_hash(),
    ];
    let labels = ["nothing", "only the press", "only the care", "both"];
    for (i, a) in hashes.iter().enumerate() {
        for (j, b) in hashes.iter().enumerate().skip(i + 1) {
            assert_ne!(a, b, "{} and {} are one state", labels[i], labels[j]);
        }
    }

    // The same again: the same hashes.
    let (again, _) = one_tick(&world, who, true, true);
    assert_eq!(again.state_hash(), hashes[3], "a replay of both");
}
