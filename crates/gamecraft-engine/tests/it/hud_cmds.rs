//! The HUD's commands and bindings: `hud.list`, `hud.set`, `hud.state`, `hud.check`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

/// A flat range: a shooter with a six round magazine at the origin facing north, and a crate
/// with a prompt one metre in front of it.
fn range() -> Session {
    let mut s = Session::new(World::new("Range", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Shooter", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100},
            {"type": "launcher", "dispersion_mrad": 0, "rate_s": 0.2, "magazine": 6}]}),
    );
    run(
        "entity.add",
        json!({"name": "Crate", "at": [0, -1], "components": [
            {"type": "interactable", "prompt": "Search"}]}),
    );
    s
}

fn widgets(s: &mut Session, profile: &str) -> Vec<Value> {
    widgets_of(s, "Shooter", profile)
}

/// The widgets `hud.state` shows for character `for` in `profile`.
fn widgets_of(s: &mut Session, for_: &str, profile: &str) -> Vec<Value> {
    let r = s
        .run("hud.state", &json!({"for": for_, "profile": profile}))
        .unwrap();
    r["widgets"].as_array().unwrap().clone()
}

/// The widget of `kind` bound to `bind` (the first).
fn widget(list: &[Value], kind: &str, bind: &str) -> Value {
    list.iter()
        .find(|w| w["kind"] == kind && w["bind"] == bind)
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} bound to {bind} in {list:?}"))
}

fn profile(id: &str) -> Arc<Profile> {
    let text = json!({"gamecraft_hud": 1, "id": id, "widgets": [
        {"kind": "text", "bind": "stance", "format": "{upper}"}]})
    .to_string();
    Arc::new(Profile::parse(&text, "x.json").unwrap())
}

#[test]
fn list_always_has_the_builtin_profile_and_says_what_is_in_use() {
    let mut s = range();
    let r = s.run("hud.list", &json!({})).unwrap();
    assert_eq!(r["current"], "builtin");
    assert_eq!(r["profiles"][0]["id"], "builtin");
    assert!(r["profiles"][0]["pack"].is_null());
    assert_eq!(r["allowed"], json!(["builtin"]));
}

