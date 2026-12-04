//! The weapon lowered on a toggle, and down while the character runs
//! (`docs/design/held-weapon.md`, *Lowered on a toggle* and *The run pose*): the simulation
//! keeps what is down and what is coming up, hashes it only where it is, and nothing fires
//! until the weapon is up; a shot asked meanwhile fires once it is.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{DownBy, Input, Sim, WeaponDown};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, Terrain, TerrainSource, World,
};

/// A rifle of thirty rounds, one every 0.1 s.
fn rifle(raise_s: Option<f64>) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.0,
        max_flight_s: 2.0,
        raise_s,
        ..Launcher::default()
    }
}

fn world(raise_s: Option<f64>) -> World {
    let mut w = World::new("lower", 61);
    w.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.add_entity(EntityDraft {
        name: "rifleman".into(),
        components: vec![
            Component::Character(Character::default()),
            Component::Launcher(rifle(raise_s)),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

fn named(w: &World, name: &str) -> EntityId {
    w.entities().find(|e| e.name == name).unwrap().id
}

/// Steps one tick.
fn step(sim: &mut Sim) {
    sim.step(1);
    let _ = sim.take_events();
    sim.take_fired();
}

fn set(sim: &mut Sim, id: EntityId, input: Input) {
    sim.set_input(id, input).unwrap();
}

fn lowered(input: &Input) -> Input {
    Input {
        raise_held: true,
        ..input.clone()
    }
}

fn down(sim: &Sim, id: EntityId) -> Option<WeaponDown> {
    sim.weapon_down(id)
}

#[test]
fn a_toggle_lowers_the_weapon_and_a_second_one_raises_it() {
    let w = world(None);
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w.clone()).unwrap();
    assert_eq!(down(&sim, id), None, "nothing is down at the start");
    let mut plain = Sim::new(w).unwrap();
    set(&mut plain, id, Input::default());
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    let state = down(&sim, id).expect("lowered by the toggle");
    assert_eq!(state.by, DownBy::Lowered);
    assert_eq!(state.raising_s, 0.0, "it stays down until asked up");
    assert_eq!(
        sim.weapon_down(id).map(|_| ()),
        Some(()),
        "the press is spent: the stored input no longer asks"
    );
    assert!(!sim.input(id).unwrap().raise_held, "the press is spent");
    // Hashed only where it is: the two worlds were the same, now they are not.
    assert_ne!(sim.state_hash(), plain.state_hash());
    // The second press raises it over the raise time: 0.25 s is 15 ticks.
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    let state = down(&sim, id).expect("coming up");
    assert_eq!(state.by, DownBy::Lowered);
    assert!((state.raising_s - 0.25).abs() < 1e-9, "{state:?}");
    let mut left = Vec::new();
    for _ in 0..14 {
        step(&mut sim);
        left.push(down(&sim, id).map_or(0.0, |d| d.raising_s));
    }
    assert!(
        left.windows(2).all(|p| p[0] > p[1]) && left.last().unwrap() > &0.0,
        "the time left only shrinks, and it is not over: {left:?}"
    );
    step(&mut sim);
    assert_eq!(down(&sim, id), None, "up after 15 ticks");
    // Seventeen ticks in both: nothing of the lowering is left in the state.
    for _ in 0..17 {
        step(&mut plain);
    }
    assert_eq!(sim.state_hash(), plain.state_hash(), "back where it was");
}

#[test]
fn a_fire_click_while_lowered_fires_once_after_the_raise_time() {
    let w = world(None);
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w).unwrap();
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    // A click: `fire` for one tick.
    set(
        &mut sim,
        id,
        Input {
            fire: true,
            ..Input::default()
        },
    );
    step(&mut sim);
    assert_eq!(sim.magazine_of(id).unwrap().left, 30, "nothing fires yet");
    let state = down(&sim, id).expect("the click raises it");
    assert_eq!(state.by, DownBy::Lowered);
    set(&mut sim, id, Input::default());
    for counted in 0..14 {
        step(&mut sim);
        assert_eq!(
            sim.magazine_of(id).unwrap().left,
            30,
            "nothing fires in the first 14 ticks ({counted})"
        );
    }
    // The fifteenth tick: the weapon is up, and the shot that was asked goes.
    let before = sim.tick();
    sim.step(1);
    let _ = sim.take_events();
    assert_eq!(
        sim.magazine_of(id).unwrap().left,
        29,
        "the shot asked while lowered fires once it is up"
    );
    let fired = sim.take_fired();
    assert!(
        fired.iter().any(|f| f.tick == before + 1),
        "it fired at the tick the weapon came up: {fired:?}"
    );
    assert_eq!(down(&sim, id), None, "and it is up");
    for _ in 0..60 {
        step(&mut sim);
    }
    assert_eq!(sim.magazine_of(id).unwrap().left, 29, "exactly once");
}

#[test]
fn a_trigger_held_while_lowered_fires_at_its_rate_once_it_is_up() {
    let w = world(None);
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w).unwrap();
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    set(
        &mut sim,
        id,
        Input {
            fire: true,
            ..Input::default()
        },
    );
    let mut shot_at = Vec::new();
    for _ in 0..40 {
        let before = sim.magazine_of(id).unwrap().left;
        step(&mut sim);
        if sim.magazine_of(id).unwrap().left < before {
            shot_at.push(sim.tick());
        }
    }
    // Held from tick 2 on (the press was tick 1): up at tick 17, then one every 0.1 s.
    assert_eq!(shot_at, [17, 23, 29, 35, 41], "five shots in the 40 ticks");
}

#[test]
fn the_raise_time_is_the_weapon_s() {
    let w = world(Some(0.5));
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w).unwrap();
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    set(
        &mut sim,
        id,
        Input {
            fire: true,
            ..Input::default()
        },
    );
    // The tick of the click and the twenty-nine after it: nothing; the thirtieth fires.
    for _ in 0..30 {
        step(&mut sim);
        assert_eq!(sim.magazine_of(id).unwrap().left, 30);
    }
    step(&mut sim);
    assert_eq!(sim.magazine_of(id).unwrap().left, 29, "0.5 s is 30 ticks");
}

