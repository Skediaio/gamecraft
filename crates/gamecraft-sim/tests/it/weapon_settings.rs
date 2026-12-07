//! The settings of a launcher an input sets while the world plays (`docs/design/ballistics.md`,
//! *Fire modes and zeroes* and *Hold breath*): the fire mode cycle and what each mode makes of
//! a press and a hold, the zero steps and the impact moving by the computed amount, the breath's
//! sway curve; the flashlight as simulation state (`docs/design/controls.md`, *The flashlight*);
//! and the actions a pack declares as input, state, event and hash (*A pack's own actions*).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::add_shape;
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim as sim;
use gamecraft_sim::weapon::{BREATH_LIMIT_S, BREATH_SPENT, BREATH_STEADY};
use gamecraft_sim::{EventKind, Input, Sim, weapon};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, FireMode, Health, Launcher, Light, ShapeKind,
    Terrain, TerrainSource, World,
};

/// The 5.56 mm M855 of the zeroing tests: 922 m/s, without spread, a sight 6.5 cm over the
/// bore, and the settings a `zero_up` steps through.
fn rifle(modes: Option<Vec<FireMode>>) -> Launcher {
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
        sight_height_m: Some(0.065),
        zero_m: Some(100.0),
        zeros_m: Some(vec![100.0, 200.0, 300.0]),
        fire_modes: modes,
        diameter_mm: None,
        penetrator: 1.0,
        tissue_depth_m: None,
        sound_db: None,
        fragmentation: None,
        ..Launcher::default()
    }
}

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

/// A standing character at the origin facing north with `extra` components.
fn shooter(w: &mut World, extra: Vec<Component>) -> EntityId {
    // A rifle in a rest: these tests check where the rounds go by the settings alone.
    let mut components = vec![
        Component::Character(crate::common::at_rest(Character::default())),
        Component::Health(Health::default()),
    ];
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: "shooter".into(),
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A screen 40 m wide and 30 m tall across the line of fire, its near face `range_m` north.
fn screen(w: &mut World, range_m: f64) -> EntityId {
    add_shape(
        w,
        ShapeKind::Box,
        [40.0, 30.0, 0.01],
        [0.0, 0.0, -(range_m + 0.005)],
        0.0,
        true,
    )
}

fn held(fire: bool) -> Input {
    Input {
        fire,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        ..Input::default()
    }
}

/// Lets go of `fire` and steps until the air is clear (no projectile left).
fn clear_air(sim: &mut Sim, who: EntityId) {
    sim.set_input(who, held(false)).unwrap();
    while !sim.projectiles().is_empty() {
        sim.step(1);
        sim.take_events();
    }
    sim.step(5);
}

/// The height of the first hit on `on` after `input` was set, from a clear air: the shooter's
/// next shot.
fn hit_height(sim: &mut Sim, who: EntityId, on: EntityId, input: Input) -> f64 {
    clear_air(sim, who);
    sim.set_input(who, input).unwrap();
    for _ in 0..240 {
        sim.step(1);
        let hit = sim.take_events().into_iter().find_map(|e| match e.kind {
            EventKind::Hit {
                point,
                target: Some(t),
                ..
            } if t == on => Some(point[1]),
            _ => None,
        });
        if let Some(height) = hit {
            return height;
        }
    }
    panic!("no hit on the screen");
}

fn shots(sim: &Sim, who: EntityId) -> u64 {
    sim.magazine(who).map_or(0, |m| m.shots)
}

#[test]
fn the_fire_mode_cycles_the_declared_list_and_each_mode_does_what_a_press_and_a_hold_ask() {
    let mut w = range_world();
    let who = shooter(
        &mut w,
        vec![Component::Launcher(rifle(Some(vec![
            FireMode::Safe,
            FireMode::Semi,
            FireMode::Burst,
            FireMode::Auto,
        ])))],
    );
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.fire_mode(who), Some(FireMode::Safe), "the first");
    for (step, mode) in [
        FireMode::Semi,
        FireMode::Burst,
        FireMode::Auto,
        FireMode::Safe,
    ]
    .into_iter()
    .enumerate()
    {
        let mut press = held(false);
        press.fire_mode = true;
        sim.set_input(who, press).unwrap();
        sim.step(1);
        assert_eq!(sim.fire_mode(who), Some(mode), "press {}", step + 1);
        // The press is spent: holding it on changes nothing more.
        sim.step(2);
        assert_eq!(sim.fire_mode(who), Some(mode));
    }
    // Back on semi: a hold fires one shot, a new press one more.
    let mut press = held(false);
    press.fire_mode = true;
    sim.set_input(who, press).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Semi));
    sim.set_input(who, held(true)).unwrap();
    sim.step(20);
    assert_eq!(
        shots(&sim, who),
        1,
        "semi: one shot for the press, however long held"
    );
    sim.set_input(who, held(false)).unwrap();
    sim.step(2);
    sim.set_input(who, held(true)).unwrap();
    sim.step(20);
    assert_eq!(shots(&sim, who), 2, "a new press: one more");
    // Burst: three shots of one press, let go or not; a press after the burst is a new one;
    // held on through the burst, nothing more comes.
    let mut press = held(false);
    press.fire_mode = true;
    sim.set_input(who, press.clone()).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Burst));
    sim.set_input(who, held(true)).unwrap();
    sim.step(1);
    sim.set_input(who, held(false)).unwrap();
    sim.step(40);
    assert_eq!(
        shots(&sim, who),
        5,
        "three of the burst, let go after one tick"
    );
    sim.set_input(who, held(true)).unwrap();
    sim.step(40);
    assert_eq!(shots(&sim, who), 8, "a press after the burst: a new burst");
    sim.step(40);
    assert_eq!(
        shots(&sim, who),
        8,
        "held on through it: no new press, nothing more"
    );
    // Auto: while held, every rate_s.
    let mut press = held(false);
    press.fire_mode = true;
    sim.set_input(who, press).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Auto));
    sim.set_input(who, held(true)).unwrap();
    sim.step(60);
    let auto = shots(&sim, who);
    assert!(
        (9..=11).contains(&(auto - 8)),
        "about ten shots a second at rate_s 0.1: {}",
        auto - 8
    );
    sim.set_input(who, held(false)).unwrap();
    sim.step(60);
    assert_eq!(shots(&sim, who), auto, "let go: nothing more");
    // A launcher without modes: `fire_mode` changes nothing and it fires while held.
    let mut w = range_world();
    let plain = shooter(&mut w, vec![Component::Launcher(rifle(None))]);
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.fire_mode(plain), None);
    let mut press = held(false);
    press.fire_mode = true;
    sim.set_input(plain, press).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(plain), None);
    sim.set_input(plain, held(true)).unwrap();
    sim.step(60);
    assert_eq!(
        shots(&sim, plain),
        10,
        "without modes: while held, as before"
    );
}

