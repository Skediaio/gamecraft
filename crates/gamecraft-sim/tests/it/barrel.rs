//! The speed of a round at the barrel that fires it (`docs/design/ballistics.md`, *The
//! barrel*): the same round leaves a short barrel and a long one at the two speeds its card
//! gives, in closed form; a card or a launcher that says nothing of a barrel flies as it
//! always did, hash for hash; a round that would leave a barrel at nothing is refused by
//! name, and the magazine stands.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::at_rest;
use gamecraft_sim::{Input, Sim, Switch, aim};
use gamecraft_world::{Ammo, Character, Component, EntityDraft, EntityId, Launcher, World};

/// A launcher from its JSON: without spread, five rounds, firing north from 1.5 m up.
fn launcher(json: serde_json::Value) -> Launcher {
    let mut all = serde_json::json!({
        "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 5, "reload_s": 1.0,
        "muzzle_height_m": 1.5, "max_flight_s": 60
    });
    for (key, value) in json.as_object().unwrap() {
        all[key] = value.clone();
    }
    serde_json::from_value(all).unwrap()
}

/// `base` with the fields of `fields` over them.
fn with(base: serde_json::Value, fields: serde_json::Value) -> serde_json::Value {
    let mut all = base;
    for (key, value) in fields.as_object().unwrap() {
        all[key] = value.clone();
    }
    all
}

/// The 5.56 mm M855: 922 m/s given at a 0.51 m barrel, 300 m/s per metre from there.
const M855: &str = r#"{
    "id": "m855", "name": "a ball round", "calibre": "standard",
    "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
    "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
}"#;

