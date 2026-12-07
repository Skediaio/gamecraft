//! A container shown inside a container on the inventory screen starts folded (`docs/design/ui.md`,
//! *Folded containers*): one row with a count of what it holds, until `ui.act fold` unfolds it.
//! The fold is the window's state: in `ui.state`, never in the world, the hash or the journal.
//! A kit of seven items in a pack, the world built by commands (neutral ids).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_project::inventory_ui::ScreenOp;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The prefabs: a bandage, a canteen, a magazine, a kit with one slot, a pack that starts
/// unfolded (`starts_folded: false`) and a vest with a magazine pouch.
fn prefabs(s: &mut Session) {
    for p in [
        json!({"id": "bandage", "name": "Bandage", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.2, "tags": ["bandage"]}]}),
        json!({"id": "canteen", "name": "Canteen", "components": [
            {"type": "item", "mass_kg": 1.1, "volume_l": 1.0, "tags": ["canteen"]}]}),
        json!({"id": "mag", "name": "Magazine", "components": [
            {"type": "item", "mass_kg": 0.5, "volume_l": 0.25, "tags": ["magazine"]}]}),
        json!({"id": "radio", "name": "Radio", "components": [
            {"type": "item", "mass_kg": 1.2, "volume_l": 2.0, "tags": ["radio"],
             "pickup_prompt": "Take"}]}),
        json!({"id": "kit_a", "name": "Kit A", "components": [
            {"type": "item", "mass_kg": 0.8, "volume_l": 6.0, "tags": ["kit"]},
            {"type": "container", "slots": [{"name": "main", "max_count": 8}]}]}),
        // The pack shows its slot from the start: what is worn is seen unfolded, the kit
        // inside it is not.
        json!({"id": "pack_a", "name": "Pack A", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 30.0, "tags": ["worn", "worn.back"],
             "starts_folded": false},
            {"type": "container", "slots": [
                {"name": "main", "accepts": {"none": ["weapon.long", "worn"]},
                 "max_volume_l": 25, "max_mass_kg": 40}]}]}),
        json!({"id": "vest_a", "name": "Vest A", "components": [
            {"type": "item", "mass_kg": 7.4, "volume_l": 10.0, "tags": ["worn", "worn.armour"]},
            {"type": "container", "slots": [
                {"name": "mag_1", "accepts": {"all": ["magazine"]}, "max_count": 2}]}]}),
    ] {
        run(s, "prefab.add", p);
    }
}

/// The Marine wears a vest with a magazine and a pack holding a canteen and a kit of seven
/// bandages; six radios lie on the ground within reach. The screen is open on the ground.
/// `(session, marine, vest, pack, kit, canteen, [bandages])`.
fn kit_screen() -> (Session, u64, u64, u64, u64, u64, Vec<u64>) {
    let mut s = Session::new(gamecraft_world::World::new("Fold", 1));
    prefabs(&mut s);
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "slots": [
                {"name": "armour", "worn": true, "accepts": {"any": ["worn.armour"]}, "max_count": 1},
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]}, "max_count": 1},
                {"name": "hands", "max_count": 1}]}]}),
    );
    let put = |s: &mut Session, prefab: &str, container: Value, slot: &str| -> u64 {
        run(
            s,
            "inventory.spawn",
            json!({"prefab": prefab, "into": {"container": container, "slot": slot}}),
        )["id"]
            .as_u64()
            .unwrap()
    };
    let marine = s.current_world().find("Marine").unwrap().0;
    let vest = put(&mut s, "vest_a", json!("Marine"), "armour");
    put(&mut s, "mag", json!(vest), "mag_1");
    let pack = put(&mut s, "pack_a", json!("Marine"), "back");
    let canteen = put(&mut s, "canteen", json!(pack), "main");
    let kit = put(&mut s, "kit_a", json!(pack), "main");
    let bandages: Vec<u64> = (0..7)
        .map(|_| put(&mut s, "bandage", json!(kit), "main"))
        .collect();
    // Within reach (2 m from the standing eye), around the feet.
    for at in [
        [-0.3, 0.0],
        [0.3, 0.0],
        [0.0, -0.3],
        [0.0, 0.3],
        [-0.5, 0.3],
        [0.5, -0.3],
    ] {
        run(
            &mut s,
            "prefab.spawn",
            json!({"prefab": "radio", "at": at, "name": "Radio"}),
        );
    }
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1, "hash": false}));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine"}),
    );
    (s, marine, vest, pack, kit, canteen, bandages)
}

/// The item `id` in a pane's tree: the slot it is in, and the item.
fn item_in(pane: &Value, id: u64) -> Option<(usize, &Value)> {
    pane["slots"]
        .as_array()?
        .iter()
        .enumerate()
        .find_map(|(i, slot)| {
            slot["items"]
                .as_array()?
                .iter()
                .find(|item| item["id"] == json!(id))
                .map(|item| (i, item))
        })
}

