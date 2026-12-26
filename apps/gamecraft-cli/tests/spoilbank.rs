//! Spoilbank, the quarry and building site of `examples/spoilbank`, through the built binary:
//! the world is what its `build.json` builds, its `playthrough.json` (the start menu's Play
//! seats the player in the excavator; job 1 is taken, the excavator digs the stockpile into
//! the dumper, the player walks to the dumper, drives it up out of the pit and tips its load
//! at the crusher, and job 1 is paid; the shop refuses the better dumper for a lack of money;
//! job 3's loads fill the hollow; the dozer pushes the building pad level) ends on a pinned
//! state hash that a second run repeats, the project folder plays to the same hash, the HUD
//! shows the money, the job, the bucket's and the body's loads and the keys of the machine,
//! the paid card opens by itself and the job board says the first job is done, the better
//! dumper stays locked until it is bought, a job put back on the board keeps what was done,
//! and a save by slot loads back to its tick and hash.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The example's directory, which is its project.
fn game() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join("spoilbank")
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// Runs the binary and parses its one JSON answer; it must exit with code 0.
fn json_of(args: &[&str]) -> Value {
    let ran = run(args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{args:?}: not JSON: {e}"))
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn steps() -> Vec<(String, Value)> {
    serde_json::from_str(&std::fs::read_to_string(game().join("playthrough.json")).unwrap())
        .unwrap()
}

/// The ticks the playthrough steps in all: what `play --ticks` is given, so the state is the
/// script's end and nothing is played past it.
fn end_ticks() -> u64 {
    steps()
        .iter()
        .filter(|(command, _)| command == "sim.step")
        .map(|(_, params)| params["ticks"].as_u64().unwrap())
        .sum()
}

fn status(state: &Value, id: &str) -> String {
    state["objectives"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap_or_else(|| panic!("no objective {id}: {state}"))["status"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The state hash at the end of the playthrough: all three jobs won (1200, 1800 and 900) and
/// the player in the dozer. A change means the simulation, the rules' scripts or the world of
/// the example changed. (2026-12-25, from `ee415bbf3af81517`: the boxes the tracks are drawn as
/// are longer and wider, so no wheel stands out of their ends. They are not solid: every body,
/// load, job and tick ends as before, only the document's part of the hash moved.)
/// Re-pinned 2026-12-25, from `0a013876637d67be`: its trees are of sixteen seeds a species
/// (`entity.scatter`'s `variants`), and a plant's seed is hashed; the run is the same to the bit
/// but for the seeds.
const SPOILBANK_HASH: &str = "8deba81ae9fbf76e";

fn played(world: &str) -> Value {
    json_of(&[
        "play",
        world,
        "--script",
        &text(&game().join("playthrough.json")),
        "--ticks",
        &end_ticks().to_string(),
    ])
}

fn assert_site_done(state: &Value) {
    assert_eq!(state["tick"], end_ticks(), "{state}");
    assert_eq!(status(state, "haul"), "done", "{state}");
    assert_eq!(status(state, "level"), "done", "{state}");
    assert_eq!(status(state, "fill"), "done", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(state["problems"], json!([]), "{state}");
    assert_eq!(state["hash"], SPOILBANK_HASH, "golden hash changed");
}

#[test]
fn spoilbank_world_is_what_its_build_script_builds() {
    let dir = game();
    let temp = Temp::new("spoilbank-build");
    let built = temp.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        r#"{"name": "Spoilbank", "seed": 21}"#,
        "--script",
        &text(&dir.join("build.json")),
        "--out",
        &text(&built),
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let fresh = run(&["info", &text(&built)]);
    let committed = run(&["info", &text(&dir.join("world.gamecraft"))]);
    assert_eq!(fresh.code, 0, "{}", fresh.err);
    assert_eq!(committed.code, 0, "{}", committed.err);
    assert!(
        fresh.out == committed.out,
        "spoilbank: world.gamecraft is not what build.json builds; rebuild it with \
         tools/make_project.sh (the README says how)"
    );
}

#[test]
fn spoilbank_is_won_by_the_playthrough_and_replays_to_the_same_hash() {
    let first = played(&text(&game().join("world.gamecraft")));
    assert_site_done(&first);
    let second = played(&text(&game().join("world.gamecraft")));
    assert_eq!(first["hash"], second["hash"]);
}

/// The project folder is the same world as the file: it plays to the same hash.
#[test]
fn spoilbank_as_a_project_plays_to_the_same_hash() {
    let state = played(&text(&game()));
    assert_site_done(&state);
}

/// The playthrough over the control channel, from a server with the project open, from the
/// first step on, played a stretch at a time: `until` plays up to and including the first
/// `sim.step` after which a test of the world's variables holds, and a later call goes on
/// from there.
struct Play {
    steps: Vec<(String, Value)>,
    at: usize,
}

impl Play {
    fn new() -> Self {
        Play {
            steps: steps(),
            at: 0,
        }
    }

    fn until(&mut self, s: &mut Server, what: &str, test: impl Fn(&Value) -> bool) -> Value {
        while self.at < self.steps.len() {
            let (command, params) = (&self.steps[self.at].0, self.steps[self.at].1.clone());
            let stepped = command == "sim.step";
            s.ok(command, params);
            self.at += 1;
            if stepped {
                let vars = s.ok("scenario.inspect", json!({}))["vars"].clone();
                if test(&vars) {
                    return vars;
                }
            }
        }
        panic!("the playthrough ended before {what}");
    }
}

fn num(vars: &Value, name: &str) -> f64 {
    vars[name]
        .as_f64()
        .unwrap_or_else(|| panic!("{name} is not a number: {vars}"))
}

/// The variables of the world after the whole playthrough.
fn vars_after_playthrough(s: &mut Server) -> Value {
    s.ok("sim.start", json!({}));
    for (command, params) in steps() {
        s.ok(&command, params);
    }
    let state = s.ok("sim.state", json!({}));
    assert_eq!(state["hash"], SPOILBANK_HASH, "{state}");
    s.ok("world.inspect", json!({"entities": false}))["vars"].clone()
}

/// A server with the project copied into a folder it may write into (pictures, saves).
fn open_project(tag: &str) -> (Temp, Server) {
    let dir = Temp::new(tag);
    let root = dir.0.display().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    copy_tree(&game(), &dir.path("spoilbank"));
    let opened = s.ok("project.open", json!({"path": "spoilbank"}));
    assert_ne!(opened["ok"], json!(false), "{opened}");
    (dir, s)
}

/// The playthrough: job 1 hauled to the crusher, the shop refused with 1200, job 3's loads
/// tipped in the hollow, the pad levelled for job 2 and the site done. Then its done card's
/// way to a new site: from the start, the player in the excavator and nothing earned.
#[test]
fn spoilbank_playthrough_wins_every_job_and_a_new_site_starts_over() {
    let (_dir, mut s) = open_project("spoilbank-vars");
    let vars = vars_after_playthrough(&mut s);
    for (name, value) in [
        ("phase", json!(3.0)),
        ("job", json!(0.0)),
        ("cash", json!(3900.0)),
        ("job1_done", json!(1.0)),
        ("job2_done", json!(1.0)),
        ("job3_done", json!(1.0)),
        ("jobs_done", json!(3.0)),
        ("last_pay", json!(900.0)),
        ("shop_refused", json!(1.0)),
        ("owned_hd", json!(0.0)),
        ("machine", json!("Dozer")),
        ("kind", json!(3.0)),
        ("paid_job", json!("level")),
    ] {
        assert_eq!(vars[name], value, "{name}: {vars}");
    }
    // What the ground says lies at the crusher and in the hollow: the jobs' 6 and 20 m³.
    assert!(num(&vars, "hauled_m3") >= 6.0, "{vars}");
    assert!(num(&vars, "filled_m3") >= 20.0, "{vars}");
    assert_eq!(num(&vars, "level_ok"), 9.0, "{vars}");
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["menu"], "done", "{ui}");
    s.ok("ui.act", act_of(&ui, "again"));
    s.ok("sim.step", json!({"ticks": 60}));
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    for (name, value) in [
        ("phase", 1.0),
        ("jobs_done", 0.0),
        ("cash", 0.0),
        ("hauled_m3", 0.0),
    ] {
        assert_eq!(num(&vars, name), value, "{name}: {vars}");
    }
    assert_eq!(seated_in(&mut s), json!("Excavator"));
    assert!(s.finish(), "serve did not end well");
}

/// The value a profile's widget reads for a binding, and its text: a widget bound straight
/// to it (`vehicle.gear`), or a text whose format reads it (`sb.hud_prog1`, whose `n` is
/// `var.hauled_m3`): a formatted text has no binding of its own, only its key.
fn widget(state: &Value, bind: &str) -> (Value, String) {
    let widgets = state["widgets"].as_array().unwrap();
    let found = widgets
        .iter()
        .find(|w| w["bind"] == bind)
        .or_else(|| widgets.iter().find(|w| w["text_key"] == bind));
    let widget = found.unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"));
    (
        widget["value"].clone(),
        widget["text"].as_str().unwrap_or("").to_owned(),
    )
}

fn drawn(state: &Value, bind: &str) -> bool {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind || w["text_key"] == bind)
        .map(|w| w["drawn"].as_bool().unwrap())
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))
}

fn drawn_count(state: &Value) -> usize {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["drawn"] == true)
        .count()
}

/// What pressing the item `id` of a menu's view does, as `ui.act` takes it.
fn act_of(ui: &Value, id: &str) -> Value {
    for column in ui["columns"].as_array().unwrap() {
        for item in column.as_array().unwrap() {
            if item["id"] == id {
                return item["act"].clone();
            }
        }
    }
    for item in ui["foot"].as_array().unwrap() {
        if item["id"] == id {
            return item["act"].clone();
        }
    }
    panic!("no item {id} in the menu: {ui}");
}

fn ids_of(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect()
}

#[test]
fn spoilbank_hud_shows_the_money_the_job_the_load_and_the_paid_card() {
    let (_dir, mut s) = open_project("spoilbank-hud");
    // The start menu is open (`phase` is 0): nothing of the game is drawn over it.
    let before = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert_eq!(drawn_count(&before), 0, "{before}");
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["open"], json!(true), "{ui}");
    assert_eq!(ui["menu"], "start");
    assert_eq!(ui["title"], "Spoilbank");
    // At the foot, so that it is on the picture at every text size.
    assert_eq!(ids_of(&ui["foot"]), ["play", "settings", "quit"], "{ui}");

    // The start and the first job on hand: the money, the job and how far it is, and the
    // machine's readings, in English.
    s.ok("sim.start", json!({}));
    let mut play = Play::new();
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.step", json!({"ticks": 60}));
    s.ok("var.set", json!({"name": "pick", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    let playing = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert_eq!(
        widget(&playing, "sb.hud_cash"),
        (Value::Null, "€0".to_owned()),
        "{playing}"
    );
    assert_eq!(
        widget(&playing, "sb.hud_job1"),
        (Value::Null, "Job: haul gravel to the crusher".to_owned()),
        "{playing}"
    );
    assert_eq!(
        widget(&playing, "sb.hud_prog1").1,
        "0 of 6 m³ at the crusher",
        "{playing}"
    );
    // At rest, the excavator's speed is a rounding of zero: the HUD says so without a sign
    // (it read "-0 km/h" before the HUD dropped the sign of a zero).
    let (speed, speed_text) = widget(&playing, "vehicle.speed_kmh");
    assert!(speed.as_f64().unwrap().abs() < 0.5, "{playing}");
    assert_eq!(speed_text, "0 km/h", "{playing}");
    assert_eq!(
        widget(&playing, "sb.hud_bucket").1,
        "Bucket: 0% full (0 m³)",
        "{playing}"
    );
    assert_eq!(
        widget(&playing, "sb.hint1").1,
        "R / F boom  ·  T / G stick  ·  Y / H bucket  ·  Z / X swing",
        "{playing}"
    );
    assert!(
        !drawn(&playing, "sb.hud_load") && !drawn(&playing, "sb.hud_tip"),
        "a dumper's readings are not drawn in the excavator: {playing}"
    );

    // In Flemish Dutch the same readings.
    s.ok("ui.setting", json!({"lang": "nl-BE"}));
    let dutch = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert_eq!(
        widget(&dutch, "sb.hud_job1").1,
        "Klus: grind naar de breker rijden",
        "{dutch}"
    );
    assert_eq!(
        widget(&dutch, "sb.hud_prog1").1,
        "0 van 6 m³ bij de breker",
        "{dutch}"
    );
    assert_eq!(
        widget(&dutch, "sb.hud_bucket").1,
        "Graafbak: 0% vol (0 m³)",
        "{dutch}"
    );
    s.ok("ui.setting", json!({"lang": "en"}));

    // The first bucket dug: the bucket full on the HUD.
    let full = play.until(&mut s, "a full bucket", |v| v["load_m3"] == json!(1.3));
    let dug = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert_eq!(
        widget(&dug, "sb.hud_bucket").1,
        "Bucket: 100% full (1.3 m³)",
        "{dug} {full}"
    );
    // In the laden dumper: what its body holds, its tip, and its keys.
    let seated = play.until(&mut s, "the player in the dumper", |v| {
        v["kind"] == json!(2.0)
    });
    let laden = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert!(num(&seated, "load_m3") >= 6.0, "{seated}");
    assert_eq!(
        widget(&laden, "sb.hud_load").1,
        format!("In the body: {} m³", num(&seated, "load_m3")),
        "{laden}"
    );
    assert_eq!(widget(&laden, "sb.hud_tip").1, "Body tipped: 0°", "{laden}");
    assert_eq!(
        widget(&laden, "sb.hint2").1,
        "R / F tip the body  ·  Shift handbrake",
        "{laden}"
    );
    assert!(
        drawn(&laden, "vehicle.gear") && drawn(&laden, "vehicle.engine_rpm"),
        "{laden}"
    );
    // The load tipped at the crusher: the first job hauled.
    play.until(&mut s, "the first job paid", |v| {
        v["job1_done"] == json!(1.0)
    });
    // On to the third job: the paid card stood after the tip, the shop refused, and the
    // third job is on hand with its progress.
    play.until(&mut s, "job 3 taken", |v| v["job"] == json!(3.0));
    let end = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert_eq!(
        widget(&end, "sb.hud_cash"),
        (Value::Null, "€1200".to_owned()),
        "{end}"
    );
    assert_eq!(
        widget(&end, "sb.hud_job3").1,
        "Job: fill the hollow",
        "{end}"
    );
    assert_eq!(
        widget(&end, "sb.hud_prog3").1,
        "0 of 20 m³ in the hollow",
        "{end}"
    );
    assert!(s.finish(), "serve did not end well");
}

#[test]
fn spoilbank_paid_card_opens_by_itself_and_the_board_says_what_is_done() {
    let (_dir, mut s) = open_project("spoilbank-menus");
    s.ok("sim.start", json!({}));
    let mut play = Play::new();
    // Up to the tip at the crusher, and the six ticks the card needs to open.
    let paid = play.until(&mut s, "the first job paid", |v| v["phase"] == json!(2.0));
    assert!(num(&paid, "hauled_m3") >= 6.0, "{paid}");
    s.ok("sim.step", json!({"ticks": 6}));
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["open"], json!(true), "{ui}");
    assert_eq!(ui["menu"], "paid");
    assert_eq!(ui["card"], json!(true), "{ui}");
    assert_eq!(ui["tint"], json!([0.95, 0.75, 0.25, 1.0]), "{ui}");
    assert_eq!(ui["title"], "Job done");
    assert_eq!(ids_of(&ui["columns"][0]), ["line", "cash", "left"], "{ui}");
    let column = ui["columns"][0].as_array().unwrap();
    assert_eq!(column[0]["text"], "Paid: €1200", "{ui}");
    assert_eq!(column[1]["text"], "Cash: €1200", "{ui}");
    assert_eq!(column[2]["text"], "Jobs done on this site: 1 of 3.", "{ui}");
    assert_eq!(ids_of(&ui["foot"]), ["jobs", "work"], "{ui}");
    // Back to work with the card's own button: the machines, no menu.
    s.ok("ui.act", act_of(&ui, "work"));
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["open"], json!(false), "{ui}");
    // The job board by its key's variable: the first job done, the second and the third to
    // take, and the way to the shop.
    s.ok("var.set", json!({"name": "open_jobs", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["menu"], "jobs");
    assert_eq!(ui["title"], "Job board");
    assert_eq!(
        ids_of(&ui["columns"][0]),
        ["intro", "job1", "done1", "job2", "take2", "job3", "take3"],
        "{ui}"
    );
    assert_eq!(ids_of(&ui["foot"]), ["shop", "back"], "{ui}");
    let column = ui["columns"][0].as_array().unwrap();
    assert_eq!(column[2]["text"], "Done.", "{ui}");
    assert_eq!(column[3]["heading"], "The building pad, €900", "{ui}");
    assert_eq!(column[3]["text"], "Level it to within 12 cm.", "{ui}");
    // In Flemish Dutch too.
    s.ok("ui.setting", json!({"lang": "nl-BE"}));
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["title"], "Klussenbord");
    // The pack's own actions have their words in its languages too.
    let action = |id: &str| {
        let of = ui["actions"].as_array().unwrap();
        of.iter().find(|a| a["id"] == id).cloned().unwrap()
    };
    assert_eq!(action("jobs")["label"], "Het klussenbord");
    assert_eq!(action("jobs")["keys"][0], "J");
    assert_eq!(
        ui["columns"][0].as_array().unwrap()[2]["text"],
        "Klaar.",
        "{ui}"
    );
    s.ok("ui.setting", json!({"lang": "en"}));
    // The levelling job on hand: its line of progress on the board, and no button to take it
    // again but one to put it back.
    s.ok("var.set", json!({"name": "pick", "value": 2}));
    s.ok("var.set", json!({"name": "open_jobs", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(
        ids_of(&ui["columns"][0]),
        [
            "intro", "job1", "done1", "job2", "state2", "quit2", "job3", "take3"
        ],
        "{ui}"
    );
    assert_eq!(ids_of(&ui["foot"]), ["shop", "back"], "{ui}");
    let column = ui["columns"][0].as_array().unwrap();
    // The stakes whose ground is at the pad's height; three stand under heaps of spoil.
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    let level = num(&vars, "level_ok");
    assert_eq!(level, 6.0, "nobody touched the pad: {vars}");
    assert_eq!(
        column[4]["text"],
        format!("On hand: {level} of 9 stakes level."),
        "{ui}"
    );
    // The shop from the board by its own button, and the better dumper asked for by the
    // shop's: for its price, and with 1200 in hand not enough.
    s.ok("ui.act", act_of(&ui, "shop"));
    s.ok("sim.step", json!({"ticks": 6}));
    let shop = s.ok("ui.state", json!({}));
    assert_eq!(shop["menu"], "shop", "{shop}");
    s.ok("ui.act", act_of(&shop, "buy"));
    s.ok("sim.step", json!({"ticks": 6}));
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["menu"], "shop");
    assert_eq!(
        ids_of(&ui["columns"][0]),
        ["cash", "hd", "price", "buy", "refused", "jobs", "back"],
        "{ui}"
    );
    let column = ui["columns"][0].as_array().unwrap();
    assert_eq!(column[0]["text"], "Cash: €1200", "{ui}");
    assert_eq!(column[2]["text"], "Price: €2000", "{ui}");
    assert_eq!(
        column[4]["text"], "Not enough money yet: finish a job first.",
        "{ui}"
    );
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["owned_hd"], json!(0.0), "{vars}");
    assert_eq!(vars["cash"], json!(1200.0), "{vars}");
    assert!(s.finish(), "serve did not end well");
}

/// The name of the vehicle the player sits in, `null` on foot.
fn seated_in(s: &mut Server) -> Value {
    let seated = s.ok("entity.get", json!({"id": "Player"}))["seated"].clone();
    if seated.is_null() {
        return Value::Null;
    }
    let id = seated["vehicle"].clone();
    for name in ["Dumper", "Dumper HD", "Excavator", "Dozer"] {
        if s.ok("entity.get", json!({"id": name}))["id"] == id {
            return json!(name);
        }
    }
    panic!("the player sits in {seated}");
}

/// Puts the player on foot at a vehicle's middle, within its seats' reach, getting out of
/// the one it sits in first.
fn stand_beside(s: &mut Server, vehicle: &str) {
    if !s.ok("entity.get", json!({"id": "Player"}))["seated"].is_null() {
        s.ok("vehicle.exit", json!({"entity": "Player"}));
    }
    let at = s.ok("entity.get", json!({"id": vehicle}))["position"].clone();
    let beside = json!([
        at[0].as_f64().unwrap() + 0.3,
        at[1].as_f64().unwrap(),
        at[2].as_f64().unwrap() + 0.3
    ]);
    s.ok("entity.set", json!({"id": "Player", "position": beside}));
    s.ok("sim.step", json!({"ticks": 2}));
}

#[test]
fn spoilbank_the_better_dumper_stays_locked_until_it_is_bought() {
    let (_dir, mut s) = open_project("spoilbank-locked");
    s.ok("sim.start", json!({}));
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    assert_eq!(
        seated_in(&mut s),
        json!("Excavator"),
        "the start seats the player in the excavator"
    );
    // Into the better dumper without owning it: the rules put the player out at once and say
    // why; the player is on foot.
    stand_beside(&mut s, "Dumper HD");
    s.ok(
        "vehicle.enter",
        json!({"entity": "Player", "vehicle": "Dumper HD"}),
    );
    s.ok("sim.step", json!({"ticks": 6}));
    assert_eq!(
        seated_in(&mut s),
        json!(null),
        "put out of the locked dumper"
    );
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["machine"], json!(""), "{vars}");
    assert_eq!(vars["owned_hd"], json!(0.0), "{vars}");
    // Into the dumper: its machine, a body to read.
    stand_beside(&mut s, "Dumper");
    s.ok(
        "vehicle.enter",
        json!({"entity": "Player", "vehicle": "Dumper"}),
    );
    s.ok("sim.step", json!({"ticks": 6}));
    assert_eq!(seated_in(&mut s), json!("Dumper"));
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["machine"], json!("Dumper"), "{vars}");
    assert_eq!(vars["kind"], json!(2.0), "{vars}");
    // Bought with the money on hand: the HD is a machine like the others from then on.
    s.ok("var.set", json!({"name": "cash", "value": 2000}));
    s.ok("var.set", json!({"name": "buy", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["owned_hd"], json!(1.0), "{vars}");
    assert_eq!(vars["cash"], json!(0.0), "{vars}");
    assert_eq!(vars["buy"], json!(0.0), "the ask is spent: {vars}");
    stand_beside(&mut s, "Dumper HD");
    s.ok(
        "vehicle.enter",
        json!({"entity": "Player", "vehicle": "Dumper HD"}),
    );
    s.ok("sim.step", json!({"ticks": 6}));
    assert_eq!(seated_in(&mut s), json!("Dumper HD"));
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["machine"], json!("Dumper HD"), "{vars}");
    assert_eq!(vars["kind"], json!(2.0), "{vars}");
    assert!(s.finish(), "serve did not end well");
}

/// How far a vehicle moved between two readings of `entity.get`, metres, and how far it
/// turned about its up, degrees.
fn between(before: &Value, after: &Value) -> (f64, f64) {
    let at = |read: &Value, axis: usize| read["position"][axis].as_f64().unwrap();
    let (dx, dy, dz) = (
        at(after, 0) - at(before, 0),
        at(after, 1) - at(before, 1),
        at(after, 2) - at(before, 2),
    );
    let moved = (dx * dx + dy * dy + dz * dz).sqrt();
    let mut turned = (after["rotation_y_deg"].as_f64().unwrap()
        - before["rotation_y_deg"].as_f64().unwrap())
    .abs();
    if turned > 180.0 {
        turned = 360.0 - turned;
    }
    (moved, turned)
}

/// A server with Spoilbank started and its first phase on, once the excavator has a house
/// to swing. The world committed with the generators is still the loader game, without
/// the machines' arms (2026-12-21): then there is nothing to swing, and the tests that
/// need the house have nothing to show.
fn started_with_a_house_to_swing(tag: &str) -> Option<Server> {
    let (_dir, mut s) = open_project(tag);
    s.ok("sim.start", json!({}));
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    let shown = s.ok("vehicle.inspect", json!({"entity": "Excavator"}));
    let has_house = shown["actuators"]
        .as_array()
        .is_some_and(|actuators| actuators.iter().any(|a| a["kind"] == "revolute"));
    if has_house {
        Some(s)
    } else {
        assert!(s.finish(), "serve did not end well");
        None
    }
}

/// The player gets into the excavator and out again: it stands where it did, with nobody in
/// it. Where it stands, as `entity.get` shows it.
fn excavator_left_by_its_player(s: &mut Server) -> Value {
    stand_beside(s, "Excavator");
    s.ok(
        "vehicle.enter",
        json!({"entity": "Player", "vehicle": "Excavator"}),
    );
    s.ok("sim.step", json!({"ticks": 60}));
    s.ok("vehicle.exit", json!({"entity": "Player"}));
    s.ok("entity.get", json!({"id": "Excavator"}))
}

/// Swings the excavator's house to and fro with nobody in it, as a script or an agent may:
/// a third of a turn each way, twice, and home. How far the house got from home, degrees.
fn swings(s: &mut Server, house: &Value) -> f64 {
    let mut farthest = 0.0_f64;
    for target in [120.0, -120.0, 120.0, -120.0, 0.0] {
        s.ok(
            "sim.input",
            json!({"entity": "Excavator", "targets": {"Excavator house": target}}),
        );
        s.ok("sim.step", json!({"ticks": 300}));
        let shown = s.ok("vehicle.inspect", json!({"entity": "Excavator"}));
        let house = shown["actuators"]
            .as_array()
            .unwrap()
            .iter()
            .find(|actuator| actuator["entity"] == *house)
            .expect("the house's ring");
        farthest = farthest.max(house["position_deg"].as_f64().unwrap().abs());
    }
    farthest
}

/// The excavator the player got out of stays where it was left while its house swings: its
/// parking brake came on with the player getting out, and holds the undercarriage under the
/// swing's reaction, where before (2026-12-22) it turned under its own swings. Let go on
/// purpose, it is the swing's to turn.
#[test]
fn spoilbank_the_excavator_left_by_its_player_stays_put_under_its_own_swings() {
    let Some(mut s) = started_with_a_house_to_swing("spoilbank-parked") else {
        return;
    };
    let stood = excavator_left_by_its_player(&mut s);
    assert_eq!(
        s.ok("vehicle.inspect", json!({"entity": "Excavator"}))["parking_brake"],
        json!(true),
        "the player getting out put the parking brake on"
    );
    let house = s.ok("entity.get", json!({"id": "Excavator house"}))["id"].clone();
    let farthest = swings(&mut s, &house);
    assert!(
        farthest > 60.0,
        "the house swung {farthest} degrees from home"
    );
    let (moved, turned) = between(&stood, &s.ok("entity.get", json!({"id": "Excavator"})));
    eprintln!("parked excavator: moved {moved} m, turned {turned} degrees, house swung {farthest}");
    // The 20 t machine's arm (5.7 and 2.9 m, 2026-12-22) shoves it 4 cm over these swings
    // where the shorter arm moved it less than 2: the bound is 5 cm, the turn's stays.
    assert!(
        moved < 0.05 && turned < 0.2,
        "with its parking brake on the excavator moved {moved} m and turned {turned} degrees \
         under swings of {farthest} degrees"
    );
    let state = s.ok("sim.state", json!({"hash": false}));
    assert_eq!(state["problems"], json!([]), "{state}");
    assert!(s.finish(), "serve did not end well");
}

/// The same swings with the parking brake let go on purpose turn the excavator: the hold is
/// the brake's, not the ground's.
#[test]
fn spoilbank_the_excavator_turns_under_its_own_swings_once_its_parking_brake_is_let_go() {
    let Some(mut s) = started_with_a_house_to_swing("spoilbank-unparked") else {
        return;
    };
    let stood = excavator_left_by_its_player(&mut s);
    s.ok("vehicle.park", json!({"entity": "Excavator", "on": false}));
    let house = s.ok("entity.get", json!({"id": "Excavator house"}))["id"].clone();
    let farthest = swings(&mut s, &house);
    assert!(
        farthest > 60.0,
        "the house swung {farthest} degrees from home"
    );
    let (moved, turned) = between(&stood, &s.ok("entity.get", json!({"id": "Excavator"})));
    eprintln!(
        "unparked excavator: moved {moved} m, turned {turned} degrees, house swung {farthest}"
    );
    assert!(
        moved >= 0.02 || turned >= 0.2,
        "with its parking brake let go the excavator moved {moved} m and turned {turned} \
         degrees under swings of {farthest} degrees"
    );
    assert!(s.finish(), "serve did not end well");
}

/// A job is there to be done: none is met as it is taken, or it would pay at once (the
/// levelling job did until 2026-12-25: its heaps were lower than its tolerance).
#[test]
fn spoilbank_no_job_is_done_as_it_is_taken() {
    let (_dir, mut s) = open_project("spoilbank-untouched");
    s.ok("sim.start", json!({}));
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.step", json!({"ticks": 60}));
    for job in 1..=3 {
        s.ok("var.set", json!({"name": "pick", "value": job}));
        s.ok("sim.step", json!({"ticks": 30}));
        let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
        assert_eq!(num(&vars, "job"), f64::from(job), "{vars}");
        assert_eq!(num(&vars, "phase"), 1.0, "no card: {vars}");
        assert_eq!(num(&vars, "cash"), 0.0, "{vars}");
        assert_eq!(num(&vars, "jobs_done"), 0.0, "{vars}");
    }
    assert!(s.finish(), "serve did not end well");
}

/// The HUD warns while the excavator drives with its arm out to the side, and not while it
/// digs there, while it drives with its arm along its line, or once it stands.
#[test]
fn spoilbank_warns_while_the_excavator_drives_with_its_arm_to_the_side() {
    let (_dir, mut s) = open_project("spoilbank-arm-out");
    s.ok("sim.start", json!({}));
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.step", json!({"ticks": 60}));
    let run = |s: &mut Server, input: Value, ticks: u32| {
        s.ok("sim.input", input);
        s.ok("sim.step", json!({"ticks": ticks}));
        let speed = s.ok("vehicle.inspect", json!({"entity": "Excavator"}))["speed_mps"]
            .as_f64()
            .unwrap();
        let hud = s.ok("hud.state", json!({"profile": "spoilbank"}));
        (speed.abs() > 0.4, drawn(&hud, "sb.hud_arm_out"))
    };
    let house = |to: f64| json!({"entity": "Excavator", "targets": {"Excavator house": to}});
    let throttle = |to: f64| json!({"entity": "Player", "throttle": to});
    let brake = |to: f64| json!({"entity": "Player", "throttle": 0.0, "brake": to});
    assert_eq!(run(&mut s, throttle(0.6), 150), (true, false), "arm ahead");
    assert_eq!(run(&mut s, brake(1.0), 120), (false, false));
    assert_eq!(run(&mut s, house(60.0), 300), (false, false), "it swings");
    s.ok("sim.input", brake(0.0));
    assert_eq!(run(&mut s, throttle(-0.6), 150), (true, true), "arm aside");
    assert_eq!(run(&mut s, brake(1.0), 120), (false, false), "it stands");
    assert!(s.finish(), "serve did not end well");
}

/// The inputs an action is bound to, in order; a missing action is an empty list.
fn keys_of(actions: &Value, id: &str) -> Vec<String> {
    actions["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .map(|a| {
            a["bindings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| b["input"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn spoilbank_binds_its_driving_keys_and_its_machines_joints_and_unbinds_a_walker_and_a_shooter() {
    let (_dir, mut s) = open_project("spoilbank-controls");
    let actions = s.ok("input.actions", json!({}));
    // The pack's keys, over the engine's defaults.
    for (id, keys) in [
        (
            "throttle",
            vec!["KeyW", "ArrowUp", "KeyS", "ArrowDown", "PadLeftStickY"],
        ),
        (
            "steer",
            vec!["KeyA", "ArrowLeft", "KeyD", "ArrowRight", "PadLeftStickX"],
        ),
        ("brake", vec!["Space", "PadSouth"]),
        ("handbrake", vec!["ShiftLeft", "PadRightThumb"]),
        ("interact", vec!["KeyE", "PadWest"]),
        ("tool_lift", vec!["KeyR", "KeyF", "PadRightStickY"]),
        ("arm_reach", vec!["KeyT", "KeyG"]),
        ("bucket_curl", vec!["KeyY", "KeyH"]),
        ("swing", vec!["KeyZ", "KeyX", "PadRightStickX"]),
        ("jobs", vec!["KeyJ", "PadEast"]),
        ("shop", vec!["KeyK", "PadLeftThumb"]),
        ("crane", vec!["KeyB", "PadNorth"]),
        // The right stick is the arm's: the view looks round with the mouse alone.
        ("look_x", vec!["MouseX"]),
        ("look_y", vec!["MouseY"]),
    ] {
        assert_eq!(keys_of(&actions, id), keys, "{id}: {actions}");
    }
    // Nothing of a walker's or a shooter's: Space brakes and does not jump, Shift is the
    // handbrake and does not make run, R and F work the boom and do not reload or vault.
    for id in [
        "move_forward",
        "move_right",
        "run",
        "jump",
        "vault",
        "crouch",
        "prone",
        "fire",
        "aim",
        "reload",
        "inventory",
        "map",
        "gear_up",
    ] {
        assert!(keys_of(&actions, id).is_empty(), "{id} is bound: {actions}");
    }
    // No key does two things.
    let conflicts = s.ok("input.conflicts", json!({}));
    assert_eq!(conflicts["conflicts"], json!([]), "{conflicts}");
    assert!(s.finish(), "serve did not end well");
}

#[test]
fn spoilbank_a_job_put_back_on_the_board_keeps_what_was_done() {
    let (_dir, mut s) = open_project("spoilbank-quit");
    s.ok("sim.start", json!({}));
    let mut play = Play::new();
    // The playthrough on to job 3 taken: job 1 paid, the hauled gravel at the crusher.
    play.until(&mut s, "job 3 taken", |v| v["job"] == json!(3.0));
    s.ok("sim.step", json!({"ticks": 6}));
    let before = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(before["job"], json!(3.0), "{before}");
    // Put back on the board: the job is nobody's, what was done stays.
    s.ok("var.set", json!({"name": "quit", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["job"], json!(0.0), "{vars}");
    for name in ["hauled_m3", "job1_done", "jobs_done", "cash"] {
        assert_eq!(vars[name], before[name], "{name}: {vars}");
    }
    // Taken again: on hand as it was.
    s.ok("var.set", json!({"name": "pick", "value": 3}));
    s.ok("sim.step", json!({"ticks": 6}));
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["job"], json!(3.0), "{vars}");
    assert_eq!(vars["filled_m3"], before["filled_m3"], "{vars}");
    assert!(s.finish(), "serve did not end well");
}

#[test]
fn spoilbank_saves_by_slot_and_loads_back_to_its_tick_and_hash() {
    let (_dir, mut s) = open_project("spoilbank-save");
    s.ok("sim.start", json!({}));
    let mut play = Play::new();
    play.until(&mut s, "a full bucket", |v| v["load_m3"] == json!(1.3));
    let at = s.ok("sim.state", json!({}));
    let saved = s.ok("sim.save", json!({"slot": "1"}));
    assert_eq!(saved["tick"], at["tick"], "{saved}");
    assert_eq!(saved["hash"], at["hash"], "{saved}");
    // The work goes on; the save brings the site back to where it was.
    play.until(&mut s, "the bucket emptied", |v| v["load_m3"] == json!(0.0));
    s.ok("sim.step", json!({"ticks": 60}));
    let later = s.ok("sim.state", json!({}));
    assert_ne!(later["hash"], at["hash"]);
    let loaded = s.ok("sim.load", json!({"slot": "1"}));
    assert_eq!(loaded["tick"], at["tick"], "{loaded}");
    assert_eq!(loaded["hash"], at["hash"], "{loaded}");
    let state = s.ok("sim.state", json!({}));
    assert_eq!(state["hash"], at["hash"], "{state}");
    let vars = s.ok("world.inspect", json!({"entities": false}))["vars"].clone();
    assert_eq!(vars["load_m3"], json!(1.3), "{vars}");
    let saves = s.ok("sim.saves", json!({}));
    assert_eq!(saves["saves"][0]["slot"], json!("1"), "{saves}");
    let root = saves["root"].as_str().unwrap();
    assert!(
        root.ends_with("saves/quarry"),
        "the save root is the project's: {root}"
    );
    assert!(s.finish(), "serve did not end well");
}

/// Every file under `dir`, by its path from there, without Python's caches.
fn files_under(dir: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(at) = left.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "__pycache__") {
                    left.push(path);
                }
            } else {
                let name = path.strip_prefix(dir).unwrap().to_path_buf();
                files.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// The pack's generator writes what the checkout holds, byte for byte: running it takes
/// nothing back that was changed since. It runs on a copy.
#[test]
fn the_generator_changes_no_file_of_the_pack() {
    let dir = Temp::new("spoilbank-generator");
    let before = files_under(&game());
    for (name, bytes) in &before {
        let to = dir.path("spoilbank").join(name);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    let copy = dir.path("spoilbank");
    let run = match std::process::Command::new("python3")
        .arg(copy.join("tools").join("generate.py"))
        .output()
    {
        Ok(run) => run,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            println!("skipped: no python3 on this machine");
            return;
        }
        Err(error) => panic!("python3: {error}"),
    };
    assert!(run.status.success(), "{run:?}");
    let after = files_under(&copy);
    let changed: std::collections::BTreeSet<&PathBuf> = before
        .keys()
        .chain(after.keys())
        .filter(|name| before.get(*name) != after.get(*name))
        .collect();
    assert!(changed.is_empty(), "the generator changes {changed:?}");
}
