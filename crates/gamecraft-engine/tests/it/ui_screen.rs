//! The inventory screen (`docs/design/ui.md`): what it shows (`ui.state`), that its moves are
//! exactly the commands an agent sends (the same journal entries and state hash), that it shows
//! a refusal in the pack's words and a move's progress, and that it closes when the body goes
//! out of reach. The world is the looting walkthrough of `transfer.rs` (neutral ids).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use crate::transfer::{id_of, item_of, loot_world};

use gamecraft_engine::{CommandError, Session};
use gamecraft_project::inventory_ui::{Layout, Pane, ScreenOp, SlotTarget};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn step(s: &mut Session, ticks: u64) {
    run(s, "sim.step", json!({"ticks": ticks}));
}

/// The walkthrough's world playing, the insurgent down 1.5 m from the Marine.
fn looting() -> Session {
    let mut s = loot_world();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Insurgent", "component": {"type": "health", "current": 0}}),
    );
    s
}

fn layout() -> Arc<Layout> {
    Arc::new(Layout {
        reasons: [
            ("not_accepted".to_string(), "Does not fit".to_string()),
            ("full_count".to_string(), "No room".to_string()),
        ]
        .into(),
        ..Layout::default()
    })
}

fn hash(s: &mut Session) -> Value {
    run(s, "sim.state", json!({"hash": true}))["hash"].clone()
}

#[test]
fn moves_on_the_screen_journal_exactly_what_the_commands_do() {
    let mut screen = looting();
    let mut agent = looting();
    let (marine, insurgent) = (id_of(&screen, "Marine"), id_of(&screen, "Insurgent"));
    let mag_b = item_of(&mut screen, "Insurgent", "mag_b");
    let grenade_b = item_of(&mut screen, "Insurgent", "grenade_b");
    let rifle_a = item_of(&mut screen, "Marine", "rifle_a");
    let rifle_b = item_of(&mut screen, "Insurgent", "rifle_b");
    let vest = item_of(&mut screen, "Marine", "vest_a");
    let pack = item_of(&mut screen, "Marine", "pack_a");
    screen.set_inventory_layout(Some(layout()));
    run(
        &mut screen,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Insurgent"}),
    );
    let to = |container: u64, slot: &str| SlotTarget {
        container,
        slot: slot.into(),
    };

    // A magazine of the other kind dragged onto a vest pouch: refused, in the pack's words.
    let sent = screen
        .ui_apply(&ScreenOp::Move {
            item: mag_b,
            to: to(vest, "mag_1"),
        })
        .unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["ok"], json!(false));
    let state = run(&mut screen, "ui.state", json!({}));
    assert_eq!(state["refusal"]["reason"], json!("not_accepted"), "{state}");
    assert_eq!(state["refusal"]["text"], json!("Does not fit"));
    assert!(
        state["refusal"]["message"]
            .as_str()
            .unwrap()
            .starts_with("not_accepted: ")
    );
    assert!(
        agent
            .run(
                "inventory.move",
                &json!({"who": marine, "item": mag_b,
                        "to": {"container": vest, "slot": "mag_1"}}),
            )
            .is_err()
    );

    // Into the pack: the move goes, and the screen shows it under way with its progress.
    let sent = screen
        .ui_apply(&ScreenOp::Move {
            item: mag_b,
            to: to(pack, "main"),
        })
        .unwrap();
    assert_eq!(sent[0]["ok"], json!(true), "{sent:?}");
    assert_eq!(sent[0]["command"], json!("inventory.move"));
    run(
        &mut agent,
        "inventory.move",
        json!({"who": marine, "item": mag_b, "to": {"container": pack, "slot": "main"}}),
    );
    let state = run(&mut screen, "ui.state", json!({}));
    assert_eq!(state["refusal"], Value::Null, "a move that goes clears it");
    assert_eq!(state["moving"][0]["item"]["id"], json!(mag_b), "{state}");
    assert_eq!(state["moving"][0]["progress"], json!(0.0));
    for s in [&mut screen, &mut agent] {
        step(s, 144);
    }
    let state = run(&mut screen, "ui.state", json!({}));
    let progress = state["moving"][0]["progress"].as_f64().unwrap();
    assert!((progress - 0.5).abs() < 1e-9, "{progress}");
    for s in [&mut screen, &mut agent] {
        step(s, 150);
    }
    let state = run(&mut screen, "ui.state", json!({}));
    assert_eq!(state["moving"], json!([]));

    // `take` on the body's grenade: the first own slot that takes it (the hands).
    screen
        .ui_apply(&ScreenOp::Take { item: grenade_b })
        .unwrap();
    run(
        &mut agent,
        "inventory.move",
        json!({"who": marine, "item": grenade_b, "to": {"container": marine, "slot": "hands"}}),
    );
    for s in [&mut screen, &mut agent] {
        step(s, 60);
    }
    // `drop` the own rifle, then a double click on the body's: into the primary slot.
    screen.ui_apply(&ScreenOp::Drop { item: rifle_a }).unwrap();
    run(
        &mut agent,
        "inventory.drop",
        json!({"who": marine, "item": rifle_a}),
    );
    for s in [&mut screen, &mut agent] {
        step(s, 60);
    }
    screen
        .ui_apply(&ScreenOp::Activate { item: rifle_b })
        .unwrap();
    run(
        &mut agent,
        "inventory.move",
        json!({"who": marine, "item": rifle_b, "to": {"container": marine, "slot": "primary"}}),
    );
    for s in [&mut screen, &mut agent] {
        step(s, 60);
    }
    // The dropped rifle lies on the ground, which is not this screen's other pane (the body
    // is): the screen does not reach it.
    assert!(
        screen
            .run("ui.act", &json!({"op": "take", "item": rifle_a}))
            .is_err()
    );
    // `ui.act`, the screen's operations as a command, journals the drop, not itself; names
    // stand for ids.
    let acted = run(
        &mut screen,
        "ui.act",
        json!({"op": "drop", "item": "Grenade B"}),
    );
    assert_eq!(
        acted["sent"][0]["command"],
        json!("inventory.drop"),
        "{acted}"
    );
    run(
        &mut agent,
        "inventory.drop",
        json!({"who": marine, "item": grenade_b}),
    );
    for s in [&mut screen, &mut agent] {
        step(s, 120);
    }

    let a = screen.journal().unwrap().entries.clone();
    let b = agent.journal().unwrap().entries.clone();
    assert!(
        a.iter().all(|e| !e.command.starts_with("ui.")),
        "the screen's own commands are not journaled"
    );
    assert_eq!(a, b, "the same journal entries, entry for entry");
    assert_eq!(hash(&mut screen), hash(&mut agent));
    // And the moves landed: the body's rifle is in the Marine's primary slot.
    let got = run(&mut screen, "entity.get", json!({"id": rifle_b}));
    assert_eq!(got["inside"]["container"], json!(marine));
    assert_eq!(got["inside"]["slot"], json!("primary"));
    assert_eq!(
        run(&mut screen, "ui.state", json!({}))["other"],
        json!(insurgent)
    );
}

