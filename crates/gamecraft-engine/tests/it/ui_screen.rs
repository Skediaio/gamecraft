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
use crate::transfer::{id_of, item_of, loot_world, pickup_order_wearing};

use gamecraft_engine::{CommandError, Session};
use gamecraft_project::hud::Words;
use gamecraft_project::inventory_ui::{Layout, Pane, PaneLayout, ScreenOp, SlotTarget};
use gamecraft_world::{EntityId, Terrain, TerrainSource, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;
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
            (
                "not_accepted".to_string(),
                Words::Literal("Does not fit".into()),
            ),
            ("full_count".to_string(), Words::Literal("No room".into())),
        ]
        .into(),
        ..Layout::default()
    })
}

fn hash(s: &mut Session) -> Value {
    run(s, "sim.state", json!({"hash": true}))["hash"].clone()
}

/// A container inside a container starts folded on the screen (2026-12-06, `ui_fold.rs`):
/// its slots are rows only once a press unfolds it. Unfold `items` as that press does.
fn unfold(s: &mut Session, items: &[u64]) {
    for item in items {
        s.ui_apply(&ScreenOp::Fold { item: *item }).unwrap();
    }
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
    // The body's rig starts folded: what it holds is on the screen once it is unfolded.
    let rig = item_of(&mut screen, "Insurgent", "rig_b");
    unfold(&mut screen, &[rig]);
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
fn the_own_pane_drops_into_the_first_slot_of_the_pickup_order_wherever_it_is_worn() {
    let mut screen = looting();
    let (marine, pack) = (
        id_of(&screen, "Marine"),
        item_of(&mut screen, "Marine", "pack_a"),
    );
    let grenade_b = item_of(&mut screen, "Insurgent", "grenade_b");
    let radio = id_of(&screen, "Radio");
    pickup_order_wearing(&mut screen, pack);
    run(
        &mut screen,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Insurgent"}),
    );
    // The body's rig starts folded: the grenade in its pouch is on the screen once it is
    // unfolded.
    let rig = item_of(&mut screen, "Insurgent", "rig_b");
    unfold(&mut screen, &[rig]);
    // `take` on the body's grenade: the pack's `main`, the first name, though it is the
    // pack's slot and not the body's.
    let sent = screen
        .ui_apply(&ScreenOp::Take { item: grenade_b })
        .unwrap();
    assert_eq!(sent[0]["command"], json!("inventory.move"), "{sent:?}");
    assert_eq!(
        sent[0]["params"]["to"],
        json!({"container": pack, "slot": "main"}),
        "{sent:?}"
    );
    assert_eq!(sent[0]["ok"], json!(true), "{sent:?}");
    // A ground item dropped on the own pane: `inventory.pickup` without a target, which goes
    // where the `pickup_order` says.
    run(&mut screen, "ui.close", json!({}));
    run(
        &mut screen,
        "ui.open",
        json!({"screen": "inventory", "for": marine}),
    );
    let sent = screen
        .ui_apply(&ScreenOp::ToPane {
            item: radio,
            pane: Pane::Own,
        })
        .unwrap();
    assert_eq!(sent[0]["command"], json!("inventory.pickup"), "{sent:?}");
    assert!(sent[0]["params"].get("to").is_none(), "{sent:?}");
    assert_eq!(
        sent[0]["result"]["to"]["container"],
        json!(pack),
        "{sent:?}"
    );
    assert_eq!(sent[0]["result"]["to"]["slot"], json!("main"), "{sent:?}");
}

#[test]
fn a_pane_with_more_rows_than_fit_scrolls_and_the_state_says_how_far() {
    let mut s = looting();
    // More on the ground within reach than any pane holds.
    for i in 0..100 {
        run(
            &mut s,
            "prefab.spawn",
            json!({"prefab": "radio_a", "name": format!("Radio {i}"),
                   "at": [-0.3 + 0.05 * f64::from(i % 10), 0.1 + 0.05 * f64::from(i / 10)]}),
        );
    }
    let marine = id_of(&s, "Marine");
    let before = s.journal().unwrap().entries.len();
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": marine}),
    );
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["scroll"], json!({"own": 0, "other": 0}), "{state}");
    // The 100 radios and the world's own loose one.
    let ground = state["panes"]["other"]["ground"].as_array().unwrap().len();
    assert_eq!(ground, 101);
    // Down five rows: nothing is sent, the journal does not grow, the state says five.
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 5}),
    );
    assert_eq!(acted["sent"], json!([]), "{acted}");
    assert_eq!(acted["scroll"], json!({"own": 0, "other": 5}), "{acted}");
    assert_eq!(s.journal().unwrap().entries.len(), before);
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["scroll"], json!({"own": 0, "other": 5}), "{state}");
    // The hash does not move: the scroll is the window's.
    let hash_before = hash(&mut s);
    run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": 2}),
    );
    assert_eq!(hash(&mut s), hash_before);
    // Kept to the pane's own list and the rows the pane shows at once (19 at the default
    // text size): its last row is the last one drawn, no further (2026-12-08).
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 1000}),
    );
    assert_eq!(acted["scroll"]["other"], json!(ground - 19), "{acted}");
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": -1000}),
    );
    assert_eq!(acted["scroll"]["other"], json!(0), "{acted}");
    // The own pane: its rows are the slots and their items, fewer than the pane shows, so
    // its list does not scroll.
    let state = run(&mut s, "ui.state", json!({}));
    let rows: usize = state["panes"]["own"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|slot| 1 + slot["items"].as_array().unwrap().len())
        .sum();
    assert!(rows < 19, "{rows} rows");
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": 1000}),
    );
    assert_eq!(acted["scroll"]["own"], json!(0), "{acted}");
    // A new screen starts unscrolled.
    run(&mut s, "ui.close", json!({}));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": marine}),
    );
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["scroll"],
        json!({"own": 0, "other": 0})
    );
    // Bad parameters name the field.
    for (params, needle) in [
        (json!({"op": "scroll", "by": 1}), "`pane`"),
        (json!({"op": "scroll", "pane": "own"}), "`by`"),
        (json!({"op": "scroll", "pane": "left", "by": 1}), "pane"),
    ] {
        let e = s.run("ui.act", &params).unwrap_err().to_string();
        assert!(e.contains(needle), "{params}: `{e}` lacks `{needle}`");
    }
    let e = s
        .run("ui.act", &json!({"op": "scroll", "pane": "own", "by": 1.5}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("by"), "{e}");
}

