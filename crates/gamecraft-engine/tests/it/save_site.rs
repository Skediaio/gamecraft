//! A worked site is saved in the middle of a job and loses nothing (`docs/design/save.md`,
//! *A site that is saved mid-job*; the site itself: `common::save_site`).
//!
//! - By `sim.save` and `sim.load` (what a slot's file holds): the run and its loaded copy
//!   play on to the same hash at every tick under the same orders, read the same at the end,
//!   and a save of the copy is the save, byte for byte.
//! - By `sim.stop` with `keep`, the document: it round-trips byte for byte, it holds the
//!   layer, the loads, the ruts and the ground's wetness as the run left them, and a run
//!   started from it reads the same ground at its first tick and goes on losing no sand.
//! - A rut keeps how fast it springs back over a keep.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::save_site::{
    self, BED_LOAD_M3, BUCKET_LOAD_M3, HEAP_AT, HEAPED_LOAD_M3, HEAPED_STRUCK_M3, HOLLOW_AT,
    HOLLOW_M, OPEN_BUCKET_AFTER, PLAY_ON_TICKS, POND_LEVEL_M, RAIN, RAIN_HEAVIER, RING_SECOND_DEG,
    SAND_M3, SAVE_TICK, Site,
};
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Plays the site to its save tick.
fn playing() -> Result<Site, String> {
    let mut site = save_site::site()?;
    site.start()?;
    site.play_to_the_save_tick()?;
    Ok(site)
}

/// Asserts that the site's sand is neither lost nor made.
fn conserved(session: &Session, site: &Site, what: &str) {
    let (fill, carried) = save_site::sand(session, site).unwrap();
    assert!(
        (fill + carried - SAND_M3).abs() < 1e-9,
        "{what}: {fill} on the ground and {carried} carried, of {SAND_M3}"
    );
}

/// A number of an answer.
fn number(answer: &Value, field: &str) -> f64 {
    answer[field]
        .as_f64()
        .unwrap_or_else(|| panic!("no `{field}` in {answer}"))
}

/// Orders the bucket of `site` open in `session` (the order both a run and its copy are
/// given after the save).
fn open_bucket(session: &mut Session, site: &Site) {
    save_site::bucket_opening(session, site).unwrap();
}

/// Plays two sessions on from a save for [`PLAY_ON_TICKS`], the bucket's order at
/// [`OPEN_BUCKET_AFTER`], a tick at a time; the ticks the two do not end on the same state
/// hash, with both hashes.
fn play_on(a: &mut Session, b: &mut Session, site: &Site) -> Vec<String> {
    let mut differing = Vec::new();
    for k in 1..=PLAY_ON_TICKS {
        if k == OPEN_BUCKET_AFTER {
            open_bucket(a, site);
            open_bucket(b, site);
        }
        save_site::step(a, 1, false).unwrap();
        save_site::step(b, 1, false).unwrap();
        let (tick_a, hash_a) = save_site::state(a).unwrap();
        let (tick_b, hash_b) = save_site::state(b).unwrap();
        if (tick_a, hash_a) != (tick_b, hash_b) {
            differing.push(format!(
                "tick {tick_a} (the copy {tick_b}): the run {hash_a:016x}, the copy {hash_b:016x}"
            ));
        }
    }
    differing
}

/// What the spilling body reads at the save tick.
fn spilling(session: &mut Session, heaped: gamecraft_world::EntityId) -> Value {
    save_site::run(session, "tool.inspect", &json!({"entity": heaped})).unwrap()
}