#[test]
fn the_screen_closes_when_the_body_goes_out_of_reach() {
    let mut s = looting();
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Insurgent"}),
    );
    let hash_open = hash(&mut s);
    run(&mut s, "ui.close", json!({}));
    assert_eq!(
        hash(&mut s),
        hash_open,
        "the screen is no part of the state"
    );
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Insurgent"}),
    );
    // The Marine turns to the body and walks backwards, away from it.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Marine", "face_entity": "Insurgent", "forward": -1}),
    );
    let mut ticks = 0;
    while run(&mut s, "ui.state", json!({}))["open"] == json!(true) {
        step(&mut s, 1);
        ticks += 1;
        assert!(ticks < 600, "still open after 10 s of walking away");
    }
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["closed"], json!("out_of_reach"), "{state}");
    let marine = run(&mut s, "entity.get", json!({"id": "Marine"}));
    let x = marine["position"][0].as_f64().unwrap();
    let z = marine["position"][2].as_f64().unwrap();
    let away = ((x - 1.5) * (x - 1.5) + z * z).sqrt();
    assert!(
        away > 1.6,
        "it closed only once the Marine walked off: {away} m"
    );
    // A closed screen takes no operations.
    assert!(s.ui_apply(&ScreenOp::TakeAll).is_err());
    // And opening it again from there is refused, naming `other`.
    let e = s
        .run(
            "ui.open",
            &json!({"screen": "inventory", "for": "Marine", "other": "Insurgent"}),
        )
        .unwrap_err();
    assert!(e.to_string().contains("`other`"), "{e}");
    assert!(e.to_string().contains("out_of_reach"), "{e}");
}