/// A scroll is kept to the pane's own list, counted as the picture counts it (a slot drawn in
/// a box of the layout is not in the list), and to the rows the pane shows at once (game
/// request 100, 2026-12-08: `ui.act {op: "scroll", pane: "own", by: 1000}` answered 45 where
/// the own list had 25 rows and the other 21).
#[test]
fn a_scroll_is_kept_to_its_own_panes_list_and_to_the_rows_the_pane_shows() {
    let mut s = looting();
    let marine = id_of(&s, "Marine");
    let vest = item_of(&mut s, "Marine", "vest_a");
    let pack = item_of(&mut s, "Marine", "pack_a");
    // A layout that draws three slots of the Marine in boxes: their rows are not in the list.
    let boxed = ["primary", "uniform", "hands"];
    let boxes: BTreeMap<String, [f64; 4]> = [
        ("primary".into(), [0.60, 0.05, 0.18, 0.10]),
        ("uniform".into(), [0.60, 0.20, 0.18, 0.10]),
        ("hands".into(), [0.60, 0.35, 0.18, 0.10]),
    ]
    .into();
    s.set_inventory_layout(Some(Arc::new(Layout {
        own: PaneLayout {
            slot_boxes: boxes,
            ..PaneLayout::default()
        },
        ..Layout::default()
    })));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": marine}),
    );
    // The own list: 25 rows. The vest and the pack unfolded: the vest's two slots with three
    // magazines and a grenade, the pack's slot with fifteen grenades; the slots in boxes (the
    // rifle, the shirt, the empty hands) are 5 rows more that the list does not count.
    unfold(&mut s, &[vest, pack]);
    for _ in 0..15 {
        run(
            &mut s,
            "inventory.spawn",
            json!({"prefab": "grenade_a", "into": {"container": pack, "slot": "main"}}),
        );
    }
    // The other pane, the ground within reach: 21 items (the world's own radio and twenty).
    for i in 0..20 {
        run(
            &mut s,
            "prefab.spawn",
            json!({"prefab": "radio_a", "name": format!("Radio {i}"),
                   "at": [-0.3 + 0.05 * f64::from(i % 10), 0.1 + 0.05 * f64::from(i / 10)]}),
        );
    }
    let state = run(&mut s, "ui.state", json!({}));
    let own: usize = state["panes"]["own"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|slot| !(slot["depth"] == 0 && boxed.contains(&slot["slot"].as_str().unwrap())))
        .map(|slot| 1 + slot["items"].as_array().unwrap().len())
        .sum();
    let other = state["panes"]["other"]["ground"].as_array().unwrap().len();
    assert_eq!((own, other), (25, 21), "{state}");
    assert_eq!(state["scroll"], json!({"own": 0, "other": 0}), "{state}");
    let before = s.journal().unwrap().entries.len();
    let hash_before = hash(&mut s);

    // Down by a thousand rows: the own pane stops where its last row is the last one the pane
    // shows (19 rows at the default text size), and the other pane's rows are not counted in.
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": 1000}),
    );
    assert_eq!(
        acted["scroll"],
        json!({"own": 25 - 19, "other": 0}),
        "{acted}"
    );
    assert_eq!(acted["sent"], json!([]), "{acted}");
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 1000}),
    );
    assert_eq!(
        acted["scroll"],
        json!({"own": 25 - 19, "other": 21 - 19}),
        "{acted}"
    );
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["scroll"],
        json!({"own": 25 - 19, "other": 21 - 19})
    );
    assert_eq!(s.journal().unwrap().entries.len(), before);
    assert_eq!(hash(&mut s), hash_before, "the scroll is the window's");
    // Up by a thousand: the top of each list.
    run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": -1000}),
    );
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": -1000}),
    );
    assert_eq!(acted["scroll"], json!({"own": 0, "other": 0}), "{acted}");

    // A pane whose list has fewer rows than the pane shows does not scroll: the vest and the
    // pack folded again, the own list has 5 rows.
    unfold(&mut s, &[vest, pack]);
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": 1000}),
    );
    assert_eq!(acted["scroll"]["own"], json!(0), "{acted}");
    unfold(&mut s, &[vest, pack]);

    // A list that shrank under its scroll keeps it to what it has now: in `ui.state`, in the
    // answer and for the scroll that follows.
    run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 1000}),
    );
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["scroll"]["other"], json!(21 - 19), "{state}");
    let radios: Vec<u64> = state["panes"]["other"]["ground"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_u64().unwrap())
        .collect();
    for radio in radios.iter().skip(2) {
        run(&mut s, "inventory.remove", json!({"item": radio}));
    }
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["scroll"],
        json!({"own": 0, "other": 0}),
        "two rows fit: nothing to scroll"
    );
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 3}),
    );
    assert_eq!(acted["scroll"]["other"], json!(0), "{acted}");
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": -3}),
    );
    assert_eq!(acted["scroll"]["other"], json!(0), "{acted}");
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
    // The worn containers start folded, one row each with a count of what they hold.
    let (vest, pack, rig) = (
        item_of(&mut s, "Marine", "vest_a"),
        item_of(&mut s, "Marine", "pack_a"),
        item_of(&mut s, "Insurgent", "rig_b"),
    );
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        state["folded"],
        json!([vest, pack, rig]),
        "{}",
        state["folded"]
    );
    unfold(&mut s, &[vest, pack, rig]);
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["folded"], json!([]), "{}", state["folded"]);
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

