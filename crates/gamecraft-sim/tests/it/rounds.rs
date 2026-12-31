//! The round in the shot (`docs/design/ballistics.md`, *The round in the shot*): a launcher
//! that names ammunition fires the rounds of its magazine in order, each with its own card;
//! a blank is a shot without a projectile, an inert round a dry pull that cycles it out; a
//! round nobody handed a card of is refused by name; and the round's id enters the state hash
//! only where the launcher names ammunition.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::add_character;
use gamecraft_sim::{Event, EventKind, Input, Sim};
use gamecraft_world::{
    Ammo, Character, Component, EntityDraft, EntityId, Launcher, WeaponSlot, Weapons, World,
};

/// A launcher without spread on a post, firing north.
fn gun_in(w: &mut World, launcher: Launcher) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: [0.0, 0.0, 0.0],
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A launcher without spread: 800 m/s, 10 g, G7 200 kg/m2, five rounds.
fn plain() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.01,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 5,
        reload_s: 1.0,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        ..Launcher::default()
    }
}

/// A catalog round from its JSON.
fn round(json: serde_json::Value) -> Ammo {
    serde_json::from_value(json).unwrap()
}

/// A ball round with the launcher's own card.
fn ball() -> Ammo {
    round(serde_json::json!({
        "id": "ball", "name": "a ball round", "calibre": "standard",
        "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0
    }))
}

/// A tracer round: slower and heavier, with a red tracer from 10 to 300 m.
fn tracer() -> Ammo {
    round(serde_json::json!({
        "id": "tracer", "name": "a tracer round", "calibre": "standard",
        "muzzle_velocity_mps": 760.0, "mass_kg": 0.012, "ballistic_coefficient": 150.0,
        "tracer": {"color": [1.0, 0.1, 0.05], "ignite_m": 10.0, "burnout_m": 300.0, "length_m": 32.0}
    }))
}

fn blank() -> Ammo {
    round(serde_json::json!({
        "id": "blank", "name": "a blank", "calibre": "standard", "fires": "blank",
        "mass_kg": 0.001
    }))
}

fn dummy() -> Ammo {
    round(serde_json::json!({
        "id": "dummy", "name": "an inert round", "calibre": "standard", "fires": "none"
    }))
}

/// A big flat world without wind, with the catalog handed over.
fn range(catalog: Vec<Ammo>) -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.set_ammo_catalog(catalog);
    w
}

fn hits(events: &[Event]) -> Vec<EventKind> {
    events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::Hit { .. }))
        .map(|e| e.kind.clone())
        .collect()
}

fn heard(events: &[Event]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::Heard { .. }))
        .count()
}

/// The one shot the gun was told of since the last call.
fn shot(sim: &mut Sim, gun: EntityId) -> gamecraft_sim::Shots {
    let fired = sim.take_fired();
    assert_eq!(fired.len(), 1, "one shot told: {fired:?}");
    assert_eq!(fired[0].entity, gun);
    fired.into_iter().next().unwrap()
}