#[test]
fn the_zero_steps_through_the_list_and_the_impact_moves_by_the_computed_amount() {
    // The elevation of each setting, as the simulation solves it.
    let e = |zero_m: f64| gamecraft_sim::aim::zero_elevation_deg(922.0, 135.0, 0.065, zero_m);
    for range_m in [100.0, 300.0] {
        let mut w = range_world();
        let who = shooter(&mut w, vec![Component::Launcher(rifle(None))]);
        let on = screen(&mut w, range_m);
        let mut sim = Sim::new(w).unwrap();
        sim.step(5);
        let first = hit_height(&mut sim, who, on, held(true));
        // One step further: 200, then 300; every tick the input holds `zero_adjust`.
        let mut up = held(false);
        up.zero_adjust = 1;
        sim.set_input(who, up).unwrap();
        sim.step(1);
        assert_eq!(sim.zero_range(who), Some(200.0));
        sim.step(1);
        assert_eq!(sim.zero_range(who), Some(300.0), "one setting a tick");
        sim.step(1);
        assert_eq!(sim.zero_range(who), Some(300.0), "no further than the end");
        let second = hit_height(&mut sim, who, on, held(true));
        let moved = second - first;
        // Over the same range the two bores differ by the two elevations: the impact moves
        // by the range times the difference of their tangents (the drop is the same shot).
        let computed = range_m * (deg_to_rad(e(300.0)).ptan() - deg_to_rad(e(100.0)).ptan());
        println!("at {range_m} m the impact moved {moved} m, computed {computed} m");
        assert!(
            (moved - computed).abs() < 0.02 + 0.02 * computed.abs(),
            "at {range_m} m the impact moved {moved} m, computed {computed} m"
        );
        // Down again: two ticks, one setting each, and no nearer than the first.
        let mut down = held(false);
        down.zero_adjust = -1;
        sim.set_input(who, down).unwrap();
        sim.step(2);
        assert_eq!(sim.zero_range(who), Some(100.0));
        sim.step(3);
        assert_eq!(sim.zero_range(who), Some(100.0));
        let third = hit_height(&mut sim, who, on, held(true));
        assert!(
            (third - first).abs() < 1e-9,
            "back on the first setting: the first impact"
        );
    }
    // On the setting that is the range, the shot crosses the sight line there.
    let mut w = range_world();
    let who = shooter(&mut w, vec![Component::Launcher(rifle(None))]);
    let on = screen(&mut w, 300.0);
    let mut sim = Sim::new(w).unwrap();
    sim.step(5);
    let mut up = held(false);
    up.zero_adjust = 1;
    sim.set_input(who, up.clone()).unwrap();
    sim.step(2);
    assert_eq!(sim.zero_range(who), Some(300.0));
    let height = hit_height(&mut sim, who, on, held(true));
    // The sight line is the eye's: the bore sits the sight's height under it.
    let sight = sim.eye(who).unwrap()[1];
    assert!(
        (height - sight).abs() < gamecraft_sim::aim::ZERO_TOLERANCE_M,
        "zeroed at 300: the hit {height} against the sight line {sight}"
    );
    // A launcher without a list keeps its fixed zero, and nothing is kept for it.
    let mut w = range_world();
    let fixed = Launcher {
        zeros_m: None,
        zero_m: Some(300.0),
        ..rifle(None)
    };
    let who = shooter(&mut w, vec![Component::Launcher(fixed)]);
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(who, up).unwrap();
    sim.step(3);
    assert_eq!(sim.zero_range(who), Some(300.0));
    assert_eq!(sim.settings(who), None, "nothing is kept for a fixed zero");
}