#[test]
fn the_site_is_mid_job_at_its_save_tick() {
    // Everything a save must lose nothing of is there, at the tick it is saved at: the
    // wheels in their ruts, the spill half done, the ring swinging, the ground wetting under
    // the rain, the heap standing and the hollow dug, and the sand neither lost nor made.
    let mut site = playing().unwrap();
    assert_eq!(save_site::state(&site.session).unwrap().0, SAVE_TICK);
    let cells = save_site::ruts(&site.session);
    assert!(
        !cells.is_empty(),
        "the dumper's wheels pressed no cell by tick {SAVE_TICK}"
    );
    let spilling = spilling(&mut site.session, site.heaped);
    let left = number(&spilling, "load_m3");
    assert!(
        number(&spilling, "spilled_m3") > 0.0,
        "the body spills nothing at tick {SAVE_TICK}: {spilling}"
    );
    assert!(
        HEAPED_STRUCK_M3 < left && left < HEAPED_LOAD_M3,
        "the spill is not half done at tick {SAVE_TICK}: {left} of {HEAPED_LOAD_M3} left, \
         the walls holding {HEAPED_STRUCK_M3}"
    );
    let ring = save_site::run(
        &mut site.session,
        "joint.inspect",
        &json!({"entity": site.upper}),
    )
    .unwrap()["actuator"]
        .clone();
    // The ring: on its way up to its second order, 20 degrees, given a third of a second
    // ago, of 60 it never reaches.
    assert_eq!(number(&ring, "target_deg"), RING_SECOND_DEG, "{ring}");
    let at = number(&ring, "position_deg");
    assert!(
        0.0 < at && at < RING_SECOND_DEG,
        "the ring is not mid-swing at tick {SAVE_TICK}: {at}"
    );
    // The ground: as wet as the first rain when the shower came, and wetting on towards
    // the second. The run holds that apart from the rain.
    assert_eq!(
        site.session.live().unwrap().world().environment.rain,
        RAIN_HEAVIER,
        "the shower was not ordered"
    );
    let wetness = save_site::wetness(&site.session).unwrap();
    assert!(
        RAIN < wetness && wetness < RAIN_HEAVIER,
        "the ground is not wetting at tick {SAVE_TICK}: {wetness}, between {RAIN} and {RAIN_HEAVIER}"
    );
    let heap = save_site::run(
        &mut site.session,
        "query.soil",
        &json!({"x": HEAP_AT[0], "z": HEAP_AT[1]}),
    )
    .unwrap();
    // Poured at a point, the heap lies over a few metres of ground (not as the cone a
    // dump lands as) and stands half a metre at its centre.
    assert!(
        number(&heap, "fill_m") > 0.3,
        "no heap stands where sand was poured: {heap}"
    );
    let hollow = save_site::run(
        &mut site.session,
        "query.soil",
        &json!({"x": HOLLOW_AT[0], "z": HOLLOW_AT[1]}),
    )
    .unwrap();
    assert!(
        number(&hollow, "cut_m") > 0.39,
        "no hollow was dug: {hollow}"
    );
    // The pond lies in the hollow: water, a quarter of a metre deep at its centre.
    let pond = save_site::run(
        &mut site.session,
        "query.ground_height",
        &json!({"x": HOLLOW_AT[0], "z": HOLLOW_AT[1]}),
    )
    .unwrap();
    assert_eq!(pond["surface"], json!("water"), "{pond}");
    let depth = number(&pond, "water_depth_m");
    assert!(
        (depth - (HOLLOW_M + POND_LEVEL_M)).abs() < 0.01,
        "the pond in the hollow is not as deep as the hollow less its surface: {pond}"
    );
    let loads = save_site::loads(&site.session, &site);
    assert_eq!(
        loads,
        [BUCKET_LOAD_M3, BED_LOAD_M3, left],
        "what the tools carry"
    );
    conserved(&site.session, &site, "at the save tick");
}