#[test]
fn switching_weapons_keeps_each_slots_round_sequence() {
    let rifle = Launcher {
        magazine: 3,
        loadout: Some(vec![
            gamecraft_world::AmmoRun {
                ammo: "ball".into(),
                n: 2,
            },
            gamecraft_world::AmmoRun {
                ammo: "tracer".into(),
                n: 1,
            },
        ]),
        ..plain()
    };
    let slot = |name: &str, launcher| WeaponSlot {
        name: name.into(),
        launcher,
        model: None,
        held_socket: None,
        stowed_socket: None,
        attachments: Vec::new(),
        switch_s: 0.1,
    };
    let mut w = range(vec![ball(), tracer()]);
    let listener = add_character(&mut w, [5.0, 0.0, 5.0]);
    let who = w
        .add_entity(EntityDraft {
            name: "carrier".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Weapons(Weapons {
                    slots: vec![slot("rifle", rifle), slot("sidearm", plain())],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..2 {
        sim.fire(who, None, None).unwrap();
        assert_eq!(shot(&mut sim, who).round.as_deref(), Some("ball"));
        assert!(sim.take_events().iter().any(|e| matches!(
            &e.kind,
            EventKind::Heard { who: Some(id), target, round: Some(round), .. }
                if *id == listener && *target == who && round == "ball"
        )));
        sim.step(7);
    }
    for (name, expected) in [("sidearm", None), ("rifle", Some("tracer"))] {
        sim.set_input(
            who,
            Input {
                weapon: Some(gamecraft_sim::weapons::Switch::named(name)),
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(10);
        sim.fire(who, None, None).unwrap();
        assert_eq!(shot(&mut sim, who).round.as_deref(), expected);
        assert!(sim.take_events().iter().any(|e| matches!(
            &e.kind,
            EventKind::Heard { who: Some(id), target, round, .. }
                if *id == listener && *target == who && round.as_deref() == expected
        )));
    }
    assert_eq!(sim.slot_magazine(who, 0).unwrap().shots, 3);
    assert_eq!(sim.slot_magazine(who, 1).unwrap().shots, 1);
}

#[test]
fn a_loadout_fires_its_rounds_in_order_and_tells_each() {
    let launcher = Launcher {
        magazine: 30,
        loadout: Some(vec![
            gamecraft_world::AmmoRun {
                ammo: "ball".into(),
                n: 25,
            },
            gamecraft_world::AmmoRun {
                ammo: "tracer".into(),
                n: 5,
            },
        ]),
        ..plain()
    };
    let mut w = range(vec![ball(), tracer(), blank(), dummy()]);
    let gun = gun_in(&mut w, launcher.clone());
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.next_round(gun), Some("ball"));
    for index in 0..30 {
        let expected = if index < 25 { "ball" } else { "tracer" };
        assert_eq!(sim.next_round(gun), Some(expected), "round {index}");
        let id = sim
            .fire(gun, Some(0.0), Some(0.0))
            .unwrap()
            .expect("a projectile");
        assert_eq!(Some(id as usize), Some(index + 1), "ids count from 1");
        let told = shot(&mut sim, gun);
        assert!(told.fired.fires(), "{told:?}");
        assert_eq!(told.round.as_deref(), Some(expected));
        let p = sim.projectiles().last().unwrap().clone();
        assert_eq!(p.round.as_deref(), Some(expected));
        let (mass, bc, speed, tracer) = if expected == "ball" {
            (0.01, 200.0, 800.0, None)
        } else {
            (0.012, 150.0, 760.0, Some([1.0, 0.1, 0.05]))
        };
        assert_eq!((p.mass_kg, p.ballistic_coefficient), (mass, bc));
        assert_eq!(p.tracer.map(|t| t.color), tracer);
        let v = p.velocity;
        let speed_now = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!((speed_now - speed).abs() < 1e-9);
        // The launcher's own numbers stay its: the damage per joule is the launcher's.
        assert_eq!(p.damage_per_joule, launcher.damage_per_joule);
        sim.step(7);
        // What the earlier rounds hit was the ground of the clear range, never a thing.
        assert!(
            hits(&sim.take_events())
                .iter()
                .all(|hit| matches!(hit, EventKind::Hit { target: None, .. })),
            "only the ground"
        );
    }
    // The magazine is empty: nothing is next until the reload refills it, and then the
    // first round of the full magazine is a ball round again.
    assert_eq!(sim.magazine(gun).unwrap().left, 0);
    assert_eq!(sim.next_round(gun), None);
    assert!(sim.fire(gun, None, None).is_err());
    sim.step(60);
    assert_eq!(sim.magazine(gun).unwrap().left, 30);
    assert_eq!(
        sim.next_round(gun),
        Some("ball"),
        "a full magazine starts over"
    );
    assert_eq!(sim.fire(gun, None, None).unwrap(), Some(31));
    let told = shot(&mut sim, gun);
    assert!(told.fired.fires() && !told.fired.reloads(), "{told:?}");
    assert_eq!(told.round.as_deref(), Some("ball"));
}

#[test]
fn a_blank_hits_nothing_and_a_ball_round_does() {
    // A blank: the report of a shot, heard by a character nearby, but nothing flies.
    let mut w = range(vec![ball(), blank()]);
    let near = add_character(&mut w, [5.0, 0.0, 5.0]);
    let gun = gun_in(
        &mut w,
        Launcher {
            ammo: Some("blank".into()),
            magazine: 1,
            ..plain()
        },
    );
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.fire(gun, Some(0.0), Some(0.0)).unwrap(), None);
    let told = shot(&mut sim, gun);
    assert!(
        told.fired.fires() && told.fired.reloads(),
        "a shot that empties it: {told:?}"
    );
    assert!(!told.fired.is_dry());
    assert_eq!(told.round.as_deref(), Some("blank"));
    assert_eq!(
        sim.magazine(gun).unwrap().left,
        0,
        "the blank was a round of it"
    );
    assert!(sim.projectiles().is_empty());
    sim.step(120);
    let events = sim.take_events();
    assert!(hits(&events).is_empty(), "a blank hits nothing");
    assert_eq!(heard(&events), 1, "but it is heard within the sound range");
    assert!(matches!(
        events.iter().find(|e| matches!(e.kind, EventKind::Heard { .. })).map(|e| &e.kind),
        Some(EventKind::Heard { who: Some(who), .. }) if *who == near
    ));
    // A ball round from the same launcher: a projectile flies and hits what stands before it.
    let mut w = range(vec![ball(), blank()]);
    let wall = common::add_shape(
        &mut w,
        gamecraft_world::ShapeKind::Box,
        [40.0, 30.0, 1.0],
        [0.0, 0.0, -100.0],
        0.0,
        true,
    );
    let _behind = add_character(&mut w, [0.0, 0.0, -150.0]);
    let gun = gun_in(
        &mut w,
        Launcher {
            ammo: Some("ball".into()),
            ..plain()
        },
    );
    let mut sim = Sim::new(w).unwrap();
    let id = sim
        .fire(gun, Some(0.0), Some(0.0))
        .unwrap()
        .expect("a projectile");
    assert_eq!(id, sim.projectiles()[0].id);
    let mut found = None;
    for _ in 0..60 {
        sim.step(1);
        if let Some(hit) = hits(&sim.take_events()).into_iter().next() {
            found = Some(hit);
            break;
        }
    }
    let Some(EventKind::Hit {
        target, shooter, ..
    }) = found
    else {
        panic!("the ball round hits the wall");
    };
    assert_eq!((target, shooter), (Some(wall), gun), "{found:?}");
}

#[test]
fn an_inert_round_is_a_dry_pull_that_cycles_it_out() {
    let mut w = range(vec![ball(), dummy()]);
    let gun = gun_in(
        &mut w,
        Launcher {
            magazine: 3,
            loadout: Some(vec![
                gamecraft_world::AmmoRun {
                    ammo: "dummy".into(),
                    n: 1,
                },
                gamecraft_world::AmmoRun {
                    ammo: "ball".into(),
                    n: 2,
                },
            ]),
            ..plain()
        },
    );
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.next_round(gun), Some("dummy"));
    assert_eq!(
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap(),
        None,
        "nothing left the muzzle"
    );
    let told = shot(&mut sim, gun);
    assert!(
        told.fired.is_dry() && !told.fired.fires(),
        "a dry pull: {told:?}"
    );
    assert!(!told.fired.reloads());
    assert_eq!(told.round.as_deref(), Some("dummy"));
    assert!(sim.projectiles().is_empty());
    assert_eq!(
        sim.magazine(gun).unwrap().left,
        2,
        "cycled out of the magazine"
    );
    // The next round is chambered: a ball round, and it fires.
    assert_eq!(sim.next_round(gun), Some("ball"));
    assert!(sim.fire(gun, None, None).is_err(), "not before its rate");
    sim.step(7);
    assert_eq!(sim.fire(gun, Some(0.0), Some(0.0)).unwrap(), Some(1));
    assert!(shot(&mut sim, gun).fired.fires());
    // A character holding the trigger on a magazine of dummies: one dry pull per round,
    // each cycling the next in; nothing ever flies. The press is spent, as a semi press is.
    let mut w = range(vec![ball(), dummy()]);
    let holder = w
        .add_entity(EntityDraft {
            name: "holder".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Launcher(Launcher {
                    ammo: Some("dummy".into()),
                    magazine: 2,
                    ..plain()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        holder,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let fired = sim.take_fired();
    assert_eq!(fired.len(), 1);
    assert!(
        fired[0].fired.is_dry() && !fired[0].fired.fires(),
        "{fired:?}"
    );
    assert_eq!(fired[0].round.as_deref(), Some("dummy"));
    sim.step(5);
    assert!(
        sim.take_fired().is_empty(),
        "nothing before the action's rate"
    );
    sim.step(1);
    let fired = sim.take_fired();
    assert_eq!(
        fired.len(),
        1,
        "the second round is cycled a rate later, told like a shot: {fired:?}"
    );
    assert!(
        fired[0].fired.is_dry() && fired[0].fired.reloads() && !fired[0].fired.fires(),
        "{fired:?}"
    );
    assert_eq!(fired[0].round.as_deref(), Some("dummy"));
    assert_eq!(sim.magazine(holder).unwrap().left, 0);
    assert!(sim.projectiles().is_empty(), "nothing flew");
    // The magazine is empty: the trigger, still held, is a pull on an empty magazine, told
    // once while it lasts, without a round.
    sim.step(1);
    let fired = sim.take_fired();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert!(
        fired[0].fired.is_dry() && !fired[0].fired.reloads(),
        "{fired:?}"
    );
    assert_eq!(fired[0].round, None);
    sim.step(5);
    assert!(sim.take_fired().is_empty(), "said once while it lasts");
    // After the reload the trigger, still held, cycles the refilled magazine out the same
    // way: the latest pull told is a dry one, nothing ever flies.
    sim.step(60);
    let fired = sim.take_fired();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert!(
        fired[0].fired.is_dry() && !fired[0].fired.fires(),
        "{fired:?}"
    );
    assert!(sim.projectiles().is_empty(), "nothing flew");
}

#[test]
fn a_round_with_an_equal_card_flies_as_the_launcher_did() {
    let fly = |launcher: Launcher, catalog: Vec<Ammo>, pitch_deg: f64| -> Sim {
        let mut w = range(catalog);
        let gun = gun_in(&mut w, launcher);
        let mut sim = Sim::new(w).unwrap();
        sim.fire(gun, Some(0.0), Some(pitch_deg)).unwrap();
        sim
    };
    let naming = Launcher {
        ammo: Some("ball".into()),
        ..plain()
    };
    let mut own = fly(plain(), vec![ball()], 5.0);
    let mut named = fly(naming.clone(), vec![ball()], 5.0);
    let mut untold = fly(plain(), Vec::new(), 5.0);
    // The same flight, bit for bit, with and without the round named; a catalog handed
    // over and not named changes nothing either.
    for _ in 0..180 {
        own.step(1);
        named.step(1);
        untold.step(1);
        let (a, b, c) = (
            own.projectiles()[0].clone(),
            named.projectiles()[0].clone(),
            untold.projectiles()[0].clone(),
        );
        assert_eq!(a.position, b.position);
        assert_eq!(a.velocity, c.velocity);
        assert_eq!(b.velocity, c.velocity);
        assert_eq!(b.age_s, c.age_s);
        assert_eq!(a.round, None);
        assert_eq!(b.round.as_deref(), Some("ball"));
    }
    // The state hash of the world without a named round is the one it always was; the
    // round's id is in it where the launcher names ammunition, and nowhere else.
    assert_eq!(own.state_hash(), untold.state_hash());
    assert_ne!(own.state_hash(), named.state_hash());
    // A card of its own flies by it, not by the launcher's numbers: nearly without drag
    // (G7 100000), the level shot north at 700 m/s is 175 m along after a quarter of a
    // second, fallen as a vacuum drop would be, from the muzzle 1.5 m up.
    let flat = round(serde_json::json!({
        "id": "flat", "name": "a dragless round", "calibre": "standard",
        "muzzle_velocity_mps": 700.0, "mass_kg": 0.05, "ballistic_coefficient": 100000.0
    }));
    let flat_launcher = Launcher {
        ammo: Some("flat".into()),
        ..plain()
    };
    let mut sim = fly(flat_launcher, vec![flat], 0.0);
    let p = sim.projectiles()[0].clone();
    assert_eq!((p.mass_kg, p.ballistic_coefficient), (0.05, 100000.0));
    assert_eq!(p.muzzle, [0.0, 1.5, 0.0]);
    sim.step(15);
    let p = sim.projectiles()[0].clone();
    let (g, t) = (9.81, 0.25);
    assert!(
        (p.position[2] + 700.0 * t).abs() < 0.5,
        "z {:?}",
        p.position
    );
    assert!(
        (p.position[1] - (1.5 - 0.5 * g * t * t)).abs() < 0.01,
        "y {:?}",
        p.position
    );
    assert!((p.velocity[1] + g * t).abs() < 0.02, "vy {:?}", p.velocity);
}

#[test]
fn a_round_nobody_handed_a_card_of_is_refused_by_name() {
    let missing = || Launcher {
        ammo: Some("missing".into()),
        ..plain()
    };
    let mut w = range(vec![ball()]);
    let gun = gun_in(&mut w, missing());
    let holder = w
        .add_entity(EntityDraft {
            name: "holder".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Launcher(missing()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    let error = sim.fire(gun, None, None).unwrap_err().to_string();
    assert!(
        error.contains("missing") && error.contains(&gun.to_string()),
        "{error}"
    );
    assert_eq!(sim.magazine(gun).unwrap().left, 5, "the magazine stands");
    assert!(sim.take_fired().is_empty() && sim.projectiles().is_empty());
    // Held on a character, the problem is said once and the round stays chambered.
    assert!(sim.problems().is_empty());
    sim.set_input(
        holder,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(120);
    assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    let problem = sim.problems()[0].clone();
    assert!(
        problem.contains("missing") && problem.contains(&holder.to_string()),
        "{problem}"
    );
    assert!(sim.projectiles().is_empty());
    assert_eq!(sim.magazine(holder).unwrap().left, 5);
    assert!(sim.take_fired().is_empty(), "no shot, no dry pull");
}

/// The streak a picture draws of a round in flight ([`gamecraft_sim::Projectile::streak`]):
/// a ball round shows nothing, a tracer burns from its ignition to its burnout and not
/// beyond, and a launcher that names no ammunition keeps the streak of before.
#[test]
fn a_tracer_shows_between_its_ignition_and_its_burnout() {
    let named = Launcher {
        magazine: 4,
        loadout: Some(vec![
            gamecraft_world::AmmoRun {
                ammo: "ball".into(),
                n: 2,
            },
            gamecraft_world::AmmoRun {
                ammo: "tracer".into(),
                n: 2,
            },
        ]),
        ..plain()
    };
    let mut w = range(vec![ball(), tracer()]);
    let gun = gun_in(&mut w, named);
    let mut sim = Sim::new(w).unwrap();
    // Three shots a rate apart: two ball rounds, then the tracer (id 3, the ids count
    // from 1). Nothing shows of the ball rounds; the tracer, at the muzzle, is not alight.
    for id in 1..=3 {
        assert_eq!(sim.fire(gun, Some(0.0), Some(0.0)).unwrap(), Some(id));
        if id < 3 {
            sim.step(6);
        }
        let p = sim
            .projectiles()
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .unwrap();
        if id <= 2 {
            assert_eq!(p.round.as_deref(), Some("ball"));
            assert_eq!(p.tracer, None);
            assert_eq!(p.streak(0.0), None, "a ball round");
        } else {
            assert_eq!(p.streak(0.0), None, "not alight at the muzzle");
        }
    }
    let tracer_of = |sim: &Sim| sim.projectiles().iter().find(|p| p.id == 3).cloned();
    let downrange = |p: [f64; 3]| -p[2];
    // Steps until the tracer round is `flown_m` metres downrange.
    let fly_to = |sim: &mut Sim, flown_m: f64| {
        for _ in 0..60 {
            match tracer_of(sim) {
                Some(p) if downrange(p.position) < flown_m => sim.step(1),
                _ => break,
            }
        }
        tracer_of(sim).unwrap_or_else(|| panic!("the tracer round in flight at {flown_m} m"))
    };
    // Alight 10 m out: the streak runs from the ignition to the head.
    let p = fly_to(&mut sim, 20.0);
    assert_eq!(p.round.as_deref(), Some("tracer"));
    assert_eq!(p.tracer.as_ref().unwrap().ignite_m, 10.0);
    let s = p.streak(0.0).unwrap();
    assert!(
        (downrange(s.from) - 10.0).abs() < 0.4,
        "from the ignition: {:?}",
        s.from
    );
    assert!(
        (downrange(s.to) - downrange(p.position)).abs() < 1e-9,
        "up to the head"
    );
    assert_eq!(s.color, Some([1.0, 0.1, 0.05]));
    assert_eq!(s.age_s, p.age_s);
    // Half a tick ahead of its last tick, as the picture draws it between two ticks.
    let ahead = p.streak(0.5 * gamecraft_sim::DT).unwrap();
    assert!(downrange(ahead.to) > downrange(s.to) && ahead.age_s > s.age_s);
    assert!(
        (downrange(ahead.from) - 10.0).abs() < 0.4,
        "still from the ignition"
    );
    // Further on, the tail is a streak's length behind the head, no longer at the ignition.
    let p = fly_to(&mut sim, 200.0);
    let s = p.streak(0.0).unwrap();
    assert!(
        downrange(s.from) > 11.0 && (s.from[2] - s.to[2] - 32.0).abs() < 1e-3,
        "a streak's length behind the head: {:?} at {:?}",
        s,
        p.velocity
    );
    // The head is clipped at the burnout while the tail is still alight, and past it
    // nothing shows.
    let p = fly_to(&mut sim, 305.0);
    let s = p.streak(0.0).unwrap();
    assert!(
        (downrange(s.to) - 300.0).abs() < 0.5,
        "clipped at the burnout: {:?}",
        s.to
    );
    assert!(downrange(s.from) < 300.0);
    let _ = fly_to(&mut sim, 332.0);
    assert_eq!(tracer_of(&sim).unwrap().streak(0.0), None, "burnt out");

    // A launcher that names no ammunition: the streak of before, from the muzzle when young.
    let mut w = range(Vec::new());
    let gun = gun_in(&mut w, plain());
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    sim.step(1);
    let p = sim.projectiles().first().cloned().unwrap();
    assert_eq!(p.round, None);
    assert_eq!(p.muzzle, [0.0, 1.5, 0.0]);
    // A streak that says no length lasts `TRACER_STREAK_S` (four ticks): from the muzzle to
    // the head while the round is younger than that.
    let s = p.streak(0.0).unwrap();
    assert_eq!(s.color, None);
    assert_eq!(
        (s.width_m, s.brightness_cd, s.min_width_px),
        (
            gamecraft_world::TRACER_WIDTH_DEFAULT_M,
            gamecraft_world::TRACER_BRIGHTNESS_DEFAULT_CD,
            gamecraft_world::TRACER_MIN_WIDTH_PX[0],
        )
    );
    assert!(
        (s.from[2] - 0.0).abs() < 1e-9,
        "from the muzzle: {:?}",
        s.from
    );
    assert!((s.to[2] - p.position[2]).abs() < 1e-9, "to the head");
    for _ in 0..4 {
        sim.step(1);
    }
    let prev = sim.projectiles().first().unwrap().streak(0.0).unwrap();
    // Older than a streak: it reaches back `TRACER_STREAK_S` along the way the round goes
    // now, straight, so it is as long as the round is fast now times that (the round has
    // slowed a little since the muzzle, and the streak says so, not the distance flown).
    let [vx, vy, vz] = sim.projectiles().first().unwrap().velocity;
    let now = (vx * vx + vy * vy + vz * vz).sqrt() * gamecraft_world::TRACER_STREAK_S;
    let [dx, dy, dz] = [
        prev.from[0] - prev.to[0],
        prev.from[1] - prev.to[1],
        prev.from[2] - prev.to[2],
    ];
    let long = (dx * dx + dy * dy + dz * dz).sqrt();
    assert!(
        (long - now).abs() < 1e-9,
        "{prev:?}, {long} long, {now} by the speed now ({vx}, {vy}, {vz} m/s)"
    );
    sim.step(1);
    let next = sim.projectiles().first().unwrap().streak(0.0).unwrap();
    assert!(
        next.from[2] >= prev.to[2] - 0.05,
        "no gap: {:?} after {:?}",
        next.from,
        prev.to
    );
}

/// The magazine's visible top round shows the next round (`docs/design/clips.md`, *The top
/// round*): of a model's `round_top.<ammo id>` variants the next round's is drawn and the others
/// are out; an empty magazine takes them all out, the top round with them; a launcher that
/// names no ammunition leaves its top round in until its magazine is empty.
#[test]
fn the_top_round_shows_the_next_round() {
    use gamecraft_world::{Model, NodeBounds, NodePart};
    let asset = "models/rifle.glb";
    let node = |y: f64| NodePart {
        position: [0.0, y, -0.1],
        rotation: [0.0, 0.0, 0.0, 1.0],
        bounds: Some(NodeBounds {
            min: [-0.005, y - 0.01, -0.11],
            max: [0.005, y + 0.01, -0.09],
        }),
    };
    let mut w = range(vec![ball(), tracer(), dummy()]);
    w.set_model_nodes(
        [(
            asset.to_string(),
            [
                ("round_top".to_string(), node(1.0)),
                ("round_top.ball".to_string(), node(1.0)),
                ("round_top.tracer".to_string(), node(1.0)),
                ("round_top.dummy".to_string(), node(1.0)),
                ("magazine".to_string(), node(0.9)),
            ]
            .into(),
        )]
        .into(),
    );
    let rifle = |w: &mut World, launcher: Launcher, name: &str| {
        w.add_entity(EntityDraft {
            name: name.into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Model(Model::of(asset)),
                Component::Launcher(launcher),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let named = Launcher {
        magazine: 4,
        loadout: Some(vec![
            gamecraft_world::AmmoRun {
                ammo: "ball".into(),
                n: 2,
            },
            gamecraft_world::AmmoRun {
                ammo: "tracer".into(),
                n: 2,
            },
        ]),
        ..plain()
    };
    let gun = rifle(&mut w, named.clone(), "gun");
    let bare = rifle(&mut w, plain(), "bare");
    // A launcher whose model was not measured: nothing is said of its top round.
    let unmeasured = w
        .add_entity(EntityDraft {
            name: "unmeasured".into(),
            position: [50.0, 0.0, 0.0],
            components: vec![
                Component::Model(Model::of("models/other.glb")),
                Component::Launcher(named.clone()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    let out = |sim: &Sim, id: EntityId| sim.out_nodes().get(&id).cloned().unwrap_or_default();
    assert_eq!(sim.top_round(gun), Some((Some("ball".into()), true)));
    assert_eq!(
        out(&sim, gun),
        vec!["round_top.dummy", "round_top.tracer"],
        "the ball variant shows"
    );
    assert_eq!(sim.top_round(bare), Some((None, true)), "no round named");
    assert_eq!(
        out(&sim, bare),
        vec!["round_top.ball", "round_top.dummy", "round_top.tracer"],
        "a launcher that names no ammunition shows the plain top round only"
    );
    assert_eq!(sim.top_round(unmeasured), None);
    assert!(out(&sim, unmeasured).is_empty());

    // Two ball rounds, then two tracers.
    for shot in 1..=4 {
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
        sim.step(6);
        let next = match shot {
            1 => Some("ball"),
            2 | 3 => Some("tracer"),
            _ => None,
        };
        assert_eq!(
            sim.top_round(gun).map(|(r, _)| r),
            Some(next.map(str::to_owned))
        );
        let expected: Vec<&str> = match shot {
            1 => vec!["round_top.dummy", "round_top.tracer"],
            2 | 3 => vec!["round_top.ball", "round_top.dummy"],
            _ => vec![
                "round_top",
                "round_top.ball",
                "round_top.dummy",
                "round_top.tracer",
            ],
        };
        assert_eq!(out(&sim, gun), expected, "after shot {shot}");
    }
    // The reload puts a full magazine in: the first round is next again.
    sim.step(60);
    assert_eq!(out(&sim, gun), vec!["round_top.dummy", "round_top.tracer"]);
    // A bare launcher's top round goes out only with its empty magazine.
    for _ in 0..5 {
        sim.fire(bare, Some(0.0), Some(0.0)).unwrap();
        sim.step(6);
    }
    assert_eq!(
        out(&sim, bare),
        vec![
            "round_top",
            "round_top.ball",
            "round_top.dummy",
            "round_top.tracer"
        ],
        "an empty magazine"
    );
    assert_eq!(sim.top_round(bare), Some((None, false)));
}

/// The nodes that are out of the weapons are asked of the entities a launcher can act for
/// (a launcher, a carrier of weapons, a character, each with a model), which the simulation
/// lists when it takes a world over: not of every entity of the world, with every picture.
/// A rifle that comes with a change is asked from then on, and one that goes no longer.
#[test]
fn the_nodes_out_are_asked_of_the_armed_and_not_of_every_entity() {
    use gamecraft_world::{Model, NodeBounds, NodePart};
    let asset = "models/rifle.glb";
    let node = NodePart {
        position: [0.0, 1.0, -0.1],
        rotation: [0.0, 0.0, 0.0, 1.0],
        bounds: Some(NodeBounds {
            min: [-0.005, 0.99, -0.11],
            max: [0.005, 1.01, -0.09],
        }),
    };
    let mut w = range(vec![ball(), tracer()]);
    w.set_model_nodes(
        [(
            asset.to_string(),
            [
                ("round_top".to_string(), node),
                ("round_top.ball".to_string(), node),
                ("round_top.tracer".to_string(), node),
            ]
            .into(),
        )]
        .into(),
    );
    // A town of things that wear the rifle's model and fire nothing.
    for i in 0..2_000 {
        w.add_entity(EntityDraft {
            name: format!("crate {i}"),
            position: [10.0 + f64::from(i % 50) * 3.0, 0.0, f64::from(i / 50) * 3.0],
            components: vec![Component::Model(Model::of(asset))],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    let rifle = |w: &mut World, name: &str| {
        w.add_entity(EntityDraft {
            name: name.into(),
            components: vec![
                Component::Model(Model::of(asset)),
                Component::Launcher(plain()),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let first = rifle(&mut w, "first");
    let mut sim = Sim::new(w).unwrap();
    let asked = |sim: &Sim, what: &str| {
        let walks = gamecraft_world::entity_walks();
        let out = sim.out_nodes();
        assert_eq!(
            gamecraft_world::entity_walks() - walks,
            0,
            "{what}: the nodes that are out walked the 2 000 entities"
        );
        assert!(
            out.values().all(|nodes| !nodes.is_empty()),
            "{what}: {out:?}"
        );
        out.into_keys().collect::<Vec<EntityId>>()
    };
    assert_eq!(asked(&sim, "at the start"), vec![first]);

    let mut next = sim.world().clone();
    let second = rifle(&mut next, "second");
    sim.replace_world(next).unwrap();
    assert_eq!(asked(&sim, "a rifle came"), vec![first, second]);

    let mut next = sim.world().clone();
    next.remove_entity(first).unwrap();
    sim.replace_world(next).unwrap();
    assert_eq!(asked(&sim, "a rifle went"), vec![second]);
}

#[test]
fn switching_slots_preserves_each_magazines_round_order() {
    use gamecraft_sim::weapons::Switch;
    use gamecraft_world::{AmmoRun, Character, WeaponSlot, Weapons};

    let mut world = range(vec![ball(), tracer()]);
    let slot = |name: &str, launcher| WeaponSlot {
        name: name.into(),
        launcher,
        model: None,
        held_socket: None,
        stowed_socket: None,
        attachments: Vec::new(),
        switch_s: 0.1,
    };
    let rifle = Launcher {
        magazine: 3,
        loadout: Some(vec![
            AmmoRun {
                ammo: "ball".into(),
                n: 2,
            },
            AmmoRun {
                ammo: "tracer".into(),
                n: 1,
            },
        ]),
        ..plain()
    };
    let shooter = world
        .add_entity(EntityDraft {
            name: "shooter".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Weapons(Weapons {
                    slots: vec![slot("rifle", rifle), slot("sidearm", plain())],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..2 {
        sim.fire(shooter, None, None).unwrap().unwrap();
        assert_eq!(
            sim.last_shot(shooter).unwrap().round.as_deref(),
            Some("ball")
        );
        sim.step(8);
    }

    let switch = |sim: &mut Sim, index| {
        sim.set_input(
            shooter,
            Input {
                weapon: Some(Switch::index(index)),
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(8);
        assert_eq!(sim.carried(shooter).unwrap().active, index);
    };

    switch(&mut sim, 1);
    assert_eq!(sim.next_round(shooter), None);
    sim.fire(shooter, None, None).unwrap().unwrap();
    assert_eq!(sim.last_shot(shooter).unwrap().round, None);

    switch(&mut sim, 0);
    assert_eq!(sim.next_round(shooter), Some("tracer"));
    sim.set_input(
        shooter,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(
        sim.last_shot(shooter).unwrap().round.as_deref(),
        Some("tracer")
    );
    assert_eq!(sim.slot_magazine(shooter, 0).unwrap().shots, 3);
    assert_eq!(sim.slot_magazine(shooter, 1).unwrap().shots, 1);
}

#[test]
fn a_hit_names_the_round_of_its_launcher_and_none_of_one_that_names_none() {
    let mut w = range(vec![ball()]);
    let named = gun_in(
        &mut w,
        Launcher {
            ammo: Some("ball".into()),
            ..plain()
        },
    );
    let bare = gun_in(&mut w, plain());
    for (gun, round) in [(named, Some("ball")), (bare, None)] {
        let mut sim = Sim::new(w.clone()).unwrap();
        sim.fire(gun, Some(0.0), Some(-30.0)).unwrap();
        sim.step(30);
        let hits = hits(&sim.take_events());
        assert_eq!(hits.len(), 1, "one hit: {hits:?}");
        let json = serde_json::to_value(&hits[0]).unwrap();
        assert_eq!(json.get("round").and_then(|r| r.as_str()), round, "{json}");
    }
}