/// The ids of the rows a pane lists, in order: slots and their items.
fn rows(pane: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for slot in pane["slots"].as_array().unwrap() {
        out.push(format!("slot {}", slot["slot"].as_str().unwrap()));
        for item in slot["items"].as_array().unwrap() {
            out.push(format!("item {}", item["id"]));
        }
    }
    out
}

#[test]
fn a_kit_in_a_pack_starts_folded_one_row_and_a_press_unfolds_it() {
    let (mut s, marine, vest, pack, kit, canteen, bandages) = kit_screen();
    let state = run(&mut s, "ui.state", json!({}));
    let own = &state["panes"]["own"];
    // The vest is folded too (the engine's default): its row counts what it holds, and its
    // slots are not listed. The pack starts unfolded: its slot and items are rows.
    let (_, v) = item_in(own, vest).unwrap();
    assert_eq!(
        (v["folded"].clone(), v["holds"].clone()),
        (json!(true), json!(1))
    );
    let (_, p) = item_in(own, pack).unwrap();
    assert_eq!(
        (p["folded"].clone(), p["holds"].clone()),
        (json!(false), json!(2))
    );
    let (_, k) = item_in(own, kit).unwrap();
    assert_eq!(
        (k["folded"].clone(), k["holds"].clone()),
        (json!(true), json!(7))
    );
    // A plain item has nothing to fold.
    let (_, c) = item_in(own, canteen).unwrap();
    assert_eq!(
        (c["folded"].clone(), c["holds"].clone()),
        (Value::Null, Value::Null)
    );
    // No slot of the kit and of the vest is listed; the seven bandages are not on the screen.
    assert_eq!(
        rows(own),
        [
            "slot armour",
            &format!("item {vest}"),
            "slot back",
            &format!("item {pack}"),
            "slot main",
            &format!("item {canteen}"),
            &format!("item {kit}"),
            "slot hands",
        ],
        "{own}"
    );
    assert_eq!(state["folded"], json!([vest, kit]), "{}", state["folded"]);
    assert_eq!(
        state["panes"]["other"]["ground"].as_array().unwrap().len(),
        6
    );
    let journal = s.journal().unwrap().entries.len();
    let hash = run(&mut s, "sim.state", json!({"hash": true}))["hash"].clone();

    // A press unfolds the kit in place: its slot and the seven items are rows under it.
    let acted = run(&mut s, "ui.act", json!({"op": "fold", "item": kit}));
    assert_eq!(acted["sent"], json!([]), "{acted}");
    assert_eq!(acted["folded"], json!([vest]), "{acted}");
    let state = run(&mut s, "ui.state", json!({}));
    let own = &state["panes"]["own"];
    let (at, k) = item_in(own, kit).unwrap();
    assert_eq!(k["folded"], json!(false), "{k}");
    assert_eq!(k["holds"], json!(7), "the count stays: {k}");
    let slots = own["slots"].as_array().unwrap();
    assert_eq!(
        slots[at]["slot"],
        json!("main"),
        "the pack's slot holds the kit"
    );
    assert_eq!(slots[at + 1]["container"], json!(kit));
    assert_eq!(slots[at + 1]["slot"], json!("main"));
    assert_eq!(slots[at + 1]["depth"], json!(2));
    assert_eq!(slots[at + 1]["of"], json!("Kit A"));
    let shown: Vec<u64> = slots[at + 1]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_u64().unwrap())
        .collect();
    assert_eq!(shown, bandages);
    // The window's state: the world, the journal and the hash are untouched.
    assert_eq!(s.journal().unwrap().entries.len(), journal);
    assert_eq!(
        run(&mut s, "sim.state", json!({"hash": true}))["hash"],
        hash
    );
    // An item inside is on the screen now: dragging it to the hands plans its move.
    let sent = s
        .ui_apply(&ScreenOp::Move {
            item: bandages[0],
            to: gamecraft_project::inventory_ui::SlotTarget {
                container: marine,
                slot: "hands".into(),
            },
        })
        .unwrap();
    assert_eq!(sent[0]["command"], json!("inventory.move"), "{sent:?}");
    assert_eq!(sent[0]["ok"], json!(true), "{sent:?}");

    // The press again folds it; what it holds leaves the screen with its rows.
    let acted = run(&mut s, "ui.act", json!({"op": "fold", "item": "Kit A"}));
    assert_eq!(acted["folded"], json!([vest, kit]), "by name: {acted}");
    let state = run(&mut s, "ui.state", json!({}));
    assert!(item_in(&state["panes"]["own"], bandages[0]).is_none());
    // What is not on the screen cannot be taken through it: the error names `item`.
    let e = s
        .run("ui.act", &json!({"op": "take", "item": bandages[1]}))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("`item`") && e.contains("not on the screen"),
        "{e}"
    );

    // The fold stands over ticks, and is forgotten when the screen closes: a new screen
    // starts from how each item starts.
    run(&mut s, "sim.step", json!({"ticks": 30, "hash": false}));
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["folded"],
        json!([vest, kit])
    );
    run(&mut s, "ui.act", json!({"op": "fold", "item": vest}));
    assert_eq!(run(&mut s, "ui.state", json!({}))["folded"], json!([kit]));
    run(&mut s, "ui.close", json!({}));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Marine"}),
    );
    let state = run(&mut s, "ui.state", json!({}));
    assert_eq!(state["folded"], json!([vest, kit]), "{}", state["folded"]);
}