#[test]
fn bindings_read_the_character_in_the_document_and_in_play() {
    let mut s = range();
    // Not played: the document's magazine, no interactable, no memory.
    let list = widgets(&mut s, "builtin");
    let rounds = widget(&list, "text", "weapon.magazine.share");
    assert_eq!(rounds["value"], json!(1.0));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let list = widgets(&mut s, "builtin");
    assert_eq!(
        widget(&list, "text", "weapon.magazine.share")["drawn"],
        json!(false),
        "no shot lately: the magazine is not shown"
    );
    s.run("sim.input", &json!({"entity": "Shooter", "fire": true}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    s.run("sim.input", &json!({"entity": "Shooter", "fire": false}))
        .unwrap();
    let list = widgets(&mut s, "builtin");
    let share = widget(&list, "text", "weapon.magazine.share");
    assert_eq!(
        share["drawn"],
        json!(true),
        "a shot lately shows the magazine"
    );
    assert!(share["value"].as_f64().unwrap() < 1.0, "{share}");
    // The checked magazine is remembered for three seconds, outside the hash.
    s.run("sim.step", &json!({"ticks": 400})).unwrap();
    let hash = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    s.run("hud.check", &json!({"entity": "Shooter"})).unwrap();
    let again = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    assert_eq!(hash, again, "hud.check does not touch the state hash");
    assert_eq!(
        widget(&widgets(&mut s, "builtin"), "text", "weapon.magazine.share")["drawn"],
        json!(true)
    );
    s.run("sim.step", &json!({"ticks": 400})).unwrap();
    assert_eq!(
        widget(&widgets(&mut s, "builtin"), "text", "weapon.magazine.share")["drawn"],
        json!(false),
        "the memory fades"
    );
}

/// The built-in profile's magazine by feel says `MAGAZINE FULL` only of a full magazine
/// (2026-12-08): a shot leaves the magazine a round short, and the corner of the HUD says
/// `MAGAZINE NEARLY FULL`. Until then its top band held every share from 0.75 up, so the first
/// shots of a full magazine read `MAGAZINE FULL`, in the window and in a picture taken after
/// `sim.fire` (found by the effects work, PR #9). The words follow the share, which is the
/// truth an agent reads (`value`), and a refilled magazine is full again.
#[test]
fn the_builtin_magazine_by_feel_says_full_only_of_a_full_magazine() {
    let mut s = range();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    // A check of the magazine before any shot: full, and shown for it.
    s.run("hud.check", &json!({"entity": "Shooter"})).unwrap();
    let share = widget(&widgets(&mut s, "builtin"), "text", "weapon.magazine.share");
    assert_eq!(share["drawn"], json!(true), "{share}");
    assert_eq!(share["value"], json!(1.0), "{share}");
    assert_eq!(share["text_key"], json!("hud.magazine.full"), "{share}");
    assert_eq!(share["text"], json!("MAGAZINE FULL"), "{share}");
    // Shot by shot, six rounds: the words follow the share, and one round short is not full.
    for (left, key, text) in [
        (5, "hud.magazine.nearly_full", "MAGAZINE NEARLY FULL"),
        (4, "hud.magazine.about_half", "MAGAZINE ABOUT HALF"),
        (3, "hud.magazine.about_half", "MAGAZINE ABOUT HALF"),
        (2, "hud.magazine.low", "MAGAZINE LOW"),
        (1, "hud.magazine.low", "MAGAZINE LOW"),
    ] {
        let shot = s.run("sim.fire", &json!({"entity": "Shooter"})).unwrap();
        assert_eq!(shot["magazine"]["left"], json!(left), "{shot}");
        // The launcher is ready again (0.2 s); the shot is still recent (3 s).
        s.run("sim.step", &json!({"ticks": 13})).unwrap();
        let list = widgets(&mut s, "builtin");
        let share = widget(&list, "text", "weapon.magazine.share");
        assert_eq!(
            share["value"],
            json!(f64::from(left) / 6.0),
            "{left} left: {share}"
        );
        assert_eq!(share["drawn"], json!(true), "{left} left: {share}");
        assert_eq!(share["text_key"], json!(key), "{left} left: {share}");
        assert_eq!(share["text"], json!(text), "{left} left: {share}");
        assert_ne!(
            share["text"],
            json!("MAGAZINE FULL"),
            "{left} of 6 is not full: {share}"
        );
    }
    // The last round: the magazine empties, its reload begins at once and is shown; nothing
    // is said by feel over it.
    let last = s.run("sim.fire", &json!({"entity": "Shooter"})).unwrap();
    assert_eq!(last["magazine"]["left"], json!(0), "{last}");
    assert_eq!(last["magazine"]["reloading"], json!(true), "{last}");
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let list = widgets(&mut s, "builtin");
    assert_eq!(
        widget(&list, "text", "weapon.magazine.share")["drawn"],
        json!(false),
        "{list:?}"
    );
    let reloading = widget(&list, "text", "weapon.reloading");
    assert_eq!(reloading["drawn"], json!(true), "{reloading}");
    assert_eq!(reloading["text"], json!("RELOADING"), "{reloading}");
    // The reload done (2.5 s), while the shot is still recent (3 s): full again, in truth.
    s.run("sim.step", &json!({"ticks": 160})).unwrap();
    let list = widgets(&mut s, "builtin");
    let share = widget(&list, "text", "weapon.magazine.share");
    assert_eq!(share["value"], json!(1.0), "{share}");
    assert_eq!(share["drawn"], json!(true), "{share}");
    assert_eq!(share["text_key"], json!("hud.magazine.full"), "{share}");
    assert_eq!(share["text"], json!("MAGAZINE FULL"), "{share}");
}

/// A profile with one prompt widget bound to `interact.prompt`, set as the one in use.
fn prompt_profile(s: &mut Session) {
    let sample = Profile::parse(
        &json!({"gamecraft_hud": 1, "id": "p", "widgets": [
            {"kind": "prompt", "bind": "interact.prompt", "key_action": "interact"}]})
        .to_string(),
        "p.json",
    )
    .unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(sample),
            pack: Some("t".into()),
        }],
        default: Some("p".into()),
    });
}

/// What stands in front of the shooter of a fresh range: a body (`[x, z]` in metres from it)
/// that is down and lootable, with the prompt of an explicit `interactable` too when
/// `explicit`, and an item on the ground (`[x, z]`), both with a prompt profile in use.
fn loot_range(body: Option<([f64; 2], bool)>, item: Option<[f64; 2]>) -> Session {
    let mut s = Session::new(World::new("Loot", 3));
    fn run(s: &mut Session, c: &str, p: Value) -> Value {
        s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
    }
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Shooter", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100}]}),
    );
    if let Some((at, explicit)) = body {
        let mut components = vec![
            json!({"type": "character"}),
            json!({"type": "health", "max": 100, "current": 0}),
            json!({"type": "container", "loot_prompt": "Search",
                   "slots": [{"name": "pocket"}]}),
        ];
        if explicit {
            components.push(json!({"type": "interactable", "prompt": "Open"}));
        }
        run(
            &mut s,
            "entity.add",
            json!({"name": "Body", "at": at, "components": components}),
        );
    }
    if let Some(at) = item {
        run(
            &mut s,
            "entity.add",
            json!({"name": "Radio", "at": at, "components": [
                {"type": "item", "mass_kg": 1.0, "volume_l": 1.0, "tags": [],
                 "pickup_prompt": "Take"}]}),
        );
    }
    prompt_profile(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    s
}

