//! The journal: a directed session is recorded with its ticks, replays to the same hash at
//! every recorded entry, and a journal edited by hand diverges where it was edited.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing};
use gamecraft_engine::Session;
use gamecraft_engine::journal::{Journal, JournalEntry};
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A directed session on the example world: inputs, a wall dropped in the scout's way, the
/// weather changed, an entity added, a shot fired, a message, a variable that fires the
/// `oak-found` trigger, queries in between. Returns the session, still playing.
fn directed() -> Session {
    let mut s = example();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "face": [0, -60], "run": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(&mut s, "world.inspect", json!({"limit": 5}));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -12], "components": [
            {"type": "shape", "kind": "box", "size": [8, 3, 1]}]}),
    );
    run(&mut s, "entity.snap_to_ground", json!({"id": "Wall"}));
    run(
        &mut s,
        "environment.set",
        json!({"rain": 0.4, "wind_speed_mps": 6}),
    );
    run(&mut s, "sim.step", json!({"seconds": 0.5}));
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Scout", "pitch_deg": 1}),
    );
    run(
        &mut s,
        "message.show",
        json!({"text": "Contact north", "seconds": 2}),
    );
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "marker", "at": [5, -5], "name": "Drop"}),
    );
    run(&mut s, "var.set", json!({"name": "score", "value": 3}));
    run(&mut s, "sim.state", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 45}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "face": [20, -30], "forward": 0.5}),
    );
    run(&mut s, "sim.step", json!({"ticks": 20}));
    s
}

#[test]
fn a_directed_session_records_its_commands_with_their_ticks() {
    let s = directed();
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "sim.input",
            "sim.step",
            "entity.add",
            "entity.snap_to_ground",
            "environment.set",
            "sim.step",
            "sim.fire",
            "message.show",
            "prefab.spawn",
            "var.set",
            "sim.step",
            "sim.input",
            "sim.step",
        ],
        "queries and the trigger's objective.set are not recorded"
    );
    let ticks: Vec<u64> = journal.entries.iter().map(|e| e.tick).collect();
    assert_eq!(ticks, [0, 0, 30, 30, 30, 30, 60, 60, 60, 60, 60, 105, 105]);
    let step = &journal.entries[5];
    assert_eq!(step.end_tick, Some(60));
    assert!(journal.entries.iter().all(|e| e.hash.is_some()));
    let end = journal.end.clone().unwrap();
    assert_eq!(end.tick, 125);
    assert_eq!(
        end.hash,
        run(&mut s.clone(), "sim.state", json!({}))["hash"]
    );
    // The trigger fired in the recorded session.
    let objective = s.current_world().objective("find-oak").unwrap();
    assert_eq!(objective.status, gamecraft_world::ObjectiveStatus::Done);
}

#[test]
fn a_replay_gives_the_same_hash_at_every_recorded_entry() {
    let s = directed();
    let journal = s.journal().unwrap();
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(replay.tick, 125);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    assert_eq!(
        replay.session.current_world(),
        s.current_world(),
        "the replayed world is the recorded one"
    );
    // Through the file format too.
    let text = journal.to_json().unwrap();
    let back = Journal::from_json(&text).unwrap();
    assert_eq!(&back, journal);
    assert_eq!(back.replay(None).unwrap().divergence, None);
}

