//! Switching the weapons a character carries (`docs/design/held-weapon.md`, *Carried in
//! slots*): the order of next, previous, by name and by index; each slot keeping its own
//! magazine, fire mode and zero; no shot while a switch takes its time; a switch cancelling a
//! reload, which starts again once the slot is drawn empty; the slot in the hands as state,
//! hashed only once it is off the document's; and the `weapon` event.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::weapons::Switch;
use gamecraft_sim::{DT, EventKind, Input, Sim, SimError};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, FireMode, Health, Launcher, Terrain,
    TerrainSource, WeaponSlot, Weapons, World,
};

/// A rifle of 30 rounds, three shots a second... no: one every 0.05 s, with modes and zeroes.
fn rifle(magazine: u32) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.05,
        magazine,
        reload_s: 2.0,
        max_flight_s: 2.0,
        fire_modes: Some(vec![FireMode::Semi, FireMode::Auto]),
        zeros_m: Some(vec![100.0, 300.0]),
        zero_m: Some(300.0),
        ..Launcher::default()
    }
}

/// A sidearm of 8 rounds, drawn in 0.5 s.
fn pistol() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 360.0,
        mass_kg: 0.008,
        ballistic_coefficient: 120.0,
        dispersion_mrad: 0.0,
        rate_s: 0.05,
        magazine: 8,
        reload_s: 1.5,
        max_flight_s: 2.0,
        ..Launcher::default()
    }
}

fn slot(name: &str, launcher: Launcher, switch_s: f64) -> WeaponSlot {
    WeaponSlot {
        name: name.into(),
        launcher,
        model: None,
        held_socket: None,
        stowed_socket: None,
        attachments: Vec::new(),
        switch_s,
    }
}

fn weapons(active: usize) -> Weapons {
    Weapons {
        slots: vec![
            slot("rifle", rifle(30), WeaponSlot::DEFAULT_SWITCH_S),
            slot("pistol", pistol(), 0.5),
            slot("smg", rifle(20), 1.0),
        ],
        active,
    }
}