/// The id of the entity named `name`, and the target of the `interact` event of one press.
fn id_of(s: &mut Session, name: &str) -> u64 {
    s.run("entity.get", &json!({"id": name})).unwrap()["id"]
        .as_u64()
        .unwrap()
}

fn interact_target(s: &mut Session) -> u64 {
    s.run("sim.input", &json!({"entity": "Shooter", "interact": true}))
        .unwrap();
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Shooter", "interact": false}),
    )
    .unwrap();
    let events = step["events"].as_array().unwrap();
    let event = events
        .iter()
        .find(|e| e["event"] == "interact")
        .unwrap_or_else(|| panic!("no interact event in {step}"));
    event["target"].as_u64().unwrap()
}

#[test]
fn the_prompt_of_a_down_lootable_body_and_of_an_item_on_the_ground_is_bound() {
    // A body 1.2 m ahead, down: its container's loot prompt, and `interact` acts on it.
    let mut s = loot_range(Some(([0.0, -1.2], false)), None);
    let now = widgets(&mut s, "p");
    assert_eq!(now[0]["value"], json!("Search"), "{now:?}");
    assert_eq!(now[0]["text"], json!("Search"));
    assert_eq!(now[0]["drawn"], json!(true));
    assert_eq!(interact_target(&mut s), id_of(&mut s, "Body"));
    // An item on the ground within reach: its pickup prompt.
    let mut s = loot_range(None, Some([0.4, -0.9]));
    let now = widgets(&mut s, "p");
    assert_eq!(now[0]["value"], json!("Take"), "{now:?}");
    assert_eq!(interact_target(&mut s), id_of(&mut s, "Radio"));
    // Both in reach: whichever `interact` acts on, the prompt is that one's.
    let mut s = loot_range(Some(([0.0, -1.2], false)), Some([0.4, -0.9]));
    let (body, radio) = (id_of(&mut s, "Body"), id_of(&mut s, "Radio"));
    let target = interact_target(&mut s);
    let now = widgets(&mut s, "p");
    let expected = match target {
        t if t == body => "Search",
        t if t == radio => "Take",
        t => panic!("{t} is neither the body nor the radio"),
    };
    assert_eq!(now[0]["value"], json!(expected), "{now:?}");
    // An explicit `interactable` wins, as before (a body that is one by the component alone is
    // reached by its feet, so it stands closer).
    let mut s = loot_range(Some(([0.0, -0.8], true)), None);
    let now = widgets(&mut s, "p");
    assert_eq!(now[0]["value"], json!("Open"), "{now:?}");
    assert_eq!(interact_target(&mut s), id_of(&mut s, "Body"));
}

#[test]
fn the_prompt_is_null_out_of_reach_and_for_what_cannot_be_taken_from_now() {
    // Out of reach.
    let mut s = loot_range(Some(([0.0, -5.0], false)), Some([0.0, -5.0]));
    let now = widgets(&mut s, "p");
    assert!(
        now[0]["value"].is_null() && now[0]["drawn"] == json!(false),
        "{now:?}"
    );
    // At rest (nothing is played) the binding reads null, as before.
    let mut s = loot_range(Some(([0.0, -1.2], false)), None);
    s.run("sim.stop", &json!({})).unwrap();
    let now = widgets(&mut s, "p");
    assert!(
        now[0]["value"].is_null() && now[0]["drawn"] == json!(false),
        "{now:?}"
    );
}

#[test]
fn the_interact_prompt_reads_the_interactable_in_reach_and_null_without_one() {
    let mut s = range();
    let sample = Profile::parse(
        &json!({"gamecraft_hud": 1, "id": "p", "widgets": [
            {"kind": "prompt", "bind": "interact.prompt", "key_action": "interact"}]})
        .to_string(),
        "p.json",
    )
    .unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(sample),
            pack: Some("t".into()),
        }],
        default: Some("p".into()),
    });
    assert_eq!(s.run("hud.list", &json!({})).unwrap()["current"], "p");
    let before = widgets(&mut s, "p");
    assert!(before[0]["value"].is_null() && before[0]["drawn"] == json!(false));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let now = widgets(&mut s, "p");
    assert_eq!(now[0]["value"], "Search", "{now:?}");
    assert_eq!(now[0]["text"], "Search");
    assert_eq!(now[0]["drawn"], json!(true));
}