#[test]
fn a_fold_names_the_field_of_what_is_wrong() {
    let (mut s, _marine, _vest, _pack, kit, canteen, bandages) = kit_screen();
    let journal = s.journal().unwrap().entries.len();
    let err = |s: &mut Session, params: Value| {
        s.run("ui.act", &params)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| panic!("{params} went through"))
    };
    let e = err(&mut s, json!({"op": "fold"}));
    assert!(e.contains("`item`"), "{e}");
    let e = err(&mut s, json!({"op": "fold", "item": "nobody"}));
    assert!(e.contains("`item`"), "{e}");
    let e = err(&mut s, json!({"op": "fold", "item": canteen}));
    assert!(e.contains("`item`") && e.contains("nothing to fold"), "{e}");
    // An item inside the folded kit is not on the screen.
    let e = err(&mut s, json!({"op": "fold", "item": bandages[0]}));
    assert!(
        e.contains("`item`") && e.contains("not on the screen"),
        "{e}"
    );
    let e = err(&mut s, json!({"op": "fold", "item": "Marine"}));
    assert!(
        e.contains("`item`") && e.contains("not on the screen"),
        "{e}"
    );
    // The journal holds nothing of a refused fold.
    assert_eq!(s.journal().unwrap().entries.len(), journal);
    // Through the engine's own door too.
    let e = s.ui_apply(&ScreenOp::Fold { item: canteen }).unwrap_err();
    assert!(e.contains("`item`"), "{e}");
    // A closed screen refuses.
    run(&mut s, "ui.close", json!({}));
    let e = err(&mut s, json!({"op": "fold", "item": kit}));
    assert!(e.contains("no screen is open"), "{e}");
}

#[test]
fn a_container_that_is_gone_is_forgotten_and_its_items_start_as_their_kind_does() {
    let (mut s, _marine, vest, _pack, kit, _canteen, _bandages) = kit_screen();
    run(&mut s, "ui.act", json!({"op": "fold", "item": kit}));
    assert_eq!(
        s.ui_folded(),
        vec![vest],
        "the kit is unfolded, the vest still folded"
    );
    // The kit leaves the world with what it held.
    run(&mut s, "inventory.remove", json!({"item": kit}));
    assert_eq!(s.ui_folded(), vec![vest]);
    assert_eq!(run(&mut s, "ui.state", json!({}))["folded"], json!([vest]));
    // A kit spawned in its place starts folded, as its kind does.
    let again = run(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "kit_a", "into": {"container": "Pack A", "slot": "main"}}),
    )["id"]
        .as_u64()
        .unwrap();
    let state = run(&mut s, "ui.state", json!({}));
    let (_, k) = item_in(&state["panes"]["own"], again).unwrap();
    assert_eq!(
        (k["folded"].clone(), k["holds"].clone()),
        (json!(true), json!(0))
    );
    // A container whose slots are all hidden (a weapon's well) has nothing to fold.
    run(
        &mut s,
        "prefab.add",
        json!({"id": "rifle", "name": "Rifle", "components": [
            {"type": "item", "mass_kg": 3.1, "volume_l": 4.5, "tags": ["weapon.long"]},
            {"type": "container", "slots": [{"name": "well", "hidden": true, "max_count": 1}]}]}),
    );
    let rifle = run(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "rifle", "into": {"container": "Marine", "slot": "hands"}}),
    )["id"]
        .as_u64()
        .unwrap();
    let state = run(&mut s, "ui.state", json!({}));
    let (_, r) = item_in(&state["panes"]["own"], rifle).unwrap();
    assert_eq!(r["folded"], Value::Null, "{r}");
    let e = s
        .run("ui.act", &json!({"op": "fold", "item": rifle}))
        .err()
        .map(|e| e.to_string())
        .unwrap_or_else(|| panic!("a weapon folds"));
    assert!(e.contains("nothing to fold"), "{e}");
}