fn world(active: usize) -> World {
    let mut w = World::new("slots", 23);
    w.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.add_entity(EntityDraft {
        name: "carrier".into(),
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::Weapons(weapons(active)),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w.add_entity(EntityDraft {
        name: "plain".into(),
        position: [5.0, 0.0, 0.0],
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::Launcher(rifle(30)),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

fn named(w: &World, name: &str) -> EntityId {
    w.entities().find(|e| e.name == name).unwrap().id
}

fn input(ask: Switch) -> Input {
    Input {
        weapon: Some(ask),
        ..Input::default()
    }
}

fn holding(fire: bool) -> Input {
    Input {
        fire,
        ..Input::default()
    }
}

/// Steps one tick and returns the events of it.
fn step(sim: &mut Sim) -> Vec<EventKind> {
    sim.step(1);
    sim.take_events().into_iter().map(|e| e.kind).collect()
}

/// The `weapon` events of `events`, as (from, to).
fn switches(events: &[EventKind]) -> Vec<(String, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            EventKind::Weapon { from, to, .. } => Some((from.clone(), to.clone())),
            _ => None,
        })
        .collect()
}

fn rounds(sim: &Sim, who: EntityId, slot: usize) -> u32 {
    sim.slot_magazine(who, slot).unwrap().left
}

#[test]
fn next_previous_name_and_index_switch_in_order_and_a_name_that_is_not_there_is_refused() {
    let w = world(0);
    let who = named(&w, "carrier");
    let mut sim = Sim::new(w).unwrap();
    sim.step(5);
    sim.take_events();
    assert_eq!(sim.carried(who).unwrap().active, 0, "the document's slot");
    assert_eq!(sim.launcher_of(who).unwrap().magazine, 30, "the rifle acts");
    assert_eq!(sim.magazine_of(who).unwrap().left, 30);
    assert_eq!(rounds(&sim, who, 1), 8, "the sidearm's own magazine, full");
    // Next: rifle -> pistol -> smg -> rifle.
    for (from, to) in [("rifle", "pistol"), ("pistol", "smg"), ("smg", "rifle")] {
        sim.set_input(who, input(Switch::Next)).unwrap();
        let events = step(&mut sim);
        assert_eq!(switches(&events), vec![(from.to_owned(), to.to_owned())]);
        let at = ["rifle", "pistol", "smg"]
            .iter()
            .position(|n| *n == to)
            .unwrap();
        assert_eq!(sim.carried(who).unwrap().active, at);
        assert_eq!(
            sim.launcher_of(who).unwrap().magazine,
            if to == "rifle" {
                30
            } else if to == "smg" {
                20
            } else {
                8
            }
        );
        assert!(
            sim.carried(who).unwrap().switching.is_some(),
            "a switch takes its time"
        );
        assert_eq!(
            sim.input(who).unwrap().weapon,
            None,
            "the press is spent on its tick"
        );
    }
    // Previous: rifle -> smg -> pistol.
    for (from, to) in [("rifle", "smg"), ("smg", "pistol")] {
        sim.set_input(who, input(Switch::Previous)).unwrap();
        assert_eq!(
            switches(&step(&mut sim)),
            vec![(from.to_owned(), to.to_owned())]
        );
    }
    // By name and by index.
    sim.set_input(who, input(Switch::named("rifle"))).unwrap();
    assert_eq!(
        switches(&step(&mut sim)),
        vec![("pistol".into(), "rifle".into())]
    );
    assert_eq!(sim.carried(who).unwrap().active, 0);
    sim.set_input(who, input(Switch::index(2))).unwrap();
    assert_eq!(
        switches(&step(&mut sim)),
        vec![("rifle".into(), "smg".into())]
    );
    assert_eq!(sim.carried(who).unwrap().active, 2);
    // The slot in the hands: nothing happens, no event.
    sim.set_input(who, input(Switch::named("smg"))).unwrap();
    assert!(switches(&step(&mut sim)).is_empty());
    sim.set_input(who, input(Switch::Next)).unwrap();
    assert_eq!(
        switches(&step(&mut sim)),
        vec![("smg".into(), "rifle".into())]
    );
    // A name that is not there, an index past the end: refused, naming them and the slots.
    for (ask, said, hint) in [
        (Switch::named("knife"), "knife", "`rifle`, `pistol`, `smg`"),
        (Switch::index(3), "3", "0 to 2"),
        (Switch::index(usize::MAX), "", ""),
    ] {
        let before = sim.state_hash();
        let err = sim.set_input(who, input(ask.clone())).unwrap_err();
        assert!(matches!(err, SimError::BadInput(_)), "{ask:?}: {err}");
        let text = err.to_string();
        assert!(
            text.contains("`weapon`") && text.contains("carrier"),
            "{text}"
        );
        if !said.is_empty() {
            assert!(text.contains(said), "{text}");
        }
        if !hint.is_empty() {
            assert!(text.contains(hint), "{text}");
        }
        assert_eq!(sim.state_hash(), before, "a refused press changes nothing");
        assert_eq!(sim.carried(who).unwrap().active, 0);
    }
    // A character with a plain launcher carries nothing to switch.
    let plain = named(sim.world(), "plain");
    let err = sim.set_input(plain, input(Switch::Next)).unwrap_err();
    assert!(matches!(err, SimError::BadInput(_)));
    let text = err.to_string();
    assert!(
        text.contains("`weapons`") && text.contains("plain"),
        "{text}"
    );
    // The event names who.
    sim.set_input(who, input(Switch::index(1))).unwrap();
    let events = step(&mut sim);
    assert!(events.iter().any(|e| matches!(
        e,
        EventKind::Weapon { who: w, from, to } if *w == who && from == "rifle" && to == "pistol"
    )));
}

#[test]
fn each_slot_keeps_its_own_magazine_mode_and_zero_across_switches() {
    let w = world(0);
    let who = named(&w, "carrier");
    let mut sim = Sim::new(w).unwrap();
    sim.step(5);
    sim.take_events();
    // Three rounds of the rifle: one per press while it is on semi (a press held five
    // ticks, until it is ready again; one tick let go).
    for _ in 0..3 {
        sim.set_input(who, holding(true)).unwrap();
        for _ in 0..5 {
            step(&mut sim);
        }
        sim.set_input(who, holding(false)).unwrap();
        step(&mut sim);
    }
    // A fourth press held ten ticks: one shot more on semi, then nothing: a hold fires
    // nothing more without a new press.
    sim.set_input(who, holding(true)).unwrap();
    for _ in 0..10 {
        step(&mut sim);
    }
    assert_eq!(
        rounds(&sim, who, 0),
        26,
        "four presses on semi: four rounds, the holds no more"
    );
    // Auto, and the zero one setting nearer.
    sim.set_input(who, holding(false)).unwrap();
    sim.set_input(
        who,
        Input {
            fire_mode: true,
            ..Input::default()
        },
    )
    .unwrap();
    step(&mut sim);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Auto));
    sim.set_input(
        who,
        Input {
            zero_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    step(&mut sim);
    assert_eq!(sim.zero_range(who), Some(100.0));
    sim.set_input(who, holding(true)).unwrap();
    for _ in 0..20 {
        step(&mut sim);
    }
    let rifle_left = rounds(&sim, who, 0);
    assert!(
        rifle_left < 27 && rifle_left > 15,
        "{rifle_left}: auto fires while held"
    );
    // Away to the sidearm: two rounds of its own magazine; the rifle's state stands.
    sim.set_input(who, holding(false)).unwrap();
    step(&mut sim);
    sim.set_input(who, input(Switch::named("pistol"))).unwrap();
    step(&mut sim);
    for _ in 0..30 {
        step(&mut sim);
    }
    assert!(sim.carried(who).unwrap().switching.is_none(), "0.5 s over");
    sim.set_input(who, holding(true)).unwrap();
    for _ in 0..4 {
        step(&mut sim);
    }
    sim.set_input(who, holding(false)).unwrap();
    step(&mut sim);
    let pistol = sim.slot_magazine(who, 1).unwrap();
    assert_eq!(pistol.shots, 2, "while held, a shot every 0.05 s");
    assert_eq!(pistol.left, 8 - 2, "the sidearm fired two of its own");
    assert_eq!(
        rounds(&sim, who, 0),
        rifle_left,
        "the rifle kept its rounds"
    );
    assert_eq!(sim.fire_mode(who), None, "the sidearm declares no modes");
    assert_eq!(sim.zero_range(who), None, "and no zero");
    // Back to the rifle: its rounds, its mode and its zero are where they were left.
    sim.set_input(who, input(Switch::index(0))).unwrap();
    for _ in 0..50 {
        step(&mut sim);
    }
    assert_eq!(sim.carried(who).unwrap().active, 0);
    assert_eq!(rounds(&sim, who, 0), rifle_left);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Auto));
    assert_eq!(sim.zero_range(who), Some(100.0));
    assert_eq!(rounds(&sim, who, 1), 6);
    // The same history twice gives the same hash.
    let first = sim.state_hash();
    let w = world(0);
    let mut twin = Sim::new(w).unwrap();
    let who2 = named(twin.world(), "carrier");
    twin.step(5);
    twin.take_events();
    for ask in [Switch::named("pistol"), Switch::index(0)] {
        twin.set_input(who2, input(ask)).unwrap();
        for _ in 0..50 {
            twin.step(1);
        }
        twin.take_events();
    }
    let mut again = Sim::new(world(0)).unwrap();
    let who3 = named(again.world(), "carrier");
    again.step(5);
    again.take_events();
    for ask in [Switch::named("pistol"), Switch::index(0)] {
        again.set_input(who3, input(ask)).unwrap();
        for _ in 0..50 {
            again.step(1);
        }
        again.take_events();
    }
    assert_eq!(twin.state_hash(), again.state_hash());
    assert_ne!(
        first,
        twin.state_hash(),
        "the rounds and the mode are state"
    );
}

#[test]
fn nothing_fires_while_a_switch_takes_its_time_and_a_command_shot_waits() {
    let w = world(0);
    let who = named(&w, "carrier");
    let mut sim = Sim::new(w).unwrap();
    sim.step(5);
    sim.take_events();
    sim.set_input(who, input(Switch::index(1))).unwrap();
    step(&mut sim);
    let switching = sim.carried(who).unwrap().switching.unwrap();
    assert_eq!((switching.from, switching.to), (0, 1));
    assert_eq!(switching.ticks_total, 30, "the sidearm's 0.5 s");
    assert_eq!(
        switching.ticks_left, 30,
        "the tick of the press is not one of them"
    );
    assert_eq!(
        sim.launcher_of(who).unwrap().magazine,
        8,
        "the sidearm is in the hands at once"
    );
    // The trigger held through the whole switch: no shot while it lasts. The tick it ends
    // in is the first the sidearm may fire, and held (no modes) it does at once.
    sim.set_input(who, holding(true)).unwrap();
    let mut ticks = 0;
    while sim.carried(who).unwrap().switching.is_some() {
        let events = step(&mut sim);
        let over = sim.carried(who).unwrap().switching.is_none();
        assert!(
            over || sim.projectiles().is_empty(),
            "nothing left the muzzle"
        );
        assert!(
            over || !events.iter().any(|e| matches!(e, EventKind::Heard { .. })),
            "nothing sounded"
        );
        ticks += 1;
    }
    assert_eq!(ticks, 30, "0.5 s, to the tick the trigger may fire again");
    assert_eq!(
        sim.magazine_of(who).unwrap().shots,
        1,
        "it fired in that tick"
    );
    assert!(
        sim.take_fired().len() == 1 && sim.take_fired().is_empty(),
        "one shot"
    );
    // A command shot between two ticks waits too, saying how long.
    sim.set_input(who, input(Switch::index(0))).unwrap();
    step(&mut sim);
    let err = sim.fire(who, None, None).unwrap_err();
    assert!(matches!(err, SimError::NotReady(_)), "{err}");
    assert!(err.to_string().contains("switch"), "{err}");
    for _ in 0..48 {
        step(&mut sim);
    }
    assert!(sim.carried(who).unwrap().switching.is_none());
    // Let go and press again: the rifle, on semi, fires on the press.
    sim.set_input(who, holding(false)).unwrap();
    step(&mut sim);
    sim.set_input(who, holding(true)).unwrap();
    step(&mut sim);
    assert_eq!(
        rounds(&sim, who, 0),
        29,
        "the rifle fires once the switch is over"
    );
    for _ in 0..5 {
        step(&mut sim);
    }
    assert!(sim.fire(who, None, None).is_ok(), "and a command shot too");
}

#[test]
fn a_switch_cancels_the_reload_of_the_slot_put_away_which_reloads_again_once_drawn() {
    let mut w = world(0);
    // A rifle of two rounds.
    let carrier = named(&w, "carrier");
    if let Some(e) = w.entity_mut(carrier)
        && let Some(Component::Weapons(weapons)) = e
            .components
            .iter_mut()
            .find(|c| matches!(c, Component::Weapons(_)))
    {
        weapons.slots[0].launcher.magazine = 2;
        // No modes: it fires while the trigger is held.
        weapons.slots[0].launcher.fire_modes = None;
        weapons.slots[0].launcher.zeros_m = None;
    }
    let who = carrier;
    let mut sim = Sim::new(w).unwrap();
    sim.step(5);
    sim.take_events();
    // Empty it: the reload begins with the second shot.
    sim.set_input(who, holding(true)).unwrap();
    for _ in 0..20 {
        step(&mut sim);
    }
    assert_eq!(rounds(&sim, who, 0), 0);
    assert!(
        sim.slot_magazine(who, 0).unwrap().reloading,
        "the reload runs"
    );
    assert!(sim.magazine_of(who).unwrap().reloading);
    // Switching away cancels it: the rifle is empty and not reloading.
    sim.set_input(who, holding(false)).unwrap();
    sim.set_input(who, input(Switch::Next)).unwrap();
    step(&mut sim);
    let rifle = sim.slot_magazine(who, 0).unwrap();
    assert_eq!(
        (rifle.left, rifle.reloading, rifle.ready_in_s),
        (0, false, 0.0)
    );
    for _ in 0..30 {
        step(&mut sim);
    }
    assert!(
        !sim.slot_magazine(who, 0).unwrap().reloading,
        "stowed, it does not reload"
    );
    sim.take_fired();
    // Drawn again: the reload starts again when it is in the hands, said for the picture.
    sim.set_input(who, input(Switch::index(0))).unwrap();
    // The tick of the press, then 47: the rifle's 0.8 s is 48 ticks, none of them this one.
    step(&mut sim);
    for _ in 0..47 {
        step(&mut sim);
    }
    assert!(sim.carried(who).unwrap().switching.is_some());
    assert!(
        !sim.slot_magazine(who, 0).unwrap().reloading,
        "not before it is in the hands"
    );
    step(&mut sim);
    assert!(
        sim.carried(who).unwrap().switching.is_none(),
        "{:?}",
        sim.carried(who)
    );
    let rifle = sim.slot_magazine(who, 0).unwrap();
    assert!(rifle.reloading, "drawn empty: it reloads");
    assert!(
        (rifle.ready_in_s - 2.0).abs() <= DT + 1e-9,
        "{}",
        rifle.ready_in_s
    );
    let said = sim.take_fired();
    assert_eq!(said.len(), 1);
    assert!(
        said[0].fired.reloads() && !said[0].fired.fires(),
        "{:?}",
        said[0].fired
    );
    assert_eq!(said[0].entity, who);
    // Two seconds on it is full.
    for _ in 0..125 {
        step(&mut sim);
    }
    assert_eq!(rounds(&sim, who, 0), 2);
}

#[test]
fn the_slot_in_the_hands_is_state_only_once_it_is_off_the_document_and_a_switch_is_state() {
    let w = world(0);
    let who = named(&w, "carrier");
    let mut sim = Sim::new(w).unwrap();
    let mut twin = Sim::new(world(0)).unwrap();
    let alike = |sim: &Sim, twin: &Sim| sim.state_hash() == twin.state_hash();
    for _ in 0..5 {
        sim.step(1);
        twin.step(1);
    }
    sim.take_events();
    twin.take_events();
    assert!(alike(&sim, &twin), "nothing switched: nothing kept");
    // Switching to the sidearm: a switch under way is state from its first tick, and its
    // countdown moves the hash every tick.
    let other = named(twin.world(), "carrier");
    sim.set_input(who, input(Switch::Next)).unwrap();
    // A record is kept for a character once it has one: the twin gets one too.
    twin.set_input(other, Input::default()).unwrap();
    step(&mut sim);
    twin.step(1);
    twin.take_events();
    assert!(!alike(&sim, &twin));
    let mut before = sim.state_hash();
    for _ in 0..30 {
        step(&mut sim);
        twin.step(1);
        twin.take_events();
        assert!(!alike(&sim, &twin), "the switch counts down");
        assert_ne!(sim.state_hash(), before);
        before = sim.state_hash();
    }
    assert!(sim.carried(who).unwrap().switching.is_none());
    // The sidearm in the hands, the switch over: still off the document's word.
    for _ in 0..10 {
        step(&mut sim);
        twin.step(1);
        twin.take_events();
        assert!(!alike(&sim, &twin), "the slot in the hands is state");
    }
    // Back to the document's slot: while the switch runs it is state, and once the rifle is
    // in the hands again, with nothing fired, the world hashes as one that never switched.
    sim.set_input(who, input(Switch::Previous)).unwrap();
    step(&mut sim);
    twin.step(1);
    twin.take_events();
    assert!(!alike(&sim, &twin));
    for _ in 0..47 {
        step(&mut sim);
        twin.step(1);
        twin.take_events();
        assert!(
            !alike(&sim, &twin),
            "the switch back is state while it runs"
        );
    }
    step(&mut sim);
    twin.step(1);
    twin.take_events();
    assert_eq!(sim.carried(who).unwrap().switching, None);
    assert!(
        alike(&sim, &twin),
        "back on the document's word: nothing is kept"
    );
}

#[test]
fn a_switch_on_the_tick_after_a_switch_starts_from_the_slot_coming_up() {
    let w = world(0);
    let who = named(&w, "carrier");
    let mut sim = Sim::new(w).unwrap();
    sim.step(5);
    sim.take_events();
    sim.set_input(who, input(Switch::Next)).unwrap();
    assert_eq!(
        switches(&step(&mut sim)),
        vec![("rifle".into(), "pistol".into())]
    );
    // Midway to the sidearm, on to the smg: from the slot in the hands (the sidearm, coming
    // up), with the smg's own time.
    for _ in 0..10 {
        step(&mut sim);
    }
    sim.set_input(who, input(Switch::index(2))).unwrap();
    assert_eq!(
        switches(&step(&mut sim)),
        vec![("pistol".into(), "smg".into())]
    );
    let switching = sim.carried(who).unwrap().switching.unwrap();
    assert_eq!(
        (switching.from, switching.to, switching.ticks_left),
        (1, 2, 60)
    );
    assert_eq!(sim.launcher_of(who).unwrap().magazine, 20);
}