/// The `examples/` folder of the repository.
fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("the workspace root above the crate")
        .join("examples")
}

/// An example profile of `hud-demo`, by file name under `hud/`.
fn example_profile(file: &str) -> Arc<Profile> {
    let path = examples().join("hud-demo").join("hud").join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Arc::new(Profile::parse(&text, file).unwrap())
}

/// A rifleman with a fed rifle in its hands: a 30-round magazine in the well when `loaded`.
/// The rifle's own launcher keeps the default `magazine` (10), as a fed launcher must.
fn fed_rifleman(loaded: bool) -> Session {
    let mut w = World::new("Well", 3);
    w.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.set_ammo_catalog(vec![
        serde_json::from_value(json!({
            "id": "ball_w", "name": "Ball W", "calibre": "standard", "muzzle_velocity_mps": 800.0,
            "mass_kg": 0.01, "ballistic_coefficient": 200.0
        }))
        .unwrap(),
    ]);
    let mut s = Session::new(w);
    fn run(s: &mut Session, c: &str, p: Value) -> Value {
        s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
    }
    for p in [
        json!({"id": "mag_w_30", "name": "Magazine W", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.25, "tags": ["magazine", "mag.w"]},
            {"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball_w", "n": 30}]}]}),
        json!({"id": "rifle_w", "name": "Rifle W", "components": [
            {"type": "item", "mass_kg": 3.7, "volume_l": 4.5, "tags": ["weapon", "weapon.long"]},
            {"type": "launcher", "muzzle_velocity_mps": 800.0, "dispersion_mrad": 0,
             "rate_s": 0.1, "reload_s": 1.0, "ballistic_coefficient": 200.0,
             "fire_modes": ["auto"]},
            {"type": "container", "slots": [
                {"name": "well", "accepts": {"all": ["mag.w"]}, "max_count": 1, "hidden": true}]}]}),
    ] {
        run(&mut s, "prefab.add", p);
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "health", "max": 100, "current": 100},
            {"type": "container", "held": "primary", "slots": [
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1}]}]}),
    );
    let rifle = run(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "rifle_w", "into": {"container": "Rifleman", "slot": "primary"}}),
    )["id"]
        .as_u64()
        .unwrap();
    if loaded {
        run(
            &mut s,
            "inventory.spawn",
            json!({"prefab": "mag_w_30", "into": {"container": rifle, "slot": "well"}}),
        );
    }
    s
}

/// Fires until `count` shots left the rifleman's well.
fn fire_shots(s: &mut Session, count: usize) {
    let step = |s: &mut Session| s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("sim.input", &json!({"entity": "Rifleman", "fire": true}))
        .unwrap();
    let mut fired = 0;
    for _ in 0..600 {
        let answer = step(s);
        fired += answer["shots"]
            .as_array()
            .map(|shots| {
                shots
                    .iter()
                    .filter(|s| {
                        s["shot"]
                            .as_array()
                            .is_some_and(|c| c.iter().any(|x| x == "fire"))
                    })
                    .count()
            })
            .unwrap_or(0);
        if fired >= count {
            break;
        }
    }
    s.run("sim.input", &json!({"entity": "Rifleman", "fire": false}))
        .unwrap();
    assert_eq!(fired, count, "the rifle fires {count} shots");
}