#[test]
fn a_site_saved_at_a_tick_and_loaded_plays_on_to_the_hash_of_the_run_it_came_from() {
    let mut site = playing().unwrap();
    // The run nobody interrupted: from the save tick on it gets the same orders as the copy.
    let mut uninterrupted = site.session.clone();
    let saved = save_site::run(&mut site.session, "sim.save", &json!({})).unwrap();
    assert_eq!(saved["tick"], json!(SAVE_TICK), "{saved}");
    assert_eq!(
        saved["hash"],
        json!(format!(
            "{:016x}",
            save_site::state(&uninterrupted).unwrap().1
        ))
    );
    // Through UTF-8 JSON, as a host that keeps a slot's file or a page's storage hands it
    // back, into a session that never saw the site.
    let bytes = serde_json::to_vec(&saved).unwrap();
    let back: Value = serde_json::from_slice(&bytes).unwrap();
    let mut resumed = Session::new(World::new("a fresh session", 0));
    let answer = save_site::run(&mut resumed, "sim.load", &json!({"save": back})).unwrap();
    assert_eq!(
        answer,
        json!({"tick": SAVE_TICK, "hash": saved["hash"]}),
        "{answer}"
    );
    assert_eq!(
        save_site::state(&resumed).unwrap(),
        save_site::state(&uninterrupted).unwrap(),
        "the loaded copy is not the run it came from"
    );
    // A save of the loaded copy, at once, is the save: byte for byte.
    let again = save_site::run(&mut resumed, "sim.save", &json!({})).unwrap();
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);

    // The hash at every tick: the ring comes to its 20, the body's heap goes over its wall,
    // the bucket opens and dumps, the ground wets on, the ruts hold.
    let differing = play_on(&mut uninterrupted, &mut resumed, &site);
    assert!(
        differing.is_empty(),
        "{} of {PLAY_ON_TICKS} ticks differ; the first ones:\n{}",
        differing.len(),
        differing
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );

    // The reads at the end are the same.
    let a = save_site::reads(&mut uninterrupted, &site).unwrap();
    let b = save_site::reads(&mut resumed, &site).unwrap();
    assert_eq!(a, b);
    assert_eq!(save_site::layer(&uninterrupted), save_site::layer(&resumed));
    assert_eq!(save_site::ruts(&uninterrupted), save_site::ruts(&resumed));
    // ... of a site whose job went on: the bucket empty, the spill done, its walls' cubic
    // metre kept, the dumper's load untouched, and no sand lost or made.
    let loads = save_site::loads(&resumed, &site);
    assert_eq!(loads[0], 0.0, "the bucket did not dump: {loads:?}");
    assert!(
        (loads[1] - BED_LOAD_M3).abs() < 1e-12 && (loads[2] - HEAPED_STRUCK_M3).abs() < 1e-9,
        "what the tools carry at the end: {loads:?}"
    );
    conserved(&uninterrupted, &site, "the run at the end");
    conserved(&resumed, &site, "the copy at the end");
    assert!(
        resumed.live().unwrap().problems().is_empty(),
        "the copy's problems: {:?}",
        resumed.live().unwrap().problems()
    );
}