/// A world for a long slot and a stack (2026-12-08): Scout with a `pouch` that holds 200
/// units and empty `hands`, a crate with one slot `bin`, and thirty bolts in the crate. The
/// prefabs: `rounds`, a stack of 60 at most, and `bolt`, a single thing.
fn pouch_world() -> Session {
    let mut w = World::new("Pouch", 5);
    w.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(w);
    for prefab in [
        json!({"id": "rounds", "name": "Rounds", "components": [
            {"type": "item", "mass_kg": 0.01, "volume_l": 0.001, "tags": ["ammo"],
             "stack_max": 60}]}),
        json!({"id": "bolt", "name": "Bolt", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 1.0, "tags": ["thing"]}]}),
    ] {
        run(&mut s, "prefab.add", prefab);
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "slots": [
                {"name": "pouch", "max_count": 200}, {"name": "hands", "max_count": 1}]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "at": [1, 0], "components": [
            {"type": "container", "lootable": "always", "slots": [{"name": "bin"}]}]}),
    );
    for _ in 0..30 {
        run(
            &mut s,
            "inventory.spawn",
            json!({"prefab": "bolt", "into": {"container": "Crate", "slot": "bin"}}),
        );
    }
    s
}

/// A layout that draws the own pane's `pouch` and the other pane's `bin` in a box half the
/// pane tall: nine item rows at the default text size (`box_rows`).
fn tall_boxes() -> Arc<Layout> {
    Arc::new(Layout {
        own: PaneLayout {
            slot_boxes: [("pouch".to_string(), [0.05, 0.02, 0.30, 0.50])].into(),
            ..PaneLayout::default()
        },
        other: PaneLayout {
            slot_boxes: [("bin".to_string(), [0.05, 0.02, 0.30, 0.50])].into(),
            ..PaneLayout::default()
        },
        ..Layout::default()
    })
}