/// What the launchers did is the picture's and never hashed, but a replay says the same of
/// it, tick by tick: the `shots` of every `sim.step` answer (entity, tick, kind, muzzle) in a
/// hand-run replay of the journal are the recorded session's, in order. The window makes its
/// plays from them, so the poses of a replay are the poses of the run (`design/clips.md`).
#[test]
fn a_replayed_journal_reports_the_same_shots_tick_by_tick() {
    let mut s = example();
    run(&mut s, "sim.start", json!({}));
    // Fire held for a while, then a pull on the empty magazine: shots, the reload, a dry pull.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "fire": true, "face": [0, -60]}),
    );
    let mut shots = Vec::new();
    for _ in 0..120 {
        let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
        shots.push(answer["shots"].clone());
    }
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "fire": false}),
    );
    let journal = s.journal().expect("a journal while playing");
    let fired: usize = shots.iter().map(|v| v.as_array().map_or(0, Vec::len)).sum();
    assert!(fired >= 4, "{fired} shots in the run");
    assert!(
        shots.iter().any(|v| v.to_string().contains("\"reload\"")),
        "the magazine ran empty: {:?}",
        shots
    );
    // The replay by hand: a new session on the journal's world, `sim.start` (which the
    // journal leaves out, as it begins with it), then every recorded entry in order, the
    // `shots` of every step answer kept.
    let mut replay = Session::new(journal.world.clone());
    run(&mut replay, "sim.start", json!({}));
    let mut again = Vec::new();
    for entry in &journal.entries {
        let answer = run(&mut replay, &entry.command, entry.params.clone());
        if entry.command == "sim.step" {
            again.push(answer["shots"].clone());
        }
    }
    assert_eq!(again.len(), shots.len(), "as many steps as the run");
    assert_eq!(again, shots, "the same shots, tick by tick");
    // The recorded way says the same: no divergence.
    assert_eq!(journal.replay(None).unwrap().divergence, None);
}

/// A weapon lowered on a toggle, a shot clicked while it is down and the run's pose are the
/// simulation's, so a journal replays them: the same `weapon_down` and the same shots, tick by
/// tick, and no divergence (`design/held-weapon.md`, *Lowered on a toggle*).
#[test]
fn a_replayed_journal_lowers_the_weapon_and_fires_the_delayed_shot_as_it_did() {
    // A step and what it left: the shots of the tick and the weapon's state after it.
    fn step(s: &mut Session) -> (Value, Value) {
        let step = run(s, "sim.step", json!({"ticks": 1}));
        let c = run(s, "sim.state", json!({"hash": false}))["characters"][0].clone();
        (step["shots"].clone(), c["weapon_down"].clone())
    }
    let mut s = example();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "raise_held": true, "face": [0, -60]}),
    );
    let mut seen = vec![step(&mut s)];
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "fire": true}),
    );
    seen.push(step(&mut s));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "fire": false}),
    );
    for _ in 0..40 {
        seen.push(step(&mut s));
    }
    let shots: usize = seen
        .iter()
        .filter(|(s, _)| !s.as_array().unwrap().is_empty())
        .count();
    assert_eq!(shots, 1, "the click fired once it was up");
    assert!(
        seen.iter().any(|(_, d)| d["raising_s"].is_number()),
        "the raise was listed"
    );
    let journal = s.journal().expect("a journal while playing");
    let mut replay = Session::new(journal.world.clone());
    run(&mut replay, "sim.start", json!({}));
    let mut again = Vec::new();
    for entry in &journal.entries {
        let answer = run(&mut replay, &entry.command, entry.params.clone());
        if entry.command == "sim.step" && entry.params.get("ticks").is_some_and(|t| t == 1) {
            let c = run(&mut replay, "sim.state", json!({"hash": false}))["characters"][0].clone();
            again.push((answer["shots"].clone(), c["weapon_down"].clone()));
        }
    }
    assert_eq!(again.len(), seen.len(), "as many single steps as the run");
    assert_eq!(
        again, seen,
        "the same weapon down and the same shots, tick by tick"
    );
    assert_eq!(journal.replay(None).unwrap().divergence, None);
}

#[test]
fn a_journal_edited_by_hand_diverges_at_the_edited_tick() {
    let s = directed();
    let text = s.journal().unwrap().to_json().unwrap();
    // The second input, at tick 105: half speed becomes full speed.
    let edited = text.replacen(
        r#""face":[20,-30],"forward":0.5"#,
        r#""face":[20,-30],"forward":1.0"#,
        1,
    );
    assert_ne!(edited, text, "the input is in the file as written: {text}");
    let journal = Journal::from_json(&edited).unwrap();
    let replay = journal.replay(None).unwrap();
    let d = replay.divergence.expect("the edited journal diverges");
    assert_eq!(d.entry, Some(11));
    assert_eq!(d.tick, 105);
    assert!(d.message.contains("tick 105"), "{}", d.message);
    assert!(d.message.contains("sim.input"), "{}", d.message);
    assert_eq!(replay.hashes_checked, 11, "every entry before it matched");
}