/// What the document a stopped run keeps holds against the run it came from: the layer, the
/// loads, the tools, every part's pose, the ruts (as they stand at the stop), the ground's
/// wetness and the rain. Called with the run as it stood at the stop (`went_on`, a clone
/// taken before).
fn kept_as_the_run_left_it(document: &World, went_on: &Session, site: &Site) {
    let run = went_on.live().unwrap();
    assert_eq!(document.soil, run.world().soil.clone(), "the layer");
    for id in [site.bucket, site.bed, site.heaped] {
        assert_eq!(
            document.entity(id).and_then(|e| e.load()),
            run.world().entity(id).and_then(|e| e.load()),
            "the load of entity {id}"
        );
        assert_eq!(
            document.entity(id).and_then(|e| e.tool()),
            run.world().entity(id).and_then(|e| e.tool()),
            "the tool of entity {id}"
        );
    }
    // Where every part stands and how it is turned: the ring partway round, the body that
    // spills tipped, the dumper settled into its ruts.
    let pose = |world: &gamecraft_world::World, id| {
        world
            .entity(id)
            .map(|e| (e.position, e.rotation_y_deg, e.pitch_deg, e.roll_deg))
    };
    for id in [
        site.slew,
        site.upper,
        site.boom,
        site.stick,
        site.bucket,
        site.truck,
        site.bed,
        site.heaped,
    ] {
        assert_eq!(
            pose(document, id),
            pose(run.world(), id),
            "the pose of entity {id}"
        );
    }
    let tipped = document.entity(site.heaped).map_or(0.0, |e| e.pitch_deg);
    assert!(
        tipped < -32.0,
        "the body that spills is not tipped past the repose in the kept document: {tipped}"
    );
    let ring = document
        .entity(site.upper)
        .map_or(0.0, |e| e.rotation_y_deg);
    assert!(
        0.0 < ring && ring < RING_SECOND_DEG,
        "the ring is not partway round in the kept document: {ring}"
    );
    let cells = document
        .deformation
        .as_ref()
        .expect("the kept document has the layer of ruts")
        .cells
        .iter()
        .map(|kept| (kept.cell, kept.depth_m, kept.pressure_pa))
        .collect::<Vec<_>>();
    assert_eq!(cells, save_site::ruts(went_on), "the ruts as they stand");
    assert_eq!(
        document.environment.wetness,
        run.world().environment.wetness,
        "the ground's wetness"
    );
    assert_eq!(
        document.environment.rain,
        run.world().environment.rain,
        "the rain"
    );
    assert_eq!(document.environment.rain, RAIN_HEAVIER);
    // The weather and the clock whole: the time the run stopped at is the document's.
    assert_eq!(
        &document.environment,
        &run.world().environment,
        "the environment"
    );
}

/// Stops `site` keeping the result, and gives the document it kept, read back from its
/// text: which is the text again when written a second time.
fn kept_document(site: &mut Site) -> (World, String) {
    let stopped = save_site::run(&mut site.session, "sim.stop", &json!({"keep": true})).unwrap();
    assert_eq!(
        stopped,
        json!({"tick": SAVE_TICK, "kept": true}),
        "{stopped}"
    );
    let text = site.session.document().to_json().unwrap();
    let document = World::from_json(&text).unwrap();
    assert_eq!(
        document.to_json().unwrap(),
        text,
        "the document does not round-trip"
    );
    assert!(!site.session.is_playing());
    (document, text)
}

/// Starts a new run of a kept document and gives it the order the site was given: the ring
/// swinging. A kept document holds no input, so the orders are the host's to send again.
fn fresh_run(document: World, site: &Site) -> Session {
    let mut fresh = Session::new(document);
    save_site::run(&mut fresh, "sim.start", &json!({})).unwrap();
    save_site::run(
        &mut fresh,
        "sim.input",
        &json!({"entity": site.slew, "targets": {site.upper.to_string(): 60.0}}),
    )
    .unwrap();
    fresh
}

#[test]
fn a_kept_site_is_a_document_that_round_trips_and_reads_as_the_run_left_it() {
    let mut site = playing().unwrap();
    let went_on = site.session.clone();
    let (document, text) = kept_document(&mut site);
    kept_as_the_run_left_it(&document, &went_on, &site);

    // A new run from the document, at its first tick: the ground is as the run left it.
    let mut fresh = fresh_run(document, &site);
    assert_eq!(save_site::state(&fresh).unwrap().0, 0);
    assert_eq!(
        save_site::layer(&fresh),
        save_site::layer(&went_on),
        "the layer"
    );
    assert_eq!(
        save_site::ruts(&fresh),
        save_site::ruts(&went_on),
        "the ruts"
    );
    assert_eq!(
        save_site::loads(&fresh, &site),
        save_site::loads(&went_on, &site)
    );
    assert_eq!(
        fresh.live().unwrap().world().environment.wetness,
        went_on.live().unwrap().world().environment.wetness
    );
    conserved(&fresh, &site, "the new run at its first tick");
    // The document of the new run, kept again at once, is the same document.
    save_site::run(&mut fresh, "sim.stop", &json!({"keep": true})).unwrap();
    let again = fresh.document().to_json().unwrap();
    assert_eq!(
        again, text,
        "a keep of a run that did nothing moved the document"
    );
}