/// The `window` of slot `slot` in the pane `pane` of a `ui.state` answer.
fn window_of(state: &Value, pane: &str, slot: &str) -> Value {
    state["panes"][pane]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["slot"] == slot)
        .unwrap_or_else(|| panic!("{pane}/{slot} is not on the screen: {state}"))["window"]
        .clone()
}

/// What the slot `slot` of the own pane holds, as `(id, count)` pairs.
fn held(s: &mut Session, who: u64, slot: &str) -> Vec<(u64, u64)> {
    run(s, "inventory.get", json!({"entity": who}))["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == slot)
        .unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["id"].as_u64().unwrap(), i["count"].as_u64().unwrap()))
        .collect()
}

/// A slot the layout draws in a box is a list of its own (2026-12-08): `ui.state` says what
/// the box shows, `ui.act scroll` with `slot` moves it, kept to the slot's items and the rows
/// the box has, and the pane's own list is not moved by it.
#[test]
fn a_slot_in_a_box_scrolls_its_own_list_and_the_state_says_what_it_shows() {
    let mut s = pouch_world();
    let (scout, crate_id) = (id_of(&s, "Scout"), id_of(&s, "Crate"));
    let open = |s: &mut Session| {
        run(
            s,
            "ui.open",
            json!({"screen": "inventory", "for": scout, "other": crate_id}),
        )
    };
    // Without a layout no slot is in a box: nothing says a window, and `slot` is refused.
    open(&mut s);
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(window_of(&state, "other", "bin"), Value::Null, "{state}");
    let e = s
        .run(
            "ui.act",
            &json!({"op": "scroll", "pane": "other", "slot": "bin", "by": 1}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("`slot`") && e.contains("no pack layout"), "{e}");
    run(&mut s, "ui.close", json!({}));
    s.set_inventory_layout(Some(tall_boxes()));
    open(&mut s);

    // Nine rows of the thirty bolts, from the first; the own pane's pouch, empty, is in a box
    // too, and the hands, not in one, say nothing.
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        window_of(&state, "other", "bin"),
        json!({"first": 0, "total": 30, "fits": 9}),
        "{state}"
    );
    assert_eq!(
        window_of(&state, "own", "pouch"),
        json!({"first": 0, "total": 0, "fits": 9}),
        "{state}"
    );
    assert_eq!(window_of(&state, "own", "hands"), Value::Null, "{state}");
    // A picture of the screen (open or not) is laid out from the same numbers.
    let picture = s
        .ui_view_for(EntityId(scout), Some(EntityId(crate_id)))
        .unwrap();
    assert_eq!(
        picture.pane(Pane::Other).slots[0]
            .window
            .map(|w| (w.first, w.total, w.fits)),
        Some((0, 30, 9))
    );
    let revision = s.revision();
    let before = hash(&mut s);

    // Down by a thousand rows: the box stops where its last row is its last item; the pane's
    // own list (nothing, with its one slot in a box) is not moved.
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "slot": "bin", "by": 1000}),
    );
    assert_eq!(
        acted["window"],
        json!({"pane": "other", "slot": "bin", "first": 21, "total": 30, "fits": 9}),
        "{acted}"
    );
    assert_eq!(acted["scroll"], json!({"own": 0, "other": 0}), "{acted}");
    assert_eq!(acted["sent"], json!([]), "{acted}");
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        window_of(&state, "other", "bin")["first"],
        json!(21),
        "{state}"
    );
    // Back up past its top: the first row again.
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "slot": "bin", "by": -1000}),
    );
    assert_eq!(acted["window"]["first"], json!(0), "{acted}");
    // The pane's list scrolls on its own, without `slot`, and leaves the box alone.
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "slot": "bin", "by": 4}),
    );
    assert_eq!(acted["window"]["first"], json!(4), "{acted}");
    let acted = run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 4}),
    );
    assert_eq!(acted["scroll"]["other"], json!(0), "a list with no rows");
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        window_of(&state, "other", "bin")["first"],
        json!(4),
        "{state}"
    );

    // None of the scrolls reached the world, the document or the hash.
    assert_eq!(s.revision(), revision);
    assert_eq!(hash(&mut s), before);
    // A list that shrinks under its scroll is answered as it is: twenty bolts left, the box
    // can go no further than its twelfth.
    let bolts = run(&mut s, "inventory.get", json!({"entity": crate_id}))["slots"][0]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_u64().unwrap())
        .collect::<Vec<u64>>();
    for bolt in &bolts[..10] {
        run(&mut s, "entity.remove", json!({"id": bolt}));
    }
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        window_of(&state, "other", "bin"),
        json!({"first": 4, "total": 20, "fits": 9}),
        "{state}"
    );
    run(
        &mut s,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "slot": "bin", "by": 1000}),
    );
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        window_of(&state, "other", "bin")["first"],
        json!(11),
        "{state}"
    );
    for bolt in &bolts[10..25] {
        run(&mut s, "entity.remove", json!({"id": bolt}));
    }
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        window_of(&state, "other", "bin"),
        json!({"first": 0, "total": 5, "fits": 9}),
        "five left: the box shows them all from the first"
    );
    // A new screen starts unscrolled.
    run(&mut s, "ui.close", json!({}));
    open(&mut s);
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        window_of(&state, "other", "bin")["first"],
        json!(0),
        "{state}"
    );
    // Bad parameters name the field: a slot the pane does not have, one not in a box, a `slot`
    // that is no name, and a `by` that is missing. None of them reaches the world.
    let (revision, before) = (s.revision(), hash(&mut s));
    for (params, needle) in [
        (
            json!({"op": "scroll", "pane": "other", "slot": "nope", "by": 1}),
            "`slot`: the other pane has no slot named \"nope\"",
        ),
        (
            json!({"op": "scroll", "pane": "own", "slot": "hands", "by": 1}),
            "slot \"hands\" of the own pane is not drawn in a box",
        ),
        (
            json!({"op": "scroll", "pane": "other", "slot": 7, "by": 1}),
            "`slot`",
        ),
        (
            json!({"op": "scroll", "pane": "other", "slot": "bin"}),
            "`by`",
        ),
    ] {
        let e = s.run("ui.act", &params).unwrap_err().to_string();
        assert!(e.contains(needle), "{params}: `{e}` lacks `{needle}`");
    }
    assert_eq!(s.revision(), revision);
    assert_eq!(hash(&mut s), before);
}

