//! Vegetation hides (`docs/design/ballistics.md`, *Perception*): a line of sight says what
//! the leaves along it leave visible, `gm.sight` says it of every character it sees and
//! whether a shot shows the looker, `gm.overview` says who a shot shows, and the species say
//! how thick their leaves are. The same numbers while editing as while playing.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_math::Portable;
use gamecraft_world::World;
use serde_json::{Value, json};

/// A shrub of the library 2.5 m wide and tall (a dogwood of several stems): 4 per metre.
const BUSH: &str = "cornus-alba";

/// A flat field by day, 256 m square.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
    ok(
        &mut s,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut s,
        "environment.set",
        &json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: &Value) -> Value {
    s.run(c, p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn id_of(s: &mut Session, name: &str, at: [f64; 2], components: Value) -> u64 {
    ok(
        s,
        "entity.add",
        &json!({"name": name, "at": at, "components": components}),
    )["id"]
        .as_u64()
        .unwrap()
}

fn add_bush(s: &mut Session, at: [f64; 2]) -> u64 {
    id_of(s, "Bush", at, json!([{"type": "plant", "species": BUSH}]))
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"))
}

/// A blue character with a rifle half a metre inside the bush at the origin, and a red guard
/// `guard_x` metres east of it facing west, looking with the default range of 300 m.
fn hide_and_seek(guard_x: f64) -> (Session, u64, u64) {
    let mut s = field();
    add_bush(&mut s, [0.0, 0.0]);
    let hider = id_of(
        &mut s,
        "Hider",
        [0.75, 0.0],
        json!([
            {"type": "character"},
            {"type": "launcher"},
            {"type": "tags", "tags": ["team:blue"]}
        ]),
    );
    let guard = ok(
        &mut s,
        "entity.add",
        &json!({"name": "Guard", "at": [guard_x, 0.0], "rotation_y_deg": 90, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5},
            {"type": "tags", "tags": ["team:red"]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    (s, hider, guard)
}

/// The visibility left on a line at height `y` from the east into the shrub (an ellipsoid
/// 2.5 m wide and tall, its centre 1.25 m up, 4 per metre) to a character 0.5 m inside its
/// edge at x = 0.75: the closed form.
fn left_at(y: f64) -> f64 {
    left_at_density(y, 4.0)
}

/// [`left_at`] for leaves of `density` per metre: the plant's own, or its species' thinned by
/// the season.
fn left_at_density(y: f64, density: f64) -> f64 {
    let across = ((y - 1.25) / 1.25) * ((y - 1.25) / 1.25);
    let edge = 1.25 * (1.0 - across).sqrt();
    (-(density * (edge - 0.75))).pexp()
}

/// The yew: an evergreen conifer of the library, 10 m tall and 8 m wide.
const YEW: &str = "taxus-baccata";

/// The characters `gm.sight` lists, as the array it answers.
fn seen(s: &mut Session, from: &str) -> Vec<Value> {
    ok(s, "gm.sight", &json!({"from": from}))["characters"]
        .as_array()
        .cloned()
        .unwrap()
}

/// A character of a `gm.overview` answer, by id.
fn character(overview: &Value, id: u64) -> Value {
    overview["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .cloned()
        .unwrap_or_else(|| panic!("no character {id} in {overview}"))
}

/// The one character `gm.sight` lists, or none: `(id, visibility)`.
fn the_seen(s: &mut Session, from: &str) -> Option<(u64, f64)> {
    let seen = seen(s, from);
    if seen.is_empty() {
        return None;
    }
    assert_eq!(seen.len(), 1, "{seen:?}");
    let first = &seen[0];
    Some((first["id"].as_u64().unwrap(), num(&first["visibility"])))
}

#[test]
fn a_line_of_sight_says_what_the_leaves_leave() {
    let mut s = field();
    // Half a metre of leaves on the way in: exp(-4 * 0.5) of the range is left.
    let half = (-2.0f64).pexp();
    assert!((half - 0.1353).abs() < 1e-4, "{half}");
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [-10.0, 1.25, 0.0], "to": [10.0, 1.25, 0.0]}),
    );
    assert_eq!(r["clear"], json!(true), "{r}");
    assert_eq!(r["visibility"], json!(1.0), "{r}");
    add_bush(&mut s, [0.0, 0.0]);
    // Through the middle of the 2.5 m shrub: 2.5 m of leaves.
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [-10.0, 1.25, 0.0], "to": [10.0, 1.25, 0.0]}),
    );
    assert_eq!(
        r["clear"],
        json!(true),
        "a plant blocks only with plants: true: {r}"
    );
    assert!(
        (num(&r["visibility"]) - (-10.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    // With plants: true the shrub's cylinder blocks the line; the visibility is the same.
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [-10.0, 1.25, 0.0], "to": [10.0, 1.25, 0.0], "plants": true}),
    );
    assert_eq!(r["clear"], json!(false), "{r}");
    assert_eq!(
        r["blocked_by"]["plant"]["cylinder"],
        json!("bounding cylinder"),
        "{r}"
    );
    assert!(
        (num(&r["visibility"]) - (-10.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    // From inside the shrub the first metre is free: a quarter metre of leaves is counted.
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [0.0, 1.25, 0.0], "to": [10.0, 1.25, 0.0]}),
    );
    assert!(
        (num(&r["visibility"]) - (-1.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    // Above the shrub, and from a point to itself: nothing in the way.
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [-10.0, 4.0, 0.0], "to": [10.0, 4.0, 0.0]}),
    );
    assert_eq!(r["visibility"], json!(1.0), "{r}");
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [0.0, 1.25, 0.0], "to": [0.0, 1.25, 0.0]}),
    );
    assert_eq!(
        r,
        json!({"clear": true, "distance_m": 0.0, "visibility": 1.0, "under_water_m": 0.0, "water": []})
    );
    // The same while playing.
    ok(&mut s, "sim.start", &json!({}));
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [-10.0, 1.25, 0.0], "to": [10.0, 1.25, 0.0]}),
    );
    assert!(
        (num(&r["visibility"]) - (-10.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
}

#[test]
fn sight_says_how_visible_a_character_is_and_hides_it_in_a_bush() {
    // 80 m away: the guard does not see the character in the bush.
    let (mut s, _, guard) = hide_and_seek(80.0);
    ok(&mut s, "sim.start", &json!({}));
    assert!(
        seen(&mut s, "Guard").is_empty(),
        "{:?}",
        seen(&mut s, "Guard")
    );
    let o = ok(&mut s, "gm.overview", &json!({}));
    assert_eq!(character(&o, guard)["revealed"], json!(false), "{o}");
    assert_eq!(character(&o, guard)["state"], json!("guard"), "{o}");
    // 30 m away: within what the bush leaves (300 m times exp(-2), 40.6 m), seen.
    let (mut s, hider, _) = hide_and_seek(30.0);
    ok(&mut s, "sim.start", &json!({}));
    let left = (left_at(1.65).max(left_at(1.17)) * 10_000.0).round() / 10_000.0;
    let (id, visibility) = the_seen(&mut s, "Guard").unwrap();
    assert_eq!(id, hider);
    assert!(visibility == left, "{visibility} vs {left}");
    let distance = num(&seen(&mut s, "Guard")[0]["distance_m"]);
    assert!((distance - 29.25).abs() < 0.01, "{distance}");
    // The same while editing.
    let (mut s, _, _) = hide_and_seek(30.0);
    let (_, visibility) = the_seen(&mut s, "Guard").unwrap();
    assert!(visibility == left, "{visibility} vs {left}");
    let (mut s, _, _) = hide_and_seek(80.0);
    assert!(seen(&mut s, "Guard").is_empty());
}

/// A plant with a density of its own, and a crown out of leaf (`docs/design/ballistics.md`,
/// *Cover in vegetation*): `query.line_of_sight` gives the closed form with the plant's
/// density; the world's `leaf_fraction` thins what drops its leaves to a tenth and leaves an
/// evergreen alone; the same while editing as while playing; a character in the bare bush is
/// seen, and engaged, from where it was hidden. Bad values are refused, naming the field.
#[test]
fn a_plant_with_a_density_of_its_own_and_a_crown_out_of_leaf() {
    let mut s = field();
    add_bush(&mut s, [0.0, 0.0]);
    ok(
        &mut s,
        "entity.add",
        &json!({"name": "Sparse", "at": [40.0, 0.0], "components": [
            {"type": "plant", "species": BUSH, "leaf_density_per_m": 1.0}]}),
    );
    ok(
        &mut s,
        "entity.add",
        &json!({"name": "Yew", "at": [80.0, 0.0], "components": [
            {"type": "plant", "species": YEW}]}),
    );
    // What the library says of the yew: evergreen, its crown above its trunk.
    let list = ok(&mut s, "species.list", &json!({"filter": "taxus-baccata"}));
    let yew = &list["species"][0];
    assert_eq!(yew["evergreen"], json!(true), "{yew}");
    assert_eq!(yew["deciduous"], json!(false), "{yew}");
    let base = num(&yew["crown_base_m"]);
    let mid = base + (num(&yew["mature_height_m"]) - base) / 2.0;
    // The visibility left on a line 20 m long through the middle of the plant at `x`.
    let through = |s: &mut Session, x: f64, y: f64| {
        num(&ok(
            s,
            "query.line_of_sight",
            &json!({"from": [x - 10.0, y, 0.0], "to": [x + 10.0, y, 0.0]}),
        )["visibility"])
    };
    // The world says nothing about the season: the numbers as they always were.
    assert!((through(&mut s, 0.0, 1.25) - (-10.0f64).pexp()).abs() < 1e-12);
    assert!((through(&mut s, 40.0, 1.25) - (-2.5f64).pexp()).abs() < 1e-12);
    assert!(
        (through(&mut s, 80.0, mid) - (-12.0f64).pexp()).abs() < 1e-9,
        "the yew: 8 m at 1.5 per metre"
    );
    // The leaves fall: a deciduous crown keeps a tenth (the species' and the plant's own
    // density alike), the evergreen keeps its leaves.
    ok(&mut s, "environment.set", &json!({"leaf_fraction": 0.0}));
    assert_eq!(
        ok(&mut s, "world.inspect", &json!({}))["environment"]["leaf_fraction"],
        json!(0.0)
    );
    assert!((through(&mut s, 0.0, 1.25) - (-1.0f64).pexp()).abs() < 1e-12);
    assert!((through(&mut s, 40.0, 1.25) - (-0.25f64).pexp()).abs() < 1e-12);
    assert!((through(&mut s, 80.0, mid) - (-12.0f64).pexp()).abs() < 1e-9);
    // Half: a tenth and half of the rest.
    ok(&mut s, "environment.set", &json!({"leaf_fraction": 0.5}));
    assert!((through(&mut s, 0.0, 1.25) - (-5.5f64).pexp()).abs() < 1e-12);
    // null: in full leaf again.
    ok(&mut s, "environment.set", &json!({"leaf_fraction": null}));
    assert!((through(&mut s, 0.0, 1.25) - (-10.0f64).pexp()).abs() < 1e-12);
    // Out of range or not a number: refused, naming the parameter, nothing changes.
    for (bad, needles) in [
        (json!(1.5), &["environment.leaf_fraction", "0 to 1"][..]),
        (json!(-0.1), &["environment.leaf_fraction"][..]),
        (json!("bare"), &["leaf_fraction"][..]),
    ] {
        let before = s.document().to_json().unwrap();
        refuse(
            &mut s,
            "environment.set",
            json!({"leaf_fraction": bad}),
            needles,
        );
        assert_eq!(s.document().to_json().unwrap(), before);
    }
    // A plant's own density: 0 to 100 per metre, by name.
    for (bad, needles) in [
        (json!(-1.0), &["leaf_density_per_m", "0 to 100"][..]),
        (json!(100.5), &["leaf_density_per_m", "100"][..]),
    ] {
        refuse(
            &mut s,
            "entity.add",
            json!({"name": "Bad", "at": [0.0, 40.0], "components": [
                {"type": "plant", "species": BUSH, "leaf_density_per_m": bad}]}),
            needles,
        );
    }
    assert!(s.current_world().find("Bad").is_err());
    // While playing: the season is the running world's at once.
    ok(&mut s, "sim.start", &json!({}));
    assert!((through(&mut s, 0.0, 1.25) - (-10.0f64).pexp()).abs() < 1e-12);
    ok(&mut s, "environment.set", &json!({"leaf_fraction": 0.0}));
    assert_eq!(s.current_world().environment.leaf_fraction, Some(0.0));
    assert!((through(&mut s, 0.0, 1.25) - (-1.0f64).pexp()).abs() < 1e-12);
    // A character half a metre inside the dogwood: hidden from a guard 80 m away while the
    // bush is in leaf, seen (with the closed form) and engaged once the leaves are gone.
    let (mut s, hider, guard) = hide_and_seek(80.0);
    ok(&mut s, "sim.start", &json!({}));
    assert!(seen(&mut s, "Guard").is_empty());
    ok(&mut s, "sim.step", &json!({"ticks": 120}));
    let state =
        |s: &mut Session| character(&ok(s, "gm.overview", &json!({})), guard)["state"].clone();
    assert_eq!(state(&mut s), json!("guard"));
    ok(&mut s, "environment.set", &json!({"leaf_fraction": 0.0}));
    let left = left_at_density(1.65, 0.4).max(left_at_density(1.17, 0.4));
    let (id, visibility) = the_seen(&mut s, "Guard").unwrap();
    assert_eq!(id, hider);
    assert!((visibility - left).abs() < 1e-3, "{visibility} vs {left}");
    ok(&mut s, "sim.step", &json!({"ticks": 60}));
    assert_eq!(state(&mut s), json!("engage"), "seen through the bare bush");
    // The leaves back: hidden again.
    ok(&mut s, "environment.set", &json!({"leaf_fraction": null}));
    assert!(seen(&mut s, "Guard").is_empty());
}

#[test]
fn a_shot_shows_the_shooter_to_the_guard_for_two_seconds() {
    let (mut s, hider, guard) = hide_and_seek(80.0);
    ok(&mut s, "sim.start", &json!({}));
    assert!(seen(&mut s, "Guard").is_empty());
    ok(&mut s, "sim.fire", &json!({"entity": hider, "yaw_deg": 90}));
    let (id, _) = the_seen(&mut s, "Guard").expect("the flash shows the shooter");
    assert_eq!(id, hider);
    let o = ok(&mut s, "gm.overview", &json!({}));
    let shown = o["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(hider))
        .unwrap();
    assert_eq!(shown["revealed"], json!(true), "{o}");
    assert_eq!(shown["state"], Value::Null, "no behaviour: {o}");
    ok(&mut s, "sim.step", &json!({"seconds": 1.9}));
    assert!(
        the_seen(&mut s, "Guard").is_some(),
        "still within two seconds"
    );
    ok(&mut s, "sim.step", &json!({"seconds": 0.2}));
    assert!(
        the_seen(&mut s, "Guard").is_none(),
        "the flash is gone: hidden behind the leaves again"
    );
    let o = ok(&mut s, "gm.overview", &json!({}));
    let shown = o["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(hider))
        .unwrap();
    assert_eq!(shown["revealed"], json!(false), "{o}");
    let sight = ok(&mut s, "gm.sight", &json!({"from": guard}));
    assert_eq!(
        sight["revealed"],
        json!(false),
        "the guard fired nothing: {sight}"
    );
    // A guard that fires is shown too: it has no launcher, so the shot is refused.
    refuse(
        &mut s,
        "sim.fire",
        json!({"entity": guard, "yaw_deg": 90}),
        &["launcher"],
    );
}

#[test]
fn the_species_say_where_their_leaves_begin_and_how_thick_they_are() {
    let mut s = Session::new(World::new("Empty", 1));
    let r = ok(
        &mut s,
        "species.list",
        &json!({"filter": BUSH, "category": "shrub"}),
    );
    let dogwood = &r["species"][0];
    assert_eq!(dogwood["id"], json!(BUSH), "{r}");
    assert_eq!(dogwood["crown_base_m"], json!(0.0), "{r}");
    assert_eq!(dogwood["leaf_density_per_m"], json!(4.0), "{r}");
    let r = ok(&mut s, "species.list", &json!({"filter": "quercus-robur"}));
    let oak = &r["species"][0];
    assert!((num(&oak["crown_base_m"]) - 3.08).abs() < 1e-3, "{r}");
    assert_eq!(oak["leaf_density_per_m"], json!(0.8), "{r}");
    let r = ok(&mut s, "species.list", &json!({"category": "hedge"}));
    assert!(
        r["species"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["leaf_density_per_m"] == json!(6.0)),
        "{r}"
    );
    let r = ok(&mut s, "species.list", &json!({"category": "grass"}));
    assert!(
        r["species"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["leaf_density_per_m"] == json!(2.0) && num(&s["crown_base_m"]) == 0.0),
        "{r}"
    );
}

#[test]
fn a_behaviour_stands_while_its_enemy_is_in_a_bush_and_engages_when_it_steps_out() {
    let (mut s, hider, guard) = hide_and_seek(80.0);
    ok(&mut s, "sim.start", &json!({}));
    ok(&mut s, "sim.step", &json!({"ticks": 120}));
    let o = ok(&mut s, "gm.overview", &json!({}));
    let state = |o: &Value| {
        o["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == json!(guard))
            .unwrap()["state"]
            .clone()
    };
    assert_eq!(state(&o), json!("guard"), "{o}");
    // Out of the bush, beside it (not behind it, seen from the guard): it engages within
    // its reaction time.
    ok(
        &mut s,
        "entity.set",
        &json!({"id": hider, "position": [0.0, 0.0, 3.5]}),
    );
    ok(&mut s, "sim.step", &json!({"ticks": 60}));
    let o = ok(&mut s, "gm.overview", &json!({}));
    assert_eq!(state(&o), json!("engage"), "{o}");
}