#[test]
fn a_replay_can_stop_at_a_tick_to_bisect() {
    let s = directed();
    let journal = s.journal().unwrap();
    // Inside the second step (30 to 60): cut short at 45.
    let replay = journal.replay(Some(45)).unwrap();
    assert_eq!(replay.tick, 45);
    assert_eq!(replay.divergence, None);
    // At 60, before the commands recorded at tick 60.
    let replay = journal.replay(Some(60)).unwrap();
    assert_eq!(replay.tick, 60);
    assert!(replay.session.current_world().find("Drop").is_err());
    assert_eq!(replay.entries_run, 6);
    // Beyond the end: the whole journal.
    let replay = journal.replay(Some(10_000)).unwrap();
    assert_eq!(replay.tick, 125);
}

#[test]
fn the_journal_survives_sim_stop_until_the_next_start() {
    let mut s = directed();
    let entries = s.journal().unwrap().entries.len();
    run(&mut s, "sim.stop", json!({}));
    let got = run(&mut s, "journal.get", json!({}));
    assert_eq!(got["recording"], false);
    assert_eq!(got["entry_count"], entries);
    assert_eq!(got["final"]["tick"], 125);
    // Editing the document is not recorded.
    run(&mut s, "environment.set", json!({"mist": 0.2}));
    assert_eq!(s.journal().unwrap().entries.len(), entries);
    run(&mut s, "sim.start", json!({}));
    let got = run(&mut s, "journal.get", json!({}));
    assert_eq!(got["recording"], true);
    assert_eq!(got["entry_count"], 0);
    assert_eq!(got["final"]["tick"], 0);
    // The new journal starts from the edited document.
    assert_eq!(s.journal().unwrap().world.environment.mist, 0.2);
}