/// A stack on the screen splits through the count entry (2026-12-08): a press opens it at
/// half the stack, its plus and minus keep the count from 1 to one less than the stack, and
/// a second press sends exactly the `inventory.move {who, item, count}` an agent would send:
/// the same journal entries and the same state hash. On a running world it is the character's
/// timed move, and a refusal of the command is the screen's.
#[test]
fn a_stack_on_the_screen_splits_through_the_count_entry_as_the_command_does() {
    let mut screen = pouch_world();
    let mut agent = pouch_world();
    let (scout, crate_id) = (id_of(&screen, "Scout"), id_of(&screen, "Crate"));
    let stack = run(
        &mut screen,
        "inventory.spawn",
        json!({"prefab": "rounds", "count": 60, "into": {"container": scout, "slot": "pouch"}}),
    )["id"]
        .as_u64()
        .unwrap();
    run(
        &mut agent,
        "inventory.spawn",
        json!({"prefab": "rounds", "count": 60, "into": {"container": scout, "slot": "pouch"}}),
    );
    let open = |s: &mut Session| {
        run(
            s,
            "ui.open",
            json!({"screen": "inventory", "for": scout, "other": crate_id}),
        )
    };
    open(&mut screen);
    // No entry is open: `ui.state` says nothing of it, and a plus is refused naming `by`.
    let state = run(&mut screen, "ui.state", json!({}));
    assert!(state["split"].is_null(), "{state}");
    let e = s_err(&mut screen, json!({"op": "split_count", "by": 1}));
    assert!(
        e.contains("`by`") && e.contains("no count entry is open"),
        "{e}"
    );

    // A press on the stack: the entry opens at half of it, and nothing is sent.
    let acted = run(
        &mut screen,
        "ui.act",
        json!({"op": "split", "item": "Rounds"}),
    );
    assert_eq!(acted["sent"], json!([]), "{acted}");
    assert_eq!(
        acted["split"],
        json!({"item": stack, "count": 30, "of": 60}),
        "{acted}"
    );
    let state = run(&mut screen, "ui.state", json!({}));
    assert_eq!(
        state["split"],
        json!({"item": stack, "count": 30, "of": 60}),
        "{state}"
    );
    // Its plus and minus: kept from 1 to one less than the stack, whatever is asked.
    for (by, count) in [(5, 35), (-1000, 1), (1000, 59), (-58, 1), (1, 2)] {
        let acted = run(
            &mut screen,
            "ui.act",
            json!({"op": "split_count", "by": by}),
        );
        assert_eq!(acted["sent"], json!([]), "{acted}");
        assert_eq!(acted["split"]["count"], json!(count), "{acted}");
    }
    // The entry closes without a split, and nothing reached the world or the document.
    let revision = screen.revision();
    let acted = run(&mut screen, "ui.act", json!({"op": "split_cancel"}));
    assert_eq!(acted["split"], Value::Null, "{acted}");
    assert_eq!(held(&mut screen, scout, "pouch"), vec![(stack, 60)]);
    assert_eq!(screen.revision(), revision);

    // A press opens it again at half, and the second press on the stack makes the split with
    // the entry's count: what `inventory.move {who, item, count: 30}` does, entry for entry.
    run(&mut screen, "ui.act", json!({"op": "split", "item": stack}));
    let acted = run(&mut screen, "ui.act", json!({"op": "split", "item": stack}));
    assert_eq!(acted["split"], Value::Null, "the entry closed: {acted}");
    assert_eq!(acted["sent"].as_array().unwrap().len(), 1, "{acted}");
    assert_eq!(
        acted["sent"][0]["command"],
        json!("inventory.move"),
        "{acted}"
    );
    assert_eq!(
        acted["sent"][0]["params"],
        json!({"who": scout, "item": stack, "count": 30}),
        "{acted}"
    );
    assert_eq!(acted["sent"][0]["ok"], json!(true), "{acted}");
    let made = acted["sent"][0]["result"]["item"].as_u64().unwrap();
    assert_ne!(made, stack, "the split is a new entity");
    run(
        &mut agent,
        "inventory.move",
        json!({"who": scout, "item": stack, "count": 30}),
    );
    let got = held(&mut screen, scout, "pouch");
    assert_eq!(
        got.iter().map(|&(_, c)| c).collect::<Vec<u64>>(),
        vec![30, 30],
        "{got:?}"
    );
    assert_eq!(held(&mut agent, scout, "pouch"), got);
    let new = got[1].0;
    assert_eq!(new, made);
    assert_ne!(new, stack);
    // With its count, a split is made at once.
    let acted = run(
        &mut screen,
        "ui.act",
        json!({"op": "split", "item": stack, "count": 1}),
    );
    assert_eq!(acted["sent"][0]["params"]["count"], json!(1), "{acted}");
    assert_eq!(acted["sent"][0]["ok"], json!(true), "{acted}");
    let got = held(&mut screen, scout, "pouch");
    assert_eq!(
        got.iter().map(|&(_, c)| c).collect::<Vec<u64>>(),
        vec![29, 30, 1],
        "{got:?}"
    );
    assert_eq!(got.iter().map(|&(id, _)| id).collect::<Vec<u64>>()[1], made);

    // A refusal of the command is the screen's: the whole stack, none, more than it has.
    for (count, needle) in [
        (30, "takes 1 to 29 units off it"),
        (0, "`count` is 0"),
        (500, "from 1 to 30"),
    ] {
        let acted = run(
            &mut screen,
            "ui.act",
            json!({"op": "split", "item": new, "count": count}),
        );
        assert_eq!(acted["sent"][0]["ok"], json!(false), "{acted}");
        assert!(
            acted["sent"][0]["error"].as_str().unwrap().contains(needle),
            "{acted}"
        );
        let state = run(&mut screen, "ui.state", json!({}));
        assert_eq!(state["refusal"]["item"], json!(new), "{state}");
        assert!(
            state["refusal"]["message"]
                .as_str()
                .unwrap()
                .contains(needle)
        );
    }
    // What is no stack, is not on the screen, or lies on the ground is refused naming `item`.
    for (params, needle) in [
        (json!({"op": "split", "item": "Crate"}), "`item`: item"),
        (json!({"op": "split"}), "`item`"),
        (
            json!({"op": "split", "item": stack, "count": -1}),
            "`count`",
        ),
        (
            json!({"op": "split", "item": stack, "count": 1.5}),
            "`count`",
        ),
        (json!({"op": "split_count"}), "`by`"),
    ] {
        let e = screen.run("ui.act", &params).unwrap_err().to_string();
        assert!(e.contains(needle), "{params}: `{e}` lacks `{needle}`");
    }
    run(&mut screen, "ui.close", json!({}));
    // On the ground within reach: a single thing is no stack, and with a count the split
    // says it takes units off a stack in a slot.
    let ground = run(
        &mut screen,
        "inventory.spawn",
        json!({"prefab": "bolt", "at": [0.5, 0.5]}),
    )["id"]
        .as_u64()
        .unwrap();
    run(
        &mut screen,
        "ui.open",
        json!({"screen": "inventory", "for": scout}),
    );
    let e = s_err(&mut screen, json!({"op": "split", "item": ground}));
    assert!(e.contains("is one unit, not a stack"), "{e}");
    let e = s_err(
        &mut screen,
        json!({"op": "split", "item": ground, "count": 1}),
    );
    assert!(e.contains("is on the ground"), "{e}");

    // While playing, the split is the character's own move: accepted at once, landed after
    // the slot's access time, as the command does it for an agent.
    let mut screen = pouch_world();
    let scout = id_of(&screen, "Scout");
    let stack = run(
        &mut screen,
        "inventory.spawn",
        json!({"prefab": "rounds", "count": 60, "into": {"container": scout, "slot": "pouch"}}),
    )["id"]
        .as_u64()
        .unwrap();
    run(&mut screen, "sim.start", json!({}));
    open(&mut screen);
    let acted = run(&mut screen, "ui.act", json!({"op": "split", "item": stack}));
    assert_eq!(acted["split"]["count"], json!(30), "{acted}");
    let acted = run(&mut screen, "ui.act", json!({"op": "split", "item": stack}));
    assert_eq!(acted["sent"][0]["ok"], json!(true), "{acted}");
    assert_eq!(acted["sent"][0]["result"]["moving"], json!(true), "{acted}");
    let state = run(&mut screen, "ui.state", json!({}));
    assert_eq!(state["moving"][0]["item"]["id"], json!(stack), "{state}");
    assert_eq!(state["moving"][0]["to_slot"], json!("pouch"), "{state}");
    // Not landed yet: the whole stack is the character's move, out of its slot until it lands.
    assert_eq!(held(&mut screen, scout, "pouch"), Vec::new(), "{state}");
    let moving = run(&mut screen, "inventory.get", json!({"entity": scout}))["moving"].clone();
    assert_eq!(
        (
            moving[0]["id"].as_u64(),
            moving[0]["count"].as_u64(),
            moving[0]["to"]["slot"].as_str(),
        ),
        (Some(stack), Some(60), Some("pouch"))
    );
    // What an agent's own `inventory.move {who, item, count: 30}` does in the same world:
    // the same journal, entry for entry, and the same state hash once it has landed.
    let mut agent = pouch_world();
    run(
        &mut agent,
        "inventory.spawn",
        json!({"prefab": "rounds", "count": 60, "into": {"container": scout, "slot": "pouch"}}),
    );
    run(&mut agent, "sim.start", json!({}));
    // The screen's second press queued its move in the first tick of its world; so does this.
    run(
        &mut agent,
        "inventory.move",
        json!({"who": scout, "item": stack, "count": 30}),
    );
    let commands = |s: &Session| -> Vec<String> {
        s.journal()
            .unwrap()
            .entries
            .iter()
            .map(|e| format!("{} {}", e.command, e.params))
            .collect()
    };
    assert_eq!(commands(&screen), commands(&agent), "entry for entry");
    let landed = |s: &mut Session| {
        step(s, 120);
        hash(s)
    };
    assert_eq!(
        landed(&mut screen),
        landed(&mut agent),
        "the same state hash"
    );
    assert_eq!(
        held(&mut screen, scout, "pouch"),
        held(&mut agent, scout, "pouch")
    );
    assert_eq!(
        held(&mut screen, scout, "pouch")
            .iter()
            .map(|&(_, c)| c)
            .collect::<Vec<u64>>(),
        vec![30, 30]
    );
}

/// The error of a `ui.act` that is refused.
fn s_err(s: &mut Session, params: Value) -> String {
    s.run("ui.act", &params).unwrap_err().to_string()
}