#[test]
fn the_magazine_bindings_of_a_fed_weapon_read_the_magazine_in_its_well() {
    let catalog = HudCatalog {
        profiles: vec![
            HudEntry {
                profile: example_profile("assisted.json"),
                pack: Some("hud-demo".into()),
            },
            HudEntry {
                profile: example_profile("sparse.json"),
                pack: Some("hud-demo".into()),
            },
        ],
        default: Some("assisted".into()),
    };
    let mut s = fed_rifleman(true);
    s.set_hud_catalog(catalog.clone());
    // At rest the document's magazine: 30 of its own 30, not the launcher's default 10.
    let list = widgets_of(&mut s, "Rifleman", "assisted");
    let rounds = widget(&list, "text", "weapon.magazine.rounds");
    let capacity = widget(&list, "text", "weapon.magazine.capacity");
    assert_eq!(
        (rounds["value"].clone(), rounds["text"].clone()),
        (json!(30), json!("30"))
    );
    assert_eq!(
        (capacity["value"].clone(), capacity["text"].clone()),
        (json!(30), json!("/ 30"))
    );
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let list = widgets_of(&mut s, "Rifleman", "assisted");
    assert_eq!(
        widget(&list, "text", "weapon.magazine.rounds")["value"],
        json!(30)
    );
    assert_eq!(
        widget(&list, "text", "weapon.magazine.capacity")["value"],
        json!(30)
    );
    // 21 shots: 9 of the magazine's 30, three tenths, the example profile's word for it.
    fire_shots(&mut s, 21);
    let list = widgets_of(&mut s, "Rifleman", "assisted");
    let rounds = widget(&list, "text", "weapon.magazine.rounds");
    let capacity = widget(&list, "text", "weapon.magazine.capacity");
    assert_eq!(
        (rounds["value"].clone(), rounds["text"].clone()),
        (json!(9), json!("9"))
    );
    assert_eq!(
        (capacity["value"].clone(), capacity["text"].clone()),
        (json!(30), json!("/ 30"))
    );
    let share = widget(
        &widgets_of(&mut s, "Rifleman", "sparse"),
        "text",
        "weapon.magazine.share",
    );
    assert_eq!(share["value"], json!(0.3), "{share}");
    assert_eq!(share["text"], json!("LOW"), "{share}");
    assert_eq!(
        share["drawn"],
        json!(true),
        "a shot lately shows the magazine"
    );
    // An empty well: the capacity of nothing is null, and there is no share.
    let mut empty = fed_rifleman(false);
    empty.set_hud_catalog(catalog);
    empty.run("sim.start", &json!({})).unwrap();
    empty.run("sim.step", &json!({"ticks": 1})).unwrap();
    let list = widgets_of(&mut empty, "Rifleman", "assisted");
    assert_eq!(
        widget(&list, "text", "weapon.magazine.rounds")["value"],
        json!(0)
    );
    let capacity = widget(&list, "text", "weapon.magazine.capacity");
    assert!(
        capacity["value"].is_null() && capacity["drawn"] == json!(false),
        "{capacity}"
    );
    let share = widget(
        &widgets_of(&mut empty, "Rifleman", "sparse"),
        "text",
        "weapon.magazine.share",
    );
    assert!(
        share["value"].is_null() && share["drawn"] == json!(false),
        "{share}"
    );
}

#[test]
fn hud_set_chooses_and_refuses_what_the_world_does_not_allow() {
    let mut s = range();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![
            HudEntry {
                profile: profile("one"),
                pack: Some("t".into()),
            },
            HudEntry {
                profile: profile("two"),
                pack: Some("t".into()),
            },
        ],
        default: Some("one".into()),
    });
    let hash = s.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(
        s.run("hud.set", &json!({"profile": "two"})).unwrap()["current"],
        "two"
    );
    assert_eq!(s.run("hud.list", &json!({})).unwrap()["current"], "two");
    assert_eq!(
        hash,
        s.run("world.inspect", &json!({"entities": false})).unwrap()
    );
    s.run("view.set", &json!({"hud_profiles": ["one"]}))
        .unwrap();
    let list = s.run("hud.list", &json!({})).unwrap();
    assert_eq!(list["allowed"], json!(["one"]));
    assert_eq!(
        list["current"], "one",
        "the choice is no longer allowed: the default is"
    );
    refuse(
        &mut s,
        "hud.set",
        json!({"profile": "two"}),
        &["two", "allowed", "one"],
    );
    refuse(
        &mut s,
        "hud.set",
        json!({"profile": "nope"}),
        &["profile", "one", "two", "builtin"],
    );
    s.run("view.set", &json!({"hud_profiles": []})).unwrap();
    assert_eq!(
        s.run("hud.list", &json!({})).unwrap()["allowed"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = range();
    refuse(&mut s, "hud.set", json!({}), &["profile"]);
    let e = s
        .run("hud.state", &json!({"view": "sideways"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("view"), "{e}");
    let e = s
        .run("hud.state", &json!({"profile": "nope"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("profile") && e.contains("builtin"), "{e}");
    refuse(&mut s, "hud.check", json!({}), &["simulation"]);
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "hud.check",
        json!({"entity": "Crate"}),
        &["entity", "character"],
    );
}

/// A profile whose widgets read the world's variables: a text and a bar of two number
/// variables, a text of a variable that does not exist and one of a variable that is a text;
/// its format names a variable too.
fn var_profile(s: &mut Session) {
    let text = json!({"gamecraft_hud": 1, "id": "vars", "widgets": [
        {"kind": "text", "bind": "var.balls_left", "format": "{} left, {var.share}"},
        {"kind": "bar", "bind": "var.share", "range": [0, 1], "length": 0.2},
        {"kind": "text", "bind": "var.nothing", "format": "{}"},
        {"kind": "text", "bind": "var.word", "format": "{}"}]})
    .to_string();
    let profile = Profile::parse(&text, "vars.json").unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(profile),
            pack: Some("t".into()),
        }],
        default: Some("vars".into()),
    });
}