#[test]
fn journal_get_filters_by_tick_and_pages() {
    let mut s = directed();
    let got = run(
        &mut s,
        "journal.get",
        json!({"from_tick": 30, "to_tick": 60, "limit": 3}),
    );
    assert_eq!(got["matched"], 9);
    let entries = got["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["index"], 2);
    assert_eq!(entries[0]["command"], "entity.add");
    assert_eq!(entries[0]["tick"], 30);
    assert_eq!(entries[0]["hash"].as_str().unwrap().len(), 16);
    common::refuse(&mut s, "journal.get", json!({"limit": 0}), &["`limit`"]);
    common::refuse(
        &mut s,
        "journal.get",
        json!({"from_tick": 9, "to_tick": 2}),
        &["`from_tick`"],
    );
    // Before any simulation there is no journal, and that is no error.
    let got = run(&mut example(), "journal.get", json!({}));
    assert_eq!(got["recording"], false);
    assert_eq!(got["entries"], json!([]));
}

#[test]
fn a_failed_transaction_leaves_the_journal_as_it_was() {
    let mut s = playing();
    run(&mut s, "sim.step", json!({"ticks": 2}));
    let before = s.journal().unwrap().clone();
    let outcome = s.transaction(|s| {
        s.run("sim.step", &json!({"ticks": 3}))?;
        s.run("entity.remove", &json!({"id": "nobody"}))
    });
    assert!(outcome.is_err());
    assert_eq!(s.journal().unwrap(), &before);
    // A transaction that stops and starts again, then fails, puts the old journal back.
    let outcome = s.transaction(|s| {
        s.run("sim.stop", &json!({}))?;
        s.run("sim.start", &json!({}))?;
        s.run("entity.remove", &json!({"id": "nobody"}))
    });
    assert!(outcome.is_err());
    assert_eq!(s.journal().unwrap(), &before);
}

#[test]
fn a_journal_file_names_what_is_wrong() {
    let err = Journal::from_json(r#"{"gamecraft_journal": 2, "world": {}}"#).unwrap_err();
    assert!(err.contains("gamecraft_journal"), "{err}");
    let err = Journal::from_json(
        r#"{"gamecraft_journal": 1, "world": {"gamecraft": 1}, "entries": [{"tick": 0}]}"#,
    )
    .unwrap_err();
    assert!(err.contains("command"), "{err}");
    let err =
        Journal::from_json(r#"{"gamecraft_journal": 1, "world": {"gamecraft": 9}}"#).unwrap_err();
    assert!(err.contains("world"), "{err}");
    // A recorded command that no longer runs is a divergence, not a crash.
    let mut s = playing();
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let mut journal = s.journal().unwrap().clone();
    journal.entries[0].command = "sim.input".into();
    journal.entries[0].params = json!({"entity": "Nobody"});
    let d = journal.replay(None).unwrap().divergence.unwrap();
    assert_eq!(d.entry, Some(0));
    assert!(d.message.contains("failed in the replay"), "{}", d.message);
}

#[test]
fn a_journal_of_a_world_whose_heightmap_has_no_samples_cannot_replay() {
    // A world that names a heightmap it has no samples for (a file never keeps them): the
    // replay cannot start its simulation, and says why.
    let mut s = Session::new(gamecraft_world::World::new("Survey", 3));
    s.run(
        "terrain.set",
        &json!({"kind": "heightmap", "cols": 3, "rows": 2, "content": "0123456789abcdef"}),
    )
    .unwrap();
    let mut journal = Journal::new(s.document().clone());
    journal.entries.push(JournalEntry {
        tick: 0,
        command: "sim.step".into(),
        params: json!({"ticks": 1}),
        end_tick: Some(1),
        hash: Some("0000000000000000".into()),
        reads: Vec::new(),
    });
    let e = journal.replay(None).err().expect("the replay cannot start");
    let msg = e.to_string();
    assert!(msg.starts_with("sim.start: "), "{msg}");
    assert!(msg.contains("heightmap has no samples"), "{msg}");
    assert!(
        msg.contains("terrain.import") && msg.contains("project.open"),
        "{msg}"
    );
}

/// A journal embeds the document and the ammunition catalog the host handed over (since
/// 2026-12-04): the file of `journal.save` replays in a bare session, round for round. A
/// journal without the catalog (one written before it was embedded, or by a host that handed
/// none) diverges where the first shot names a round nobody handed a card of; in a session
/// the host gave the catalog again ([`Journal::replay_in`]) it ends on the recorded hash.
#[test]
fn a_mixed_magazine_replays_from_its_file_with_the_embedded_catalog() {
    let mut world = gamecraft_world::World::new("range", 1);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let catalog: Vec<gamecraft_world::Ammo> = [
        json!({"id": "ball", "name": "a ball round", "calibre": "standard",
               "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0}),
        json!({"id": "tracer", "name": "a tracer round", "calibre": "standard",
               "muzzle_velocity_mps": 760.0, "mass_kg": 0.012, "ballistic_coefficient": 150.0}),
    ]
    .into_iter()
    .map(|v| serde_json::from_value(v).unwrap())
    .collect();
    let mut s = Session::new(world);
    s.set_ammo_catalog(catalog.clone());
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "launcher", "muzzle_velocity_mps": 800,
            "mass_kg": 0.01, "ballistic_coefficient": 200, "dispersion_mrad": 0, "rate_s": 0.1,
            "magazine": 4, "reload_s": 1,
            "loadout": [{"ammo": "ball", "n": 2}, {"ammo": "tracer", "n": 2}]}]}),
    );
    run(&mut s, "sim.start", json!({}));
    for _ in 0..3 {
        run(&mut s, "sim.fire", json!({"entity": "Gun"}));
        run(&mut s, "sim.step", json!({"ticks": 6}));
    }
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["projectiles"].as_array().unwrap().len(), 3);
    let told = run(&mut s, "entity.get", json!({"id": "Gun"}));
    assert_eq!(told["magazine"]["round"], "tracer", "{told}");
    let journal = s.journal().expect("a journal while playing");

    // In the session's own journal the document is a copy that keeps what the host handed
    // (the catalog with it): that replay is the recorded one. The file keeps the catalog too,
    // on a line of its own next to the world (whose text never holds it): the bare replay of
    // `gamecraft-cli replay` is the recorded one as well.
    let own = journal.replay(None).unwrap();
    assert_eq!(own.divergence, None);
    let text = journal.to_json().unwrap();
    assert!(
        text.contains("\n\"ammo\": [{"),
        "the catalog on a line of its own: {text}"
    );
    let saved = Journal::from_json(&text).unwrap();
    assert_eq!(journal.ammo, saved.ammo, "the file gives the catalog back");
    assert_eq!(saved.ammo.len(), 2);
    assert!(saved.ammo[0].id == "ball" && saved.ammo[1].id == "tracer");
    assert!(
        saved.world.ammo("ball").is_none(),
        "the world's text does not hold it"
    );
    let bare = saved.replay(None).unwrap();
    assert_eq!(
        bare.divergence, None,
        "the bare replay of the file: {:?}",
        bare.divergence
    );
    assert_eq!(bare.hashes_checked, journal.entries.len() + 1);
    assert_eq!(bare.hash, state["hash"]);

    // A journal that carries no catalog diverges where the first shot names a round nobody
    // handed a card of, and the catalog set again mends it.
    let stripped = text
        .lines()
        .filter(|line| !line.starts_with("\"ammo\": ["))
        .collect::<Vec<_>>()
        .join("\n");
    let old = Journal::from_json(&stripped).unwrap();
    assert!(old.ammo.is_empty());
    let bare = old.replay(None).unwrap();
    let divergence = bare
        .divergence
        .as_ref()
        .expect("a replay without the catalog diverges");
    assert!(
        divergence.message.contains("sim.fire") && divergence.message.contains("ball"),
        "{divergence:?}"
    );

    // The catalog handed over again: the recorded hash at every entry and at the end.
    let mut host = Session::new(old.world.clone());
    host.set_ammo_catalog(catalog);
    let replay = old.replay_in(host, None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(replay.hash, state["hash"]);
    let mut again = replay.session.clone();
    let told = run(&mut again, "entity.get", json!({"id": "Gun"}));
    assert_eq!(told["magazine"]["round"], "tracer", "{told}");
    let again = run(&mut again, "sim.state", json!({}));
    assert_eq!(again["projectiles"].as_array().unwrap().len(), 3);
    assert_eq!(again["projectiles"][0]["round"], "ball");
    assert_eq!(again["projectiles"][2]["round"], "tracer");
}