/// A big flat world without wind, with the catalog handed over.
fn range(catalog: Vec<serde_json::Value>) -> World {
    let mut w = World::new("barrel", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.set_ammo_catalog(
        catalog
            .into_iter()
            .map(|json| serde_json::from_value(json).unwrap())
            .collect(),
    );
    w
}

/// A launcher on a post at the origin, firing north.
fn gun_in(w: &mut World, name: &str, launcher: Launcher) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: [0.0, 0.0, 0.0],
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The speed of a projectile fired level north along -Z, from its velocity.
fn speed(p: &gamecraft_sim::Projectile) -> f64 {
    assert!(
        p.velocity[0].abs() < 1e-12 && p.velocity[1].abs() < 1e-12,
        "{p:?}"
    );
    -p.velocity[2]
}

/// The launcher of `id`.
fn launcher_of(sim: &Sim, id: EntityId) -> Launcher {
    sim.world()
        .entity(id)
        .and_then(|e| e.launcher())
        .cloned()
        .unwrap()
}

/// The launcher of the shot as [`aim::solve`] flies it: with the round's speed at its barrel
/// where its own number was, and none of the barrel's arithmetic left.
fn gun(launcher: &Launcher, muzzle_velocity_mps: f64) -> Launcher {
    let mut gun = launcher.clone();
    gun.muzzle_velocity_mps = muzzle_velocity_mps;
    gun.barrel_m = None;
    gun.reference_barrel_m = None;
    gun.velocity_per_barrel_m = None;
    gun
}

/// The speed of the M855 at a `barrel`: the card's 922 m/s, 300 m/s per metre from 0.51 m.
fn m855_at(barrel_m: f64) -> f64 {
    922.0 + 300.0 * (barrel_m - 0.51)
}

/// The same round from a 0.37 m and a 0.51 m barrel leaves at the two speeds the card's
/// numbers give: 922 m/s at the barrel the card names, bit for bit, and 880 m/s from the
/// short one; a launcher that says no barrel gets the card's number, as it always did.
#[test]
fn the_same_round_leaves_two_barrels_at_the_two_speeds_of_its_card() {
    let card: serde_json::Value = serde_json::from_str(M855).unwrap();
    let mut w = range(vec![card]);
    let naming = |barrel: Option<f64>| {
        launcher(serde_json::json!({
            // The launcher's own numbers are not the round's: nothing of them flies.
            "muzzle_velocity_mps": 500, "mass_kg": 0.02, "ballistic_coefficient": 300,
            "ammo": "m855", "barrel_m": barrel,
        }))
    };
    let rifle = gun_in(&mut w, "rifle", naming(Some(0.51)));
    let carbine = gun_in(&mut w, "carbine", naming(Some(0.37)));
    let unsaid = gun_in(&mut w, "unsaid", naming(None));
    // A launcher of before: its own round, the card's numbers, and no barrel.
    let plain = gun_in(
        &mut w,
        "plain",
        launcher(serde_json::json!({
            "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135
        })),
    );
    let card: Ammo = serde_json::from_str(M855).unwrap();
    assert_eq!(card.muzzle_velocity_at(Some(0.37)), m855_at(0.37));
    let mut sim = Sim::new(w).unwrap();
    for (id, expected) in [
        (rifle, 922.0),
        (carbine, 880.0),
        (unsaid, 922.0),
        (plain, 922.0),
    ] {
        let next = sim.next_card(id).unwrap();
        assert_eq!(next.muzzle_velocity_mps, expected, "{next:?}");
        assert_eq!(sim.shot_velocity_mps(id), Some(expected));
        sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    }
    let fired: Vec<f64> = sim.projectiles().iter().map(speed).collect();
    // Closed form: 922 and 922 - 300 * 0.14 = 880 m/s.
    assert_eq!(fired[0], 922.0);
    assert!((fired[1] - 880.0).abs() < 1e-9, "{}", fired[1]);
    // The same arithmetic as the card's, bit for bit.
    assert_eq!(fired[1], m855_at(0.37));
    assert_eq!(fired[1], 922.0 + 300.0 * (0.37 - 0.51));
    // A launcher that says no barrel, and a launcher of before: the card's own number.
    assert_eq!((fired[2], fired[3]), (922.0, 922.0));
    assert_eq!(fired[2].to_bits(), 922.0f64.to_bits());
    // The round flies with its card's mass and coefficient, from any barrel.
    let p = sim.projectiles()[1].clone();
    assert_eq!((p.mass_kg, p.ballistic_coefficient), (0.004, 135.0));
    assert_eq!(sim.projectiles()[3].mass_kg, 0.004);
}

/// A launcher's own round changes with its barrel the same way, where its own card says at
/// which barrel its number holds and how it changes; a barrel alone and a reference alone
/// change nothing.
#[test]
fn a_launchers_own_round_changes_with_its_barrel() {
    let own = serde_json::json!({
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
    });
    let mut w = range(Vec::new());
    let rifle = gun_in(
        &mut w,
        "rifle",
        launcher(with(own.clone(), serde_json::json!({"barrel_m": 0.51}))),
    );
    let carbine = gun_in(
        &mut w,
        "carbine",
        launcher(with(own, serde_json::json!({"barrel_m": 0.37}))),
    );
    // The barrel alone, with nothing that changes: the number as it is.
    let barrel_only = gun_in(
        &mut w,
        "barrel only",
        launcher(serde_json::json!({"muzzle_velocity_mps": 922, "barrel_m": 0.2})),
    );
    // The reference alone: the number at any barrel.
    let reference_only = gun_in(
        &mut w,
        "reference only",
        launcher(serde_json::json!({"muzzle_velocity_mps": 922, "reference_barrel_m": 0.51})),
    );
    let mut sim = Sim::new(w).unwrap();
    for id in [rifle, carbine, barrel_only, reference_only] {
        sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    }
    let fired: Vec<f64> = sim.projectiles().iter().map(speed).collect();
    assert_eq!(fired[0].to_bits(), 922.0f64.to_bits());
    assert_eq!(fired[1], m855_at(0.37));
    assert_eq!(fired[2].to_bits(), 922.0f64.to_bits());
    assert_eq!(fired[3].to_bits(), 922.0f64.to_bits());
}

/// Its drop at 300 m differs as the flight time says: nearly without drag the time of flight
/// is 300 m over the speed and the drop half a g t², for each barrel, and the flight itself
/// is the vacuum parabola at each speed.
#[test]
fn the_drop_at_300_m_differs_as_the_flight_time_says() {
    let mut card: serde_json::Value = serde_json::from_str(M855).unwrap();
    card["ballistic_coefficient"] = serde_json::json!(100000.0);
    let mut w = range(vec![card]);
    let naming = |barrel: f64| {
        launcher(serde_json::json!({
            "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
            "ammo": "m855", "barrel_m": barrel,
        }))
    };
    let rifle = gun_in(&mut w, "rifle", naming(0.51));
    let carbine = gun_in(&mut w, "carbine", naming(0.37));
    let mut sim = Sim::new(w).unwrap();
    let (g, range_m) = (9.81, 300.0);
    let mut drops = Vec::new();
    for (id, v) in [(rifle, 922.0), (carbine, m855_at(0.37))] {
        // The firing solution of the round at that barrel, to a screen 300 m away, level.
        let gun = gun(&launcher_of(&sim, id), v);
        let solved = aim::solve(
            sim.world(),
            None,
            [0.0, 1.5, 0.0],
            &gun,
            [0.0, 1.5, -range_m],
        );
        assert!(solved.reachable, "{solved:?}");
        let t = range_m / v;
        assert!(
            (solved.time_of_flight_s - t).abs() <= 1e-3 * t,
            "{} vs {t}",
            solved.time_of_flight_s
        );
        assert!(
            (solved.drop_m - 0.5 * g * t * t).abs() <= 1e-3 * solved.drop_m,
            "{} vs {}",
            solved.drop_m,
            0.5 * g * t * t
        );
        drops.push(solved.drop_m);
        // And the flight: after a third of a second the level shot is v/3 along and fallen
        // as a vacuum drop would be, from the muzzle 1.5 m up.
        sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    }
    let (long, short) = (drops[0], drops[1]);
    assert!(short > long, "{short} vs {long}");
    // As the flight time says: the drops are as the squares of their times.
    let times = 922.0 / m855_at(0.37);
    let ratio = times * times;
    assert!(
        (short / long - ratio).abs() <= 2e-3 * ratio,
        "{short} / {long} vs {ratio}"
    );
    sim.step(20);
    let third = 1.0 / 3.0;
    for (at, v) in [(0usize, 922.0), (1, m855_at(0.37))] {
        let p = sim.projectiles()[at].clone();
        assert!(
            (p.position[2] + v * third).abs() < 0.5,
            "z {:?}",
            p.position
        );
        assert!(
            (p.position[1] - (1.5 - 0.5 * g * third * third)).abs() < 0.01,
            "y {:?}",
            p.position
        );
    }
}

/// A card and a launcher without the barrel's fields fly as they always did, and a round
/// fired from the barrel its card names flies as the card's own number: bit for bit, flight
/// by flight, and to the same state hash.
#[test]
fn cards_and_launchers_without_a_barrel_keep_their_flight_and_hash() {
    let plain = serde_json::json!({
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "dispersion_mrad": 0.5
    });
    let card: serde_json::Value = serde_json::from_str(M855).unwrap();
    // The launcher of before; the same launcher saying a barrel while its round says nothing
    // of barrels; the round that changes with the barrel, fired from the barrel its card
    // names, by a launcher naming it and by one whose own card it is.
    let cases = [
        plain.clone(),
        with(plain.clone(), serde_json::json!({"barrel_m": 0.2})),
        with(
            plain.clone(),
            serde_json::json!({"ammo": "m855", "barrel_m": 0.51}),
        ),
        with(
            plain.clone(),
            serde_json::json!({
                "barrel_m": 0.51, "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
            }),
        ),
    ];
    let mut flights = Vec::new();
    let mut hashes = Vec::new();
    for launcher_json in cases {
        let mut w = range(vec![card.clone()]);
        let id = gun_in(&mut w, "gun", launcher(launcher_json));
        let mut sim = Sim::new(w).unwrap();
        let mut flight = Vec::new();
        for _ in 0..5 {
            sim.fire(id, Some(0.0), Some(0.5)).unwrap();
            for _ in 0..9 {
                sim.step(1);
                flight.push(
                    sim.projectiles()
                        .iter()
                        .map(|p| (p.position, p.velocity))
                        .collect::<Vec<_>>(),
                );
            }
        }
        sim.step(300);
        assert_eq!(sim.magazine_of(id).unwrap().shots, 5);
        assert!(sim.projectiles().is_empty());
        hashes.push(sim.state_hash());
        flights.push(flight);
    }
    // Rounds really flew in the reference flight.
    assert!(
        flights[0]
            .iter()
            .flatten()
            .any(|(position, _)| position[2] < -1.0)
    );
    for (which, flight) in flights.iter().enumerate().skip(1) {
        assert_eq!(flight, &flights[0], "{which}");
    }
    for (which, hash) in hashes.iter().enumerate().skip(1) {
        assert_eq!(hash, &hashes[0], "{which}");
    }
}

/// A round that would leave a launcher's barrel at nothing is refused: `sim.fire` answers an
/// error naming the round and the barrel, and a held trigger says it once; the magazine
/// stands.
#[test]
fn a_round_that_would_leave_at_nothing_is_refused_by_name() {
    // 100 m/s at 1 m, 200 m/s less per metre of barrel: nothing leaves a 1.5 m barrel.
    let slow = serde_json::json!({
        "id": "slow", "name": "a slow round", "calibre": "standard",
        "muzzle_velocity_mps": 100, "mass_kg": 0.02, "ballistic_coefficient": 50,
        "reference_barrel_m": 1.0, "velocity_per_barrel_m": -200.0
    });
    let short = serde_json::json!({"ammo": "slow", "barrel_m": 1.5});
    let mut w = range(vec![slow]);
    let post = gun_in(&mut w, "post", launcher(short.clone()));
    let shooter = w
        .add_entity(EntityDraft {
            name: "shooter".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(at_rest(Character::default())),
                Component::Launcher(launcher(short)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    let error = sim
        .fire(post, Some(0.0), Some(0.0))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("\"slow\"") && error.contains("1.5 m barrel") && error.contains("0 m/s"),
        "{error}"
    );
    assert!(sim.projectiles().is_empty());
    let magazine = sim.magazine_of(post).unwrap();
    assert_eq!((magazine.left, magazine.shots), (5, 0));
    assert!(sim.last_shot(post).is_none());
    // A character holding the trigger: said once, as a problem, and nothing is fired.
    sim.set_input(
        shooter,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(30);
    let problems: Vec<&String> = sim
        .problems()
        .iter()
        .filter(|p| p.contains("\"slow\""))
        .collect();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("barrel_m"), "{problems:?}");
    assert!(sim.projectiles().is_empty());
    assert_eq!(sim.magazine_of(shooter).unwrap().shots, 0);
}

/// A launcher's zero is solved for its own round at its barrel, and for the number it
/// states where nothing changes with the barrel: the elevation of before, bit for bit.
#[test]
fn the_zero_is_solved_for_the_launchers_own_round_at_its_barrel() {
    let zeroed = serde_json::json!({
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "sight_height_m": 0.065, "zero_m": 300
    });
    let mut w = range(Vec::new());
    let plain = gun_in(&mut w, "plain", launcher(zeroed.clone()));
    let carbine = gun_in(
        &mut w,
        "carbine",
        launcher(with(
            zeroed.clone(),
            serde_json::json!({
                "barrel_m": 0.37, "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
            }),
        )),
    );
    let rifle = gun_in(
        &mut w,
        "rifle",
        launcher(with(
            zeroed,
            serde_json::json!({
                "barrel_m": 0.51, "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
            }),
        )),
    );
    let sim = Sim::new(w).unwrap();
    let of = |id| sim.zero_elevation_deg(id, &launcher_of(&sim, id));
    let (plain, carbine, rifle) = (of(plain), of(carbine), of(rifle));
    assert!(
        (plain - aim::zero_elevation_deg(922.0, 135.0, 0.065, 300.0)).abs() < 1e-15,
        "{plain}"
    );
    assert_eq!(rifle.to_bits(), plain.to_bits());
    assert!(
        (carbine - aim::zero_elevation_deg(m855_at(0.37), 135.0, 0.065, 300.0)).abs() < 1e-15,
        "{carbine}"
    );
    // The slower round needs more elevation.
    assert!(carbine > plain, "{carbine} vs {plain}");
}

/// The slot in a character's hands says the barrel: the next shot's card follows the slot,
/// each at its own barrel.
#[test]
fn a_carried_weapons_slot_says_its_barrel() {
    let card: serde_json::Value = serde_json::from_str(M855).unwrap();
    let mut w = range(vec![card]);
    let slot = |name: &str, barrel: f64| {
        serde_json::json!({
            "name": name, "launcher": {"ammo": "m855", "barrel_m": barrel, "dispersion_mrad": 0}
        })
    };
    let weapons: Component = serde_json::from_value(serde_json::json!({
        "type": "weapons",
        "slots": [slot("rifle", 0.51), slot("carbine", 0.37)],
        "active": 0
    }))
    .unwrap();
    let carrier = w
        .add_entity(EntityDraft {
            name: "carrier".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Character(at_rest(Character::default())), weapons],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.shot_velocity_mps(carrier), Some(922.0));
    // The carbine comes into the hands with the tick that takes the press.
    sim.set_input(
        carrier,
        Input {
            weapon: Some(Switch::named("carbine")),
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(sim.shot_velocity_mps(carrier), Some(m855_at(0.37)));
    // After the switch (0.8 s), a shot leaves at the carbine's speed.
    sim.step(60);
    sim.set_input(
        carrier,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let p = sim.projectiles()[0].clone();
    assert!((-p.velocity[2] - m855_at(0.37)).abs() < 1e-9, "{p:?}");
}