#[test]
fn the_breath_steadies_the_aimed_shots_for_a_limit_then_sways_worse_until_recovered() {
    let mut w = range_world();
    let who = shooter(&mut w, vec![Component::Launcher(rifle(None))]);
    let mut sim = Sim::new(w.clone()).unwrap();
    // A twin of the same world that never holds its breath, stepped in lockstep with the same
    // input but for the breath: its hash is the one of a world without.
    let mut twin = Sim::new(w).unwrap();
    sim.step(5);
    twin.step(5);
    assert_eq!(sim.breath(who), None, "nothing held: nothing kept");
    assert_eq!(sim.state_hash(), twin.state_hash());
    let hold = Input {
        aiming: true,
        hold_breath: true,
        ..Input::default()
    };
    let no_breath = Input {
        hold_breath: false,
        ..hold.clone()
    };
    sim.set_input(who, hold.clone()).unwrap();
    twin.set_input(who, no_breath.clone()).unwrap();
    sim.step(1);
    twin.step(1);
    let first = sim.breath(who).unwrap().spread();
    assert!(
        (first - (1.0 - (1.0 - BREATH_STEADY) * (sim::DT / weapon::BREATH_EASE_S))).abs() < 1e-9,
        "the first tick eases in by one tick's share: {first}"
    );
    assert_ne!(
        sim.state_hash(),
        twin.state_hash(),
        "a breath held is state"
    );
    sim.step(17);
    twin.step(17);
    let steady = sim.breath(who).unwrap().spread();
    assert!((steady - BREATH_STEADY).abs() < 1e-9, "0.3 s in: {steady}");
    // Half the limit: still steady; past it: worse, while held.
    let mut ticks = 18;
    while sim.breath(who).unwrap().held_s < BREATH_LIMIT_S / 2.0 {
        sim.step(1);
        twin.step(1);
        ticks += 1;
    }
    assert_eq!(
        sim.breath(who).unwrap().spread(),
        BREATH_STEADY,
        "{ticks} ticks"
    );
    while sim.breath(who).unwrap().held_s <= BREATH_LIMIT_S {
        sim.step(1);
        twin.step(1);
    }
    assert_eq!(
        sim.breath(who).unwrap().spread(),
        BREATH_SPENT,
        "spent: worse"
    );
    // Let go: the recovery, and the spread eases back to 1; then nothing is kept and the hash
    // is the one of a world that never held it.
    sim.set_input(who, no_breath.clone()).unwrap();
    sim.step(1);
    twin.step(1);
    let spent = sim.breath(who).unwrap().spread();
    assert!(spent > 1.0 && spent < BREATH_SPENT, "{spent}");
    assert_ne!(
        sim.state_hash(),
        twin.state_hash(),
        "still recovering: still state"
    );
    for _ in 0..600 {
        if sim.breath(who).is_none() {
            break;
        }
        sim.step(1);
        twin.step(1);
    }
    assert_eq!(sim.breath(who), None);
    assert_eq!(
        sim.state_hash(),
        twin.state_hash(),
        "back to the world without a breath"
    );
    // Held without aiming: the simulation knows no focus, so nothing steadies.
    let mut plain = Input {
        hold_breath: true,
        ..Input::default()
    };
    let plain_input = plain.clone();
    sim.set_input(who, plain_input).unwrap();
    sim.step(30);
    assert_eq!(
        sim.breath(who),
        None,
        "holding without aiming holds nothing"
    );
    plain.aiming = true;
    sim.set_input(who, plain).unwrap();
    sim.step(1);
    assert_eq!(
        sim.breath(who).unwrap().spread(),
        first,
        "one tick in, as the first time"
    );
}