/// A journal of a host that handed no catalog is written as it was before the catalog was
/// embedded: no `ammo` line, and a bare replay that matches.
#[test]
fn a_journal_without_a_catalog_is_written_as_before() {
    let s = directed();
    let journal = s.journal().unwrap();
    assert!(journal.ammo.is_empty());
    let text = journal.to_json().unwrap();
    assert!(!text.contains("\"ammo\""), "{text}");
    assert!(
        text.contains("\n\"world\": {") && text.contains("\n\"entries\": ["),
        "{text}"
    );
    let saved = Journal::from_json(&text).unwrap();
    assert!(saved.ammo.is_empty());
    assert_eq!(saved.replay(None).unwrap().divergence, None);
}

#[test]
fn save_resume_round_trip_and_continuation() {
    let mut original = crate::common::playing();
    original
        .run("sim.input", &json!({"entity": "Scout", "forward": 1}))
        .unwrap();
    original.run("sim.step", &json!({"ticks": 61})).unwrap();
    let save = original.run("sim.save", &json!({})).unwrap();
    let bytes = serde_json::to_string(&save).unwrap();
    let mut resumed = crate::common::example();
    resumed
        .run(
            "sim.load",
            &json!({"save": serde_json::from_str::<Value>(&bytes).unwrap()}),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_string(&resumed.run("sim.save", &json!({})).unwrap()).unwrap(),
        bytes
    );
    for _ in 0..65 {
        let expected = original.run("sim.step", &json!({"ticks": 1})).unwrap();
        let actual = resumed.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(expected["hash"], actual["hash"]);
    }
    let journal = original.journal().unwrap();
    let replay = journal.replay_from(&save, None).unwrap();
    assert!(replay.divergence.is_none());
    assert_eq!(replay.entries_run, 65);
    assert_eq!(replay.tick, 126);
}