#[test]
fn a_kept_site_goes_on_and_loses_no_ground() {
    let mut site = playing().unwrap();
    let mut went_on = site.session.clone();
    let (document, text) = kept_document(&mut site);
    let mut fresh = fresh_run(document, &site);
    // Both play on under the same orders, the copy from its tick 0.
    for k in 1..=PLAY_ON_TICKS {
        if k == OPEN_BUCKET_AFTER {
            open_bucket(&mut went_on, &site);
            open_bucket(&mut fresh, &site);
        }
        save_site::step(&mut went_on, 1, false).unwrap();
        save_site::step(&mut fresh, 1, false).unwrap();
        conserved(&went_on, &site, &format!("the run, tick {}", SAVE_TICK + k));
        conserved(&fresh, &site, &format!("the new run, tick {k}"));
    }
    // The job is done in both: the bucket empty, the spill's heap on the ground and the
    // cubic metre the walls hold kept, the dumper's load untouched.
    for session in [&went_on, &fresh] {
        let loads = save_site::loads(session, &site);
        assert_eq!(loads[0], 0.0, "the bucket did not dump: {loads:?}");
        assert!(
            (loads[1] - BED_LOAD_M3).abs() < 1e-12 && (loads[2] - HEAPED_STRUCK_M3).abs() < 1e-9,
            "what the tools carry at the end: {loads:?}"
        );
    }
    let (fill_run, carried_run) = save_site::sand(&went_on, &site).unwrap();
    let (fill_new, carried_new) = save_site::sand(&fresh, &site).unwrap();
    assert!((fill_run - fill_new).abs() < 1e-9 && (carried_run - carried_new).abs() < 1e-9);
    assert!(
        fresh.live().unwrap().problems().is_empty(),
        "the new run's problems: {:?}",
        fresh.live().unwrap().problems()
    );
    // Where the two differ is what only a run holds and a keep drops (the tick, the
    // velocities, an actuator's way to its target, a spill's rate): said once, here, so
    // the difference is seen to be that and not a loss.
    let layer_run = save_site::layer(&went_on).unwrap();
    let layer_new = save_site::layer(&fresh).unwrap();
    let samples = |layer: &gamecraft_world::SoilLayer| -> usize { layer.iter().count() };
    eprintln!(
        "kept site played on: the layer has {} samples in the run and {} in the new run; \
         {} on the ground in both; the layers {}",
        samples(&layer_run),
        samples(&layer_new),
        fill_run,
        if layer_run == layer_new {
            "are the same"
        } else {
            "differ"
        }
    );
    // A second keep of the new run round-trips too.
    save_site::run(&mut fresh, "sim.stop", &json!({"keep": true})).unwrap();
    let twice = fresh.document().to_json().unwrap();
    assert_eq!(World::from_json(&twice).unwrap().to_json().unwrap(), twice);
    assert_ne!(twice, text, "the job went on: the document moved");
}