/// `var.<name>` reads the variable `<name>` of the world, of any kind: the running world's
/// while it plays, the document's otherwise; a variable that is not there reads null and its
/// widget is not drawn.
#[test]
fn a_var_binding_reads_a_variable_of_the_world() {
    let mut s = range();
    for (name, value) in [
        ("balls_left", json!(3)),
        ("share", json!(0.5)),
        ("word", json!("hi")),
    ] {
        s.run("var.set", &json!({"name": name, "value": value}))
            .unwrap();
    }
    var_profile(&mut s);
    let list = widgets(&mut s, "vars");
    let balls = widget(&list, "text", "var.balls_left");
    assert_eq!(balls["value"], json!(3.0));
    assert_eq!(balls["text"], json!("3 left, 0.5"));
    assert_eq!(balls["drawn"], json!(true));
    assert_eq!(widget(&list, "bar", "var.share")["value"], json!(0.5));
    let nothing = widget(&list, "text", "var.nothing");
    assert_eq!(nothing["value"], Value::Null);
    assert_eq!(nothing["drawn"], json!(false));
    let word = widget(&list, "text", "var.word");
    assert_eq!(word["value"], json!("hi"), "a text variable reads as text");
    assert_eq!(word["text"], json!("hi"));
    assert_eq!(word["drawn"], json!(true));
    // While it plays the running world's variables are read, which a command changes.
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("var.set", &json!({"name": "balls_left", "add": -1}))
        .unwrap();
    let list = widgets(&mut s, "vars");
    assert_eq!(widget(&list, "text", "var.balls_left")["value"], json!(2.0));
    s.run("sim.stop", &json!({})).unwrap();
    assert_eq!(
        widget(&widgets(&mut s, "vars"), "text", "var.balls_left")["value"],
        json!(3.0),
        "not kept: the document's again"
    );
}

// ---- The HUD of a camera that follows a vehicle (2026-12-08) ----

/// The world of `common::vehicle_hud` (a car with a passenger's, a driver's and a bench seat,
/// and a drivetrain; `Scout` the player, `Driver` and `Passenger`) in a session of its own,
/// not playing.
fn car_world() -> Session {
    let mut s = Session::new(World::new("Cars", 7));
    for (command, params) in common::vehicle_hud::steps() {
        s.run(command, &params)
            .unwrap_or_else(|e| panic!("{command} {params}: {e}"));
    }
    s
}

/// Runs `command`, which must succeed.
fn car_run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// `hud.state` for the car, the entity a camera follows, in the built-in profile: whose HUD
/// it is, and its widgets.
fn car_hud(s: &mut Session) -> Value {
    car_hud_in(s, "builtin")
}

/// `hud.state` for the car in the profile `profile`.
fn car_hud_in(s: &mut Session, profile: &str) -> Value {
    car_run(s, "hud.state", json!({"for": "Car", "profile": profile}))
}

/// A profile of two texts, bound to the dashboard's speed in m/s and the engine's turns: the
/// built-in profile draws the speed in km/h and the gear only.
fn readings_profile(s: &mut Session) {
    let text = json!({"gamecraft_hud": 1, "id": "readings", "widgets": [
        {"kind": "text", "bind": "vehicle.speed_mps", "format": "{}"},
        {"kind": "text", "bind": "vehicle.engine_rpm", "format": "{0}"}]})
    .to_string();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(Profile::parse(&text, "readings.json").unwrap()),
            pack: None,
        }],
        default: None,
    });
}

/// What the widget bound to `bind` reads in a `hud.state` answer; null without such a widget.
fn bound(hud: &Value, bind: &str) -> Value {
    hud["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .map(|w| w["value"].clone())
        .unwrap_or(Value::Null)
}

/// Whether the widget bound to `bind` is drawn, and its words.
fn drawn_words(hud: &Value, bind: &str) -> Option<(bool, Option<String>)> {
    hud["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .map(|w| {
            (
                w["drawn"] == json!(true),
                w["text"].as_str().map(str::to_owned),
            )
        })
}

/// Seats `who` in the car's seat `seat`.
fn sit(s: &mut Session, who: &str, seat: &str) {
    car_run(
        s,
        "vehicle.enter",
        json!({"entity": who, "vehicle": "Car", "seat": seat}),
    );
}

/// How fast the car goes along its facing, m/s, as `vehicle.inspect` reads it.
fn car_speed(s: &mut Session) -> f64 {
    car_run(s, "vehicle.inspect", json!({"entity": "Car"}))["speed_mps"]
        .as_f64()
        .unwrap()
}