#[test]
fn a_flashlight_is_switched_by_a_press_and_is_state_only_where_it_differs() {
    let mut w = range_world();
    let who = shooter(
        &mut w,
        vec![Component::Light(Light {
            on: false,
            cone_deg: Some(40.0),
            ..Light::default()
        })],
    );
    let mut sim = Sim::new(w.clone()).unwrap();
    // A twin that never presses: the hash of the world on the document's word.
    let mut twin = Sim::new(w).unwrap();
    sim.step(5);
    twin.step(5);
    assert!(!sim.lamp_on(who), "the document's word");
    let press = Input {
        flashlight: true,
        ..Input::default()
    };
    sim.set_input(who, press.clone()).unwrap();
    twin.set_input(who, Input::default()).unwrap();
    sim.step(1);
    twin.step(1);
    assert!(sim.lamp_on(who), "switched on");
    assert_ne!(
        sim.state_hash(),
        twin.state_hash(),
        "a lamp switched is state"
    );
    assert_eq!(sim.lamps_switched().get(&who), Some(&true));
    let events = sim.take_events();
    let lamps: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Lamp { who: w, target, on } => Some((*w, *target, *on)),
            _ => None,
        })
        .collect();
    assert_eq!(lamps, [(who, who, true)]);
    // The press is spent: held on, nothing switches again; a new press switches it off, and
    // the simulation's word is the document's again, so nothing is kept and hashed for it.
    sim.step(3);
    twin.step(3);
    assert!(sim.lamp_on(who));
    sim.set_input(who, Input::default()).unwrap();
    sim.step(1);
    twin.step(1);
    sim.set_input(who, press.clone()).unwrap();
    sim.step(1);
    twin.step(1);
    sim.set_input(who, Input::default()).unwrap();
    sim.step(1);
    twin.step(1);
    assert!(!sim.lamp_on(who), "switched off");
    assert_eq!(sim.lamps_switched().get(&who), None, "nothing kept for it");
    assert_eq!(
        sim.state_hash(),
        twin.state_hash(),
        "back on the document's word: the same hash"
    );
    // A character without a light: the press does nothing.
    let mut w = range_world();
    let bare = shooter(&mut w, vec![]);
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(bare, press).unwrap();
    sim.step(1);
    assert!(!sim.lamp_on(bare));
    assert!(
        sim.take_events()
            .iter()
            .all(|e| !matches!(e.kind, EventKind::Lamp { .. }))
    );
}