#[test]
fn save_resume_rejects_mutations_without_replacing_live_state() {
    let mut session = crate::common::playing();
    session.run("sim.step", &json!({"ticks": 2})).unwrap();
    let save = session.run("sim.save", &json!({})).unwrap();
    let mut version = save.clone();
    version["gamecraft_save"] = json!(9123);
    let mut world = save.clone();
    world["world"]["seed"] = json!(999);
    let mut hash = save.clone();
    hash["hash"] = json!("0000000000000000");
    let mut recursive = save.clone();
    recursive["journal"]["entries"][0]["command"] = json!("sim.load");
    for (corrupt, message) in [
        (version, "9123"),
        (world, "world"),
        (hash, "hash"),
        (recursive, "sim.load"),
    ] {
        let err = session
            .run("sim.load", &json!({"save": corrupt}))
            .unwrap_err();
        assert!(err.to_string().contains(message), "{err}");
        assert_eq!(session.run("sim.save", &json!({})).unwrap(), save);
    }
    let bytes = serde_json::to_vec(&save).unwrap();
    for length in (0..bytes.len()).step_by(17) {
        assert!(serde_json::from_slice::<Value>(&bytes[..length]).is_err());
    }
}

#[test]
fn save_resume_transaction_rollback_restores_the_original_journal_boundary() {
    let mut session = common::playing();
    let save = run(&mut session, "sim.save", json!({}));
    let result: Result<(), _> = session.transaction(|session| {
        session.run("sim.step", &json!({"ticks": 2}))?;
        session.run("sim.load", &json!({"save": save}))?;
        session.run("sim.step", &json!({"ticks": 36001}))?;
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(run(&mut session, "sim.save", json!({})), save);
}

/// A pack's `ammo.json` as a pack writes it by hand: three cards, two of them with a `meta`
/// object laid out over several lines, its keys in no sorted order, and no launcher naming a
/// round of it. The catalog is read typed, so a card keeps its `meta` as its own text
/// (`AmmoMeta`); a save is a JSON value, which does not keep that text (2026-12-07).
const NOTED_CARDS: &str = r#"{"gamecraft_ammo": 1, "ammo": [
  {"id": "note", "name": "a noted round", "calibre": "standard",
   "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0,
   "meta": {
     "z": [1, 2],
     "a": "notes"
   }},
  {"id": "noted", "name": "a second noted round", "calibre": "standard",
   "muzzle_velocity_mps": 790.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0,
   "meta": {
     "z": [3],
     "a": "more notes",
     "b": {"deep": true}
   }},
  {"id": "plain", "name": "a round without notes", "calibre": "standard",
   "muzzle_velocity_mps": 780.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0}
]}"#;

/// A session on flat ground whose host handed that catalog over, with a launcher whose
/// pattern fires the noted rounds: playing, one shot in flight.
fn noted_session() -> (Session, Vec<gamecraft_world::Ammo>) {
    let catalog = gamecraft_project::AmmoCatalog::parse(NOTED_CARDS, "pack/ammo.json")
        .unwrap()
        .ammo;
    let mut world = gamecraft_world::World::new("range", 7);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(world);
    s.set_ammo_catalog(catalog.clone());
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "launcher",
            "muzzle_velocity_mps": 800, "mass_kg": 0.01, "ballistic_coefficient": 200,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 4, "reload_s": 1,
            "pattern": [{"ammo": "note", "n": 2}, {"ammo": "noted", "n": 2}]}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": "Gun"}));
    run(&mut s, "sim.step", json!({"ticks": 6}));
    (s, catalog)
}

