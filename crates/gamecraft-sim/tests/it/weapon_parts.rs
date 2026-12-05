//! The held parts of the weapons a character carries (`docs/design/held-weapon.md`, *Carried
//! in slots*, and `docs/design/clips.md`, *Held part states*), where `feat/weapon-switch` met
//! `feat/parts`: the parts the simulation keeps, moves and shows are those of the launcher in
//! the hands; a switch starts the parts of the slot drawn where it declares them, as what the
//! slot keeps of its magazine says, with the selector lever at that slot's fire mode;
//! `launcher.part` and `launcher.charge` act on the slot in the hands; and the selector
//! follows the fire mode of the slot in the hands too, told to the picture.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::flat_world;
use gamecraft_sim::weapons::Switch;
use gamecraft_sim::{EventKind, Input, Sim, SimError};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, FireMode, Launcher, Part, PartRole, PartStates,
    Parts, SelectorPart, WeaponSlot, Weapons,
};

/// A rifle of three rounds with a cover, a bolt and a selector lever: the lever has a state
/// for `semi` and `auto`, and is declared to start at `auto` (the fire mode wins: it starts
/// on the first mode).
fn rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 3,
        reload_s: 1.0,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        fire_modes: Some(vec![FireMode::Semi, FireMode::Auto]),
        parts: Some(Box::new(Parts {
            cover: Some(Part {
                node: "port_cover".into(),
                states: [("open".to_string(), Some("cover_open".into()))].into(),
            }),
            bolt: Some(Part {
                node: "bolt_carrier".into(),
                states: [("back".to_string(), Some("bolt_back".into()))].into(),
            }),
            selector: Some(SelectorPart {
                node: "selector".into(),
                at_start: "auto".into(),
                states: [
                    ("semi".to_string(), Some("selector_semi".into())),
                    ("auto".to_string(), Some("selector_auto".into())),
                ]
                .into(),
            }),
        })),
        ..Launcher::default()
    }
}

/// A submachine gun of twenty rounds with a selector lever and nothing else: `burst` and
/// `semi`, declared to start at `semi` (the fire mode wins: `burst`, its first).
fn smg() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 400.0,
        mass_kg: 0.008,
        ballistic_coefficient: 120.0,
        dispersion_mrad: 0.0,
        rate_s: 0.05,
        magazine: 20,
        reload_s: 1.5,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        fire_modes: Some(vec![FireMode::Burst, FireMode::Semi]),
        parts: Some(Box::new(Parts {
            selector: Some(SelectorPart {
                node: "selector".into(),
                at_start: "semi".into(),
                states: [
                    ("burst".to_string(), Some("selector_burst".into())),
                    ("semi".to_string(), Some("selector_semi".into())),
                ]
                .into(),
            }),
            ..Parts::default()
        })),
        ..Launcher::default()
    }
}