/// The HUD of a camera that follows a vehicle is the character's seated in it that the view
/// belongs to: the player's character when it sits in the vehicle, even on the bench behind
/// the driver, else the driver's. Its bindings are that character's: the car's dashboard (the
/// speed and the gear as `vehicle.inspect` reads the car, in words) and its own magazine.
#[test]
fn a_vehicle_s_hud_is_the_player_s_seated_in_it_and_else_the_driver_s() {
    let mut s = car_world();
    let (scout, driver) = (id_of(&mut s, "Scout"), id_of(&mut s, "Driver"));
    // A document: nobody sits, so the car's HUD is the player's, on foot: no dashboard.
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(scout));
    assert_eq!(drawn_words(&hud, "vehicle.speed_kmh"), Some((false, None)));
    assert_eq!(bound(&hud, "vehicle.gear"), Value::Null);
    car_run(&mut s, "sim.start", json!({}));
    // The player on the bench, behind a driver at the wheel: the player's, not the driver's
    // (the driver's seat comes before the bench in seat order).
    sit(&mut s, "Scout", "bench");
    sit(&mut s, "Driver", "driver");
    car_run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0, "steer": 0.0, "brake": 0.0}),
    );
    car_run(&mut s, "sim.step", json!({"ticks": 120}));
    let car = car_run(&mut s, "vehicle.inspect", json!({"entity": "Car"}));
    let speed = car["speed_mps"].as_f64().unwrap();
    assert!(speed > 1.0, "the car gathers way: {car}");
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(scout));
    assert_eq!(bound(&hud, "weapon.magazine.rounds"), json!(6));
    assert_eq!(bound(&hud, "vehicle.speed_kmh"), json!(speed * 3.6));
    assert_eq!(bound(&hud, "vehicle.gear"), car["drivetrain"]["gear"]);
    assert_eq!(
        drawn_words(&hud, "vehicle.speed_kmh"),
        Some((true, Some(format!("{:.0} km/h", speed * 3.6))))
    );
    let gear = car["drivetrain"]["gear"].as_i64().unwrap();
    assert_eq!(
        drawn_words(&hud, "vehicle.gear"),
        Some((true, Some(format!("Gear {gear}"))))
    );
    // The widgets are the player's own, as `hud.state` gives them for the player by name.
    let own = car_run(
        &mut s,
        "hud.state",
        json!({"for": "Scout", "profile": "builtin"}),
    );
    assert_eq!(own["widgets"], hud["widgets"]);
    // The other two bindings of the dashboard, read by a profile of its own: the speed in m/s
    // and the engine's turns, as `vehicle.inspect` reads the car.
    readings_profile(&mut s);
    let hud = car_hud_in(&mut s, "readings");
    assert_eq!(hud["for"], json!(scout));
    assert_eq!(bound(&hud, "vehicle.speed_mps"), json!(car_speed(&mut s)));
    let car = car_run(&mut s, "vehicle.inspect", json!({"entity": "Car"}));
    assert_eq!(
        bound(&hud, "vehicle.engine_rpm"),
        car["drivetrain"]["engine_rpm"]
    );
    // The player gets out and stands beside the car: the driver is at the wheel, and the car's
    // HUD is the driver's, with the dashboard of the car as it goes now.
    car_run(&mut s, "vehicle.exit", json!({"entity": "Scout"}));
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(driver));
    assert_eq!(bound(&hud, "weapon.magazine.rounds"), json!(12));
    assert_eq!(
        bound(&hud, "vehicle.speed_kmh"),
        json!(car_speed(&mut s) * 3.6)
    );
    let own = car_run(
        &mut s,
        "hud.state",
        json!({"for": "Driver", "profile": "builtin"}),
    );
    assert_eq!(own["widgets"], hud["widgets"]);
}