#[test]
fn a_pack_action_reaches_the_state_the_events_and_the_hash_only_while_on() {
    let mut w = range_world();
    let who = shooter(&mut w, vec![]);
    let mut sim = Sim::new(w.clone()).unwrap();
    // A twin that never has one on: the hash of a world without.
    let mut twin = Sim::new(w).unwrap();
    sim.step(5);
    twin.step(5);
    assert_eq!(sim.actions_on(who), None);
    let mut input = Input::default();
    input.actions.insert("radio_talk".into(), 1.0);
    input.actions.insert("head_turn".into(), 0.5);
    sim.set_input(who, input.clone()).unwrap();
    twin.set_input(who, Input::default()).unwrap();
    sim.step(1);
    twin.step(1);
    let on = sim.actions_on(who).unwrap();
    assert_eq!(on.len(), 2);
    assert_eq!(on["radio_talk"], 1.0);
    assert_eq!(on["head_turn"], 0.5);
    assert_ne!(sim.state_hash(), twin.state_hash(), "an action on is state");
    assert!(sim.action_went_on(who, "radio_talk") && sim.action_went_on(who, "head_turn"));
    let events = sim.take_events();
    let actions: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Action {
                who: w,
                name,
                on,
                value,
            } => Some((*w, name.clone(), *on, *value)),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions,
        [
            (who, "head_turn".to_string(), true, 0.5),
            (who, "radio_talk".to_string(), true, 1.0),
        ],
        "in name order"
    );
    assert_eq!(sim.action_value(who, "radio_talk"), 1.0);
    assert_eq!(sim.action_value(who, "nothing"), 0.0);
    // On stays on without an event; a value that changes is no edge.
    sim.step(3);
    twin.step(3);
    assert!(
        !sim.action_went_on(who, "radio_talk"),
        "went on in that tick only"
    );
    assert!(
        sim.take_events()
            .iter()
            .all(|e| !matches!(e.kind, EventKind::Action { .. }))
    );
    input.actions.insert("head_turn".into(), 0.7);
    sim.set_input(who, input.clone()).unwrap();
    sim.step(1);
    twin.step(1);
    assert!(
        sim.take_events()
            .iter()
            .all(|e| !matches!(e.kind, EventKind::Action { .. }))
    );
    // The whole set replaces the one before: `{}` turns all off, with an event each, and
    // the hash is the one of a world that never had one.
    input.actions.clear();
    sim.set_input(who, input.clone()).unwrap();
    sim.step(1);
    twin.step(1);
    assert_eq!(sim.actions_on(who), None);
    assert_eq!(
        sim.state_hash(),
        twin.state_hash(),
        "all off: the hash of a world without"
    );
    let off: Vec<_> = sim
        .take_events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Action { name, on, .. } => Some((name.clone(), *on)),
            _ => None,
        })
        .collect();
    assert_eq!(
        off,
        [
            ("head_turn".to_string(), false),
            ("radio_talk".to_string(), false)
        ]
    );
    // A down character has none on.
    input.actions.insert("radio_talk".into(), 1.0);
    sim.set_input(who, input).unwrap();
    sim.step(1);
    assert!(sim.actions_on(who).is_some());
    let mut down = sim.world().clone();
    down.entity_mut(who)
        .unwrap()
        .set_component(Component::Health(Health {
            current: 0.0,
            ..Health::default()
        }));
    sim.replace_world(down).unwrap();
    sim.step(1);
    assert_eq!(sim.actions_on(who), None, "down: nothing on");
}

#[test]
fn a_bad_action_name_or_value_is_refused() {
    let mut w = range_world();
    let who = shooter(&mut w, vec![]);
    let mut sim = Sim::new(w).unwrap();
    let mut input = Input::default();
    input.actions.insert("Radio Talk".into(), 1.0);
    let Err(why) = sim.set_input(who, input.clone()) else {
        panic!("taken");
    };
    assert!(
        why.to_string()
            .contains("`Radio Talk` is not an action's name"),
        "{why}"
    );
    input.actions.clear();
    input.actions.insert("ok".into(), f64::NAN);
    assert!(sim.set_input(who, input).is_err());
    // Out of range is clamped, not refused; zero is off.
    let mut input = Input::default();
    input.actions.insert("big".into(), 1e9);
    input.actions.insert("zero".into(), 0.0);
    sim.set_input(who, input).unwrap();
    sim.step(1);
    let on = sim.actions_on(who).unwrap();
    assert_eq!(on.len(), 1);
    assert_eq!(on["big"], gamecraft_sim::actions::MAX_VALUE);
}