#[test]
fn a_rut_keeps_how_fast_it_springs_back_over_a_keep() {
    // Snow springs back twice as fast as mud. The dumper drives out of the ruts it pressed
    // and stops; the run is kept; a new run of the kept document goes on with the same
    // input. Ten seconds on, the ruts the dumper left behind have sprung back as far in the
    // new run as in the run it came from.
    //
    // The cells it stands in at the stop are left out. There a wheel may press its cell to
    // the rut it remembers rolling into, and its dynamics are its own; a run holds both and
    // a keep starts the wheels afresh, as it starts the bodies at rest (`docs/design/physics.md`,
    // *Who owns the poses*). A checkpoint keeps them (the hash test above). Measured on
    // 2026-12-21: 0.004 m in the one cell where a braked rear wheel stood, and in the 18
    // cells it had left the same depths to 2e-18 m (0.08660699073455626 m over them in both;
    // before the rut kept its recovery: 0.2125 m in the run and 0.3585 m in the new run).
    const DRIVE_TICKS: u64 = 150;
    const STOP_TICKS: u64 = 450;
    const ON_TICKS: u64 = 600;
    /// Clear of the wheels the dumper stands in at the stop (its rear axle 1.6 m behind it).
    const CLEAR_OF_THE_WHEELS_M: f64 = 2.5;
    /// A cell's depth in the two runs is the same sum taken in another order (the run: what
    /// was written less the recovery of 1200 ticks; the new run: what was kept less that of
    /// 600), so they differ in the last digits only: 2e-18 m measured.
    const ALIKE_M: f64 = 1e-12;
    let mut site = save_site::site_on("snow").unwrap();
    site.start().unwrap();
    let dumper = |session: &mut Session, throttle: f64, brake: f64| {
        save_site::run(
            session,
            "sim.input",
            &json!({"entity": site.truck, "throttle": throttle, "brake": brake}),
        )
        .unwrap();
    };
    dumper(&mut site.session, 1.0, 0.0);
    save_site::step(&mut site.session, DRIVE_TICKS, false).unwrap();
    dumper(&mut site.session, 0.0, 1.0);
    save_site::step(&mut site.session, STOP_TICKS, false).unwrap();
    // The ruts the dumper left behind it, cell by cell: from clear of the wheels it stands
    // in at the stop on.
    let stopped_at = site
        .session
        .live()
        .unwrap()
        .world()
        .entity(site.truck)
        .map_or(0.0, |e| e.position[2]);
    let left_from = stopped_at + CLEAR_OF_THE_WHEELS_M;
    let depths = |session: &Session| -> BTreeMap<[i64; 2], f64> {
        save_site::ruts(session)
            .into_iter()
            .filter(|(cell, _, _)| {
                cell[1] as f64 * gamecraft_world::limits::RUT_CELL_M >= left_from
            })
            .map(|(cell, depth_m, _)| (cell, depth_m))
            .collect()
    };
    let left: f64 = depths(&site.session).values().sum();
    assert!(
        left > 0.0,
        "no rut was left behind the dumper, beyond z {left_from}: {:?}",
        save_site::ruts(&site.session)
    );
    let mut went_on = site.session.clone();
    save_site::run(&mut site.session, "sim.stop", &json!({"keep": true})).unwrap();
    let text = site.session.document().to_json().unwrap();
    let mut fresh = Session::new(World::from_json(&text).unwrap());
    save_site::run(&mut fresh, "sim.start", &json!({})).unwrap();
    dumper(&mut fresh, 0.0, 1.0);
    assert_eq!(
        depths(&fresh).values().sum::<f64>(),
        left,
        "the kept ruts are not as the run left them"
    );
    save_site::step(&mut went_on, ON_TICKS, false).unwrap();
    save_site::step(&mut fresh, ON_TICKS, false).unwrap();
    let run = depths(&went_on);
    let new = depths(&fresh);
    let mut cells: Vec<[i64; 2]> = run.keys().chain(new.keys()).copied().collect();
    cells.sort();
    cells.dedup();
    let differing: Vec<String> = cells
        .iter()
        .filter(|cell| {
            let depth = |cells: &BTreeMap<[i64; 2], f64>| cells.get(*cell).copied().unwrap_or(0.0);
            (depth(&run) - depth(&new)).abs() > ALIKE_M
        })
        .map(|cell| {
            format!(
                "{cell:?}: {} in the run, {} in the new run",
                run.get(cell).map_or(0.0, |d| *d),
                new.get(cell).map_or(0.0, |d| *d)
            )
        })
        .collect();
    let sum = |cells: &BTreeMap<[i64; 2], f64>| cells.values().sum::<f64>();
    assert!(
        differing.is_empty(),
        "after {ON_TICKS} ticks the ruts the dumper left (z from {left_from} m; it stopped \
         at z {stopped_at}) differ, {} cells in the run and {} in the new run: \
         {} m in the run and {} m in the new run.\n{}",
        run.len(),
        new.len(),
        sum(&run),
        sum(&new),
        differing.join("\n")
    );
}