/// A character carrying the rifle (in its hands) and the submachine gun, drawn in 0.5 s.
fn world() -> gamecraft_world::World {
    let mut w = flat_world(0.0);
    w.add_entity(EntityDraft {
        name: "carrier".into(),
        components: vec![
            Component::Character(Character::default()),
            Component::Weapons(Weapons {
                slots: vec![
                    WeaponSlot {
                        name: "rifle".into(),
                        launcher: rifle(),
                        model: None,
                        held_socket: None,
                        stowed_socket: None,
                        attachments: Vec::new(),
                        switch_s: WeaponSlot::DEFAULT_SWITCH_S,
                    },
                    WeaponSlot {
                        name: "smg".into(),
                        launcher: smg(),
                        model: None,
                        held_socket: None,
                        stowed_socket: None,
                        attachments: Vec::new(),
                        switch_s: 0.5,
                    },
                ],
                active: 0,
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

/// The simulation of the world, its character, after the ticks before anything is asked.
fn started() -> (Sim, EntityId) {
    let w = world();
    let who = w.entities().find(|e| e.name == "carrier").unwrap().id;
    let mut sim = Sim::new(w).unwrap();
    sim.step(2);
    sim.take_events();
    sim.take_fired();
    (sim, who)
}

/// The held parts of `who`, by role; a launcher without a part has no entry for it.
fn states(sim: &Sim, who: EntityId) -> PartStates {
    sim.part_states(who)
        .expect("the launcher in the hands declares parts")
        .clone()
}

fn state(sim: &Sim, who: EntityId, role: PartRole) -> String {
    states(sim, who)
        .get(&role)
        .unwrap_or_else(|| panic!("no {role:?} part"))
        .clone()
}

/// The nodes of `who`'s held parts as the picture draws them, in order.
fn nodes(sim: &Sim, who: EntityId) -> Vec<String> {
    sim.part_clips()
        .into_iter()
        .find(|(id, _)| *id == who)
        .map_or_else(Vec::new, |(_, clips)| {
            clips.into_iter().map(|c| c.node).collect()
        })
}

/// The input that switches to `ask`, alone.
fn switching(ask: Switch) -> Input {
    Input {
        weapon: Some(ask),
        ..Input::default()
    }
}

/// The input that presses `fire_mode`.
fn pressing() -> Input {
    Input {
        fire_mode: true,
        ..Input::default()
    }
}

/// Switches `who` to `ask` and steps one tick: the slot asked is in the hands from then on.
fn switch(sim: &mut Sim, who: EntityId, ask: Switch) {
    let said = format!("{ask:?}");
    sim.set_input(who, switching(ask)).unwrap();
    sim.step(1);
    assert!(
        sim.take_events()
            .iter()
            .any(|e| matches!(e.kind, EventKind::Weapon { .. })),
        "switched to {said}"
    );
}

/// A switch puts the selector lever of the slot drawn at that slot's fire mode: where an
/// input stepped it, else its first (not where the lever is declared to start); each slot
/// keeps its own mode; and the fire mode of the slot in the hands moves its lever, told to
/// the picture like a plain launcher's.
#[test]
fn a_switch_puts_the_selector_of_the_slot_drawn_at_that_slots_mode() {
    let (mut sim, who) = started();
    assert_eq!(
        state(&sim, who, PartRole::Selector),
        "semi",
        "the rifle's first mode"
    );
    assert_eq!(sim.fire_mode(who), Some(FireMode::Semi));
    assert_eq!(
        nodes(&sim, who),
        ["port_cover", "bolt_carrier", "selector"],
        "the parts of the launcher in the hands, in role order"
    );
    // The rifle's mode steps, and its lever follows.
    sim.set_input(who, pressing()).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Auto));
    assert_eq!(state(&sim, who, PartRole::Selector), "auto");
    let told = sim.take_fired();
    assert_eq!(
        (told.len(), told[0].selector),
        (1, Some(FireMode::Auto)),
        "{told:?}"
    );
    // The submachine gun is drawn: its lever is at its own first mode, and it has no cover
    // or bolt.
    switch(&mut sim, who, Switch::Next);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Burst));
    assert_eq!(state(&sim, who, PartRole::Selector), "burst");
    assert_eq!(nodes(&sim, who), ["selector"], "the lever is all it has");
    assert!(!states(&sim, who).contains_key(&PartRole::Cover));
    // Its mode steps too, and its lever follows.
    sim.set_input(who, pressing()).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Semi));
    assert_eq!(state(&sim, who, PartRole::Selector), "semi");
    // Back to the rifle: its lever is where its own mode puts it.
    switch(&mut sim, who, Switch::Previous);
    assert_eq!(sim.fire_mode(who), Some(FireMode::Auto));
    assert_eq!(state(&sim, who, PartRole::Selector), "auto");
    assert_eq!(nodes(&sim, who), ["port_cover", "bolt_carrier", "selector"]);
    assert_eq!(state(&sim, who, PartRole::Cover), Part::CLOSED);
    assert_eq!(state(&sim, who, PartRole::Bolt), Part::HOME);
    // And the submachine gun's mode is where it was left.
    switch(&mut sim, who, Switch::named("smg"));
    assert_eq!(sim.fire_mode(who), Some(FireMode::Semi));
    assert_eq!(state(&sim, who, PartRole::Selector), "semi");
}