#[test]
fn a_run_keeps_the_weapon_down_and_nothing_fires_until_it_is_up() {
    let w = world(None);
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w).unwrap();
    set(
        &mut sim,
        id,
        Input {
            forward: 1.0,
            run: true,
            ..Input::default()
        },
    );
    step(&mut sim);
    let state = down(&sim, id).expect("down by the run");
    assert_eq!(state.by, DownBy::Run);
    assert_eq!(state.raising_s, 0.0, "it stays down while it runs");
    // A click while it runs: nothing fires, and the shot is not eaten.
    set(
        &mut sim,
        id,
        Input {
            forward: 1.0,
            run: true,
            fire: true,
            ..Input::default()
        },
    );
    step(&mut sim);
    assert_eq!(
        sim.magazine_of(id).unwrap().left,
        30,
        "nothing fires as it runs"
    );
    for _ in 0..19 {
        step(&mut sim);
    }
    assert_eq!(sim.magazine_of(id).unwrap().left, 30);
    // The run stops: the weapon comes up over the raise time, and fires nothing meanwhile.
    set(&mut sim, id, Input::default());
    step(&mut sim);
    let state = down(&sim, id).expect("coming up after the run");
    assert_eq!(state.by, DownBy::Run);
    assert!((state.raising_s - 0.25).abs() < 1e-9, "{state:?}");
    for _ in 0..14 {
        step(&mut sim);
        assert_eq!(sim.magazine_of(id).unwrap().left, 30);
    }
    step(&mut sim);
    assert_eq!(
        sim.magazine_of(id).unwrap().left,
        29,
        "the click fires once it is up"
    );
    assert_eq!(down(&sim, id), None);
    for _ in 0..30 {
        step(&mut sim);
    }
    assert_eq!(sim.magazine_of(id).unwrap().left, 29, "once");
}

#[test]
fn a_run_alone_is_over_when_the_run_is_and_the_weapon_is_up() {
    let w = world(None);
    let id = named(&w, "rifleman");
    let mut plain = Sim::new(w.clone()).unwrap();
    let mut sim = Sim::new(w).unwrap();
    for sim in [&mut plain, &mut sim] {
        set(
            sim,
            id,
            Input {
                forward: 1.0,
                run: true,
                ..Input::default()
            },
        );
        for _ in 0..10 {
            step(sim);
        }
        set(sim, id, Input::default());
        // The tick the run stops, then the fifteen of the raise.
        for _ in 0..16 {
            step(sim);
        }
    }
    assert_eq!(
        down(&sim, id),
        None,
        "up again, and nothing kept of the run"
    );
    // Standing still with `run` held is no run: nothing is down. The same input for both.
    for sim in [&mut plain, &mut sim] {
        set(
            sim,
            id,
            Input {
                run: true,
                ..Input::default()
            },
        );
        step(sim);
    }
    assert_eq!(down(&sim, id), None, "a character that stands does not run");
    // The same inputs give the same state, the run and its raise over.
    assert_eq!(sim.state_hash(), plain.state_hash());
}

#[test]
fn a_toggle_while_it_comes_up_lowers_it_again() {
    let w = world(None);
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w).unwrap();
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    assert!(
        down(&sim, id).is_some_and(|d| d.raising_s > 0.0),
        "coming up"
    );
    // A third press before it is up: down again, and for good.
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    let state = down(&sim, id).expect("down again");
    assert_eq!(state.raising_s, 0.0, "it stays down");
    for _ in 0..30 {
        step(&mut sim);
    }
    assert!(down(&sim, id).is_some(), "still lowered");
}

#[test]
fn a_press_without_a_weapon_in_the_hands_is_spent_and_does_nothing() {
    let mut w = World::new("bare", 61);
    w.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.add_entity(EntityDraft {
        name: "walker".into(),
        components: vec![Component::Character(Character::default())],
        ..EntityDraft::default()
    })
    .unwrap();
    let id = named(&w, "walker");
    let mut sim = Sim::new(w).unwrap();
    set(&mut sim, id, lowered(&Input::default()));
    step(&mut sim);
    assert_eq!(down(&sim, id), None);
    assert!(!sim.input(id).unwrap().raise_held, "spent");
}