#[test]
fn the_panes_show_the_tree_the_ground_and_a_magazine_by_feel() {
    let mut s = looting();
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Insurgent"}),
    );
    let state = run(&mut s, "ui.state", json!({}));
    let own = &state["panes"]["own"];
    assert_eq!(own["title"], json!("Marine"));
    let slots: Vec<(String, u64)> = own["slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["slot"].as_str().unwrap().to_string(),
                s["depth"].as_u64().unwrap(),
            )
        })
        .collect();
    // The vest's pouches follow the vest's slot, one level deeper; the pack's slot follows
    // the back.
    let at = |name: &str| slots.iter().position(|(n, _)| n == name).unwrap();
    assert!(
        at("armour") < at("mag_1") && at("mag_1") < at("primary"),
        "{slots:?}"
    );
    assert_eq!(slots[at("mag_1")].1, 1);
    assert_eq!(slots[at("main")].1, 1);
    // The body's rig is listed (taking it is refused, but its pouches are free).
    let other = &state["panes"]["other"];
    assert_eq!(other["kind"], json!("container"));
    let names: Vec<&str> = other["slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["slot"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["rig", "mag1", "pocket_l", "pocket_r", "primary"]);
    assert_eq!(other["slots"][1]["of"], json!("Rig B"));
    // The rig itself, double clicked: refused not_lootable, shown.
    let rig = item_of(&mut s, "Insurgent", "rig_b");
    s.ui_apply(&ScreenOp::Activate { item: rig }).unwrap();
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["refusal"]["reason"], json!("not_lootable"), "{state}");
    assert!(
        state["refusal"]["text"]
            .as_str()
            .unwrap()
            .starts_with("not_lootable: "),
        "without a layout the engine's sentence"
    );

    // A magazine with rounds is told by feel in the words of the HUD profile, never counted.
    let mut s = common::with_inventory(false);
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Scout"}),
    );
    let state = run(&mut s, "ui.state", json!({}));
    let pouch = &state["panes"]["own"]["slots"][0];
    assert_eq!(pouch["slot"], json!("pouch"));
    assert_eq!(pouch["items"][0]["feel"], json!("MAGAZINE FULL"), "{state}");
    assert_eq!(pouch["items"][0]["rounds"], Value::Null);
    let ground = &state["panes"]["other"];
    assert_eq!(ground["kind"], json!("ground"));
    let loose = ground["ground"][0]["id"].as_u64().unwrap();
    assert_eq!(ground["ground"][0]["name"], json!("Loose Magazine"));
    // `take_all` picks it up (on a document it lands at once).
    let sent = s.ui_apply(&ScreenOp::TakeAll).unwrap();
    assert_eq!(sent[0]["command"], json!("inventory.pickup"), "{sent:?}");
    assert_eq!(sent[0]["params"], json!({"who": 3, "item": loose}));
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["panes"]["other"]["ground"], json!([]));
    // An item the screen does not show is refused, naming `item`.
    let e = s.ui_apply(&ScreenOp::Drop { item: 999_999 }).unwrap_err();
    assert!(e.contains("`item`"), "{e}");
    // The pane an item is in, for the window.
    assert_eq!(s.ui_view().unwrap().pane_of(loose), Some(Pane::Own));
}

#[test]
fn bad_parameters_are_named() {
    let mut s = looting();
    let named = |s: &mut Session, command: &str, params: Value, needle: &str| {
        let e = s.run(command, &params).expect_err(&params.to_string());
        assert!(e.to_string().contains(needle), "{command} {params}: {e}");
        e
    };
    named(&mut s, "ui.open", json!({"screen": "map"}), "screen");
    named(&mut s, "ui.open", json!({}), "screen");
    named(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Nobody"}),
        "`for`",
    );
    // The Insurgent is down: it opens no screen.
    named(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Insurgent"}),
        "down",
    );
    named(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Marine"}),
        "`other`",
    );
    // An item lying on the ground has no container.
    named(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Radio"}),
        "`other`",
    );
    let e = named(&mut s, "ui.act", json!({"op": "take_all"}), "ui.open");
    assert!(matches!(e, CommandError::Failed(_)));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine"}),
    );
    named(&mut s, "ui.act", json!({"op": "fly"}), "op");
    named(&mut s, "ui.act", json!({"op": "move", "item": 4}), "`to`");
    named(&mut s, "ui.act", json!({"op": "drop"}), "`item`");
    named(
        &mut s,
        "ui.act",
        json!({"op": "to_pane", "item": 4, "pane": "left"}),
        "pane",
    );
    // Nothing of it is in the journal.
    assert!(
        s.journal()
            .unwrap()
            .entries
            .iter()
            .all(|e| !e.command.starts_with("ui."))
    );
}