/// With the player elsewhere the car's HUD is the driver's, and with the driver's seat free
/// that of the first occupied seat in seat order; a car at rest reads 0 km/h and the
/// automatic's first gear, in words.
#[test]
fn a_vehicle_s_hud_is_the_driver_s_and_else_the_first_occupied_seat_s() {
    let mut s = car_world();
    let (scout, driver, passenger) = (
        id_of(&mut s, "Scout"),
        id_of(&mut s, "Driver"),
        id_of(&mut s, "Passenger"),
    );
    car_run(&mut s, "sim.start", json!({}));
    // Nobody in the car: the player's, on foot, without the dashboard, and no error.
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(scout));
    assert_eq!(drawn_words(&hud, "vehicle.speed_kmh"), Some((false, None)));
    // The driver's seat is free and the passenger sits: the passenger's, the first occupied
    // seat in seat order.
    sit(&mut s, "Passenger", "passenger");
    car_run(&mut s, "sim.step", json!({"ticks": 120}));
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(passenger));
    assert_eq!(bound(&hud, "weapon.magazine.rounds"), json!(3));
    assert_eq!(
        bound(&hud, "vehicle.speed_kmh"),
        json!(car_speed(&mut s) * 3.6)
    );
    assert_eq!(bound(&hud, "vehicle.gear"), json!(1));
    assert_eq!(
        drawn_words(&hud, "vehicle.speed_kmh"),
        Some((true, Some(format!("{:.0} km/h", car_speed(&mut s) * 3.6))))
    );
    assert_eq!(
        drawn_words(&hud, "vehicle.gear"),
        Some((true, Some("Gear 1".to_owned())))
    );
    // A driver sits: the driver's, though the passenger's seat comes first in seat order.
    sit(&mut s, "Driver", "driver");
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(driver));
    assert_eq!(bound(&hud, "weapon.magazine.rounds"), json!(12));
    // The driver takes the passenger's seat and the passenger the bench: with nobody in the
    // driver's seat, the first occupied seat in seat order is the passenger's, so the driver's.
    car_run(&mut s, "vehicle.exit", json!({"entity": "Driver"}));
    car_run(&mut s, "vehicle.exit", json!({"entity": "Passenger"}));
    sit(&mut s, "Passenger", "bench");
    sit(&mut s, "Driver", "passenger");
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(driver));
    assert_eq!(bound(&hud, "weapon.magazine.rounds"), json!(12));
}

/// What cannot be, handled: a character removed from the world while seated, the seats taken
/// away under whoever sat in them, and the last character gone. The HUD of a camera that
/// follows the car is worked out without a panic: the player's while there is one, nobody's
/// after, and no dashboard in either case.
#[test]
fn a_vehicle_s_hud_survives_a_gone_occupant_an_empty_seat_list_and_no_character_left() {
    let mut s = car_world();
    let (driver, passenger) = (id_of(&mut s, "Driver"), id_of(&mut s, "Passenger"));
    car_run(&mut s, "sim.start", json!({}));
    sit(&mut s, "Driver", "driver");
    sit(&mut s, "Scout", "bench");
    // The player is removed while seated: the first character left is the driver, who sits in
    // the car, so the car's HUD is the driver's.
    car_run(&mut s, "entity.remove", json!({"id": "Scout"}));
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(driver));
    assert_eq!(bound(&hud, "weapon.magazine.rounds"), json!(12));
    // The driver too: the player's character is now the passenger, on foot.
    car_run(&mut s, "entity.remove", json!({"id": "Driver"}));
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(passenger));
    assert_eq!(drawn_words(&hud, "vehicle.speed_kmh"), Some((false, None)));
    // The seats are taken away under whoever sits in them: nobody sits, whatever the list was.
    sit(&mut s, "Passenger", "passenger");
    assert_eq!(car_hud(&mut s)["for"], json!(passenger));
    car_run(&mut s, "vehicle.set", json!({"entity": "Car", "seats": []}));
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], json!(passenger));
    assert_eq!(drawn_words(&hud, "vehicle.speed_kmh"), Some((false, None)));
    // The last character goes: nobody's HUD, every widget at rest, and no error.
    car_run(&mut s, "entity.remove", json!({"id": "Passenger"}));
    let hud = car_hud(&mut s);
    assert_eq!(hud["for"], Value::Null);
    assert_eq!(bound(&hud, "weapon.magazine.rounds"), Value::Null);
    assert_eq!(bound(&hud, "vehicle.gear"), Value::Null);
    assert!(
        hud["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["drawn"] == json!(false)),
        "{hud}"
    );
}

/// What the HUD shows is asked at every frame, and so are the actions its prompts name: no
/// profile's text is read for either, the built-in profile's neither.
#[test]
fn a_frame_of_the_hud_reads_no_profile_text() {
    let mut s = range();
    s.run("sim.start", &json!({})).unwrap();
    let view = gamecraft_project::hud::ViewKind::First;
    let first = s.hud_shown(None, None, view).unwrap();
    let before = gamecraft_project::hud::profiles_parsed();
    for _ in 0..10 {
        // The actions the prompts name, asked for as a host does at every frame.
        let _ = s.hud_key_actions();
        let again = s.hud_shown(None, None, view).unwrap();
        assert_eq!(again.shown, first.shown);
        assert_eq!(again.profile, first.profile);
    }
    assert_eq!(
        gamecraft_project::hud::profiles_parsed() - before,
        0,
        "ten frames of the HUD read profile texts"
    );
}