/// A save of a run whose cards carry a `meta` is a JSON value: the host writes what
/// `sim.save` answered and reads it back, and the `meta` of a card is not the text the pack
/// wrote. It is the same card all the same. Before 2026-12-07 the journal of the save was
/// compared with the journal of the run by that text, so `replay JOURNAL --from SAVE` refused
/// every save of a pack whose `ammo.json` is laid out over several lines with "its journal is
/// not a prefix of the replay journal", while the project opened and played.
#[test]
fn a_save_of_cards_with_a_meta_is_the_beginning_of_the_journal() {
    let (mut original, catalog) = noted_session();
    let save = run(&mut original, "sim.save", json!({}));
    let bytes = serde_json::to_string(&save).unwrap();
    let save: Value = serde_json::from_str(&bytes).unwrap();
    run(&mut original, "sim.step", json!({"ticks": 30}));
    let expected = run(&mut original, "sim.state", json!({}));
    let journal = original.journal().unwrap();

    // The journal file keeps a card's `meta` as it stands; `gamecraft-cli replay JOURNAL`
    // reads that file typed.
    let text = journal.to_json().unwrap();
    assert!(
        text.contains("\"z\": [1, 2],\n     \"a\": \"notes\""),
        "the file keeps the `meta` as it stands: {text}"
    );
    let file = Journal::from_json(&text).unwrap();

    // `--from SAVE`: the save's journal is the beginning of the run's, and the rest replays
    // to the recorded hash: from the run's own journal, from the file, and in a host that
    // was handed the catalog as the pack wrote it (`--file PROJECT`).
    for replay in [
        journal.replay_from(&save, None),
        file.replay_from(&save, None),
        Journal::from_json(&text)
            .unwrap()
            .replay_from(&save, Some(20)),
    ] {
        let replay = replay.unwrap_or_else(|e| panic!("replay from the save: {e}"));
        assert_eq!(replay.divergence, None, "{:?}", replay.divergence);
        assert_eq!(replay.entries_run, 1);
    }
    let mut host = Session::new(journal.world.clone());
    host.set_ammo_catalog(catalog.clone());
    let replay = journal.replay_from_in(host, &save, None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, expected["hash"]);
    assert_eq!(replay.tick, expected["tick"]);

    // `sim.load` goes on from the save, tick for tick, on the same hash, and saves the same.
    let mut resumed = Session::new(gamecraft_world::World::new("fresh", 0));
    run(
        &mut resumed,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&bytes).unwrap()}),
    );
    assert_eq!(
        serde_json::to_string(&run(&mut resumed, "sim.save", json!({}))).unwrap(),
        bytes
    );
    // The same commands from the save on: the one the run gave, then tick by tick.
    assert_eq!(
        run(&mut resumed, "sim.step", json!({"ticks": 30}))["hash"],
        expected["hash"]
    );
    for _ in 0..40 {
        let expected = run(&mut original, "sim.step", json!({"ticks": 1}));
        let actual = run(&mut resumed, "sim.step", json!({"ticks": 1}));
        assert_eq!(expected["hash"], actual["hash"]);
    }
    let again = run(&mut resumed, "sim.save", json!({}));
    let now = run(&mut original, "sim.state", json!({}));
    assert_eq!(again["hash"], now["hash"]);
    // The resumed run's journal is the save's own: the save is its beginning.
    let resumed_journal = resumed.journal().unwrap();
    assert_eq!(
        resumed_journal.replay_from(&save, None).unwrap().divergence,
        None
    );
}

/// A save of another run is no checkpoint of a journal: refused by a sentence that says what
/// was compared and how far, not by "the journal cannot start".
#[test]
fn a_save_of_another_run_is_no_checkpoint_of_the_journal() {
    let (original, _) = noted_session();
    let journal = original.journal().unwrap();
    let mut other = Session::new(gamecraft_world::World::new("other", 99));
    run(&mut other, "sim.start", json!({}));
    // `sim.start` opens the journal and is no entry of it: one step makes the first.
    run(&mut other, "sim.step", json!({"ticks": 1}));
    let other = run(&mut other, "sim.save", json!({}));
    let error = journal
        .replay_from(&other, None)
        .err()
        .expect("a save of another run");
    let error = error.to_string();
    assert!(
        error.contains("invalid `save`: it is no checkpoint of this journal")
            && error.contains("its first 1 entries")
            && error.contains("replay the journal the save was made from"),
        "{error}"
    );
}