/// A slot drawn again shows what its magazine says: the cover open where it has fired and
/// the bolt back where it is empty; `launcher.charge` and `launcher.part` act on the slot in
/// the hands, and refuse a part it does not have.
#[test]
fn the_slot_drawn_again_shows_what_its_magazine_says_and_the_parts_commands_follow_the_hands() {
    let (mut sim, who) = started();
    // The rifle empties: the cover opens at the first shot, the bolt goes back at the last.
    sim.set_input(who, pressing()).unwrap();
    sim.step(1);
    assert_eq!(
        sim.fire_mode(who),
        Some(FireMode::Auto),
        "it fires while held"
    );
    sim.set_input(
        who,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    let mut ticks = 0;
    while sim.magazine_of(who).unwrap().left > 0 && ticks < 120 {
        sim.step(1);
        ticks += 1;
    }
    assert_eq!(
        sim.magazine_of(who).unwrap().left,
        0,
        "empty after {ticks} ticks"
    );
    sim.set_input(who, Input::default()).unwrap();
    assert_eq!(state(&sim, who, PartRole::Cover), Part::OPEN);
    assert_eq!(state(&sim, who, PartRole::Bolt), Part::BACK);
    // The submachine gun is drawn: neither a cover nor a bolt to charge or set (its parts
    // are its own: the rifle's cover and bolt are not kept for it).
    switch(&mut sim, who, Switch::Next);
    assert_eq!(
        rounds(&sim, who, 0),
        0,
        "the rifle's reload was cancelled, it stays empty"
    );
    assert_eq!(
        states(&sim, who).len(),
        1,
        "the lever is all it has: {:?}",
        states(&sim, who)
    );
    for (err, said) in [
        (sim.charge(who).unwrap_err(), "has no bolt part"),
        (
            sim.set_part(who, PartRole::Cover, Part::CLOSED)
                .unwrap_err(),
            "has no cover part",
        ),
    ] {
        assert!(matches!(err, SimError::BadInput(_)), "{err}");
        assert!(err.to_string().contains(said), "{err}");
    }
    // The rifle is drawn again, empty and having fired: the cover open, the bolt back.
    switch(&mut sim, who, Switch::Previous);
    assert_eq!(state(&sim, who, PartRole::Cover), Part::OPEN);
    assert_eq!(state(&sim, who, PartRole::Bolt), Part::BACK);
    assert_eq!(sim.magazine_of(who).unwrap().left, 0);
    // A hand racks the charging handle, and closes the cover.
    sim.charge(who).unwrap();
    assert_eq!(state(&sim, who, PartRole::Bolt), Part::HOME);
    sim.set_part(who, PartRole::Cover, Part::CLOSED).unwrap();
    assert_eq!(state(&sim, who, PartRole::Cover), Part::CLOSED);
    // The lever too: `launcher.part` sets it where it is.
    sim.set_part(who, PartRole::Selector, "semi").unwrap();
    assert_eq!(state(&sim, who, PartRole::Selector), "semi");
    assert_eq!(
        sim.fire_mode(who),
        Some(FireMode::Auto),
        "the mode is unchanged by the lever"
    );
    // A state the part does not have is refused, naming it.
    let err = sim.set_part(who, PartRole::Bolt, "open").unwrap_err();
    assert!(err.to_string().contains("`open`"), "{err}");
}

/// The rounds left in the slot `slot` of `who`.
fn rounds(sim: &Sim, who: EntityId, slot: usize) -> u32 {
    sim.slot_magazine(who, slot).unwrap().left
}

/// The parts of the slot drawn are in the state hash: two runs that switch the same way hash
/// the same, and a cover closed by hand after the switch hashes differently from one left
/// open, with everything else the same.
#[test]
fn the_parts_of_the_slot_drawn_are_in_the_state_hash() {
    let run = |close: bool| {
        let (mut sim, who) = started();
        // One shot: the cover opens, the slot keeps 2 rounds.
        sim.set_input(
            who,
            Input {
                fire: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        sim.set_input(who, Input::default()).unwrap();
        sim.step(3);
        assert_eq!(state(&sim, who, PartRole::Cover), Part::OPEN);
        // Away and back: the cover is open again (the slot has fired).
        switch(&mut sim, who, Switch::Next);
        switch(&mut sim, who, Switch::Previous);
        assert_eq!(sim.carried(who).unwrap().active, 0);
        assert_eq!(state(&sim, who, PartRole::Cover), Part::OPEN);
        let open = sim.state_hash();
        if close {
            sim.set_part(who, PartRole::Cover, Part::CLOSED).unwrap();
        }
        (open, sim.state_hash())
    };
    let (open_a, last_a) = run(false);
    let (open_b, last_b) = run(true);
    assert_eq!(open_a, open_b, "two runs of the same history hash the same");
    assert_eq!(last_a, open_a, "nothing more was done");
    assert_ne!(open_a, last_b, "the cover closed by hand is in the hash");
}

/// The rounds the slot keeps are the slot's: the parts of a slot that never fired are where
/// they start, and a character whose slots declare no part has none (as before the parts).
#[test]
fn a_slot_that_never_fired_starts_where_its_launcher_declares() {
    let (mut sim, who) = started();
    // The submachine gun is drawn first: its lever is at its first mode, and it has the
    // rifle's parts neither.
    switch(&mut sim, who, Switch::named("smg"));
    assert_eq!(rounds(&sim, who, 1), 20);
    assert_eq!(states(&sim, who).len(), 1, "{:?}", states(&sim, who));
    assert_eq!(state(&sim, who, PartRole::Selector), "burst");
    // The rifle, never fired: its cover closed and its bolt home, its lever at its mode.
    switch(&mut sim, who, Switch::named("rifle"));
    assert_eq!(state(&sim, who, PartRole::Cover), Part::CLOSED);
    assert_eq!(state(&sim, who, PartRole::Bolt), Part::HOME);
    assert_eq!(state(&sim, who, PartRole::Selector), "semi");
}
