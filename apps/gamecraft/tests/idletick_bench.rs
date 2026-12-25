//! A measurement, not a gate: what the tick of a world in which nothing happens costs, and
//! what it asks. The project of the frame asks bench filled to 14 000 entities, nobody at
//! the keys, no window and no GPU: the game's frame of a sixtieth of a second (one tick),
//! many times. It says the time a tick, the walks over the entities by place, and with
//! `--features profile` the simulation's and the session's stages between their marks.
//!
//! `cargo test -p gamecraft --test idletick_bench --features profile -- --ignored --nocapture`
//!
//! With `IDLETICK_SPIN_S` set it then goes on ticking for that many seconds, after writing
//! its process id to the file `IDLETICK_PID` names, so that a sampler outside can look at
//! where it stands.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::{Game, Start};
use serde_json::json;
use std::path::Path;
use std::time::Instant;

/// Entities the world holds when the ticks are measured.
const ENTITIES: usize = 14_000;
/// Ticks of a measured stretch.
const TICKS: u32 = 600;
const FRAME_S: f64 = 1.0 / 60.0;

thread_local! {
    /// When the stage being timed began: the mark before, or the game's frame.
    static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// The project filled to [`ENTITIES`] entities with boxes, playing, settled.
fn town() -> Game {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let start = Start {
        menu: false,
        ..Start::default()
    };
    let mut game = Game::from_project(&root.join("examples/spoilbank"), &start).unwrap();
    game.session_mut()
        .run("var.set", &json!({"name": "phase", "value": 1}))
        .unwrap();
    let have = game.session().current_world().entities().count();
    let shape = serde_json::to_value(gamecraft_world::Component::Shape(
        gamecraft_world::Shape::default(),
    ))
    .unwrap();
    for i in 0..ENTITIES.saturating_sub(have) {
        game.session_mut()
            .run(
                "entity.add",
                &json!({
                    "position": [
                        150.0 + (i % 120) as f64 * 3.0,
                        0.0,
                        150.0 + (i / 120) as f64 * 3.0
                    ],
                    "components": [shape.clone()],
                }),
            )
            .unwrap();
    }
    for _ in 0..120 {
        game.frame(FRAME_S);
    }
    game
}

#[test]
#[ignore = "a measurement: run it with --ignored --nocapture"]
fn what_an_idle_tick_asks_on_14k_entities() {
    let mut game = town();
    {
        let world = game.session().current_world();
        let sim = game.session().live().unwrap();
        println!(
            "{} entities, {} characters, {} bodies of the physics, {} scripts, {} triggers, \
             playing: {}",
            world.entities().count(),
            sim.bodies().count(),
            world.entities().filter(|e| e.body().is_some()).count(),
            world.scripts.len(),
            world.triggers.len(),
            game.session().is_playing(),
        );
    }
    // What a tick of this world rewrites: a world at rest rewrites nothing, and what follows
    // the changes (the scene, the index, the ways of the sounds) then has nothing to do.
    {
        let before = game.session().live().unwrap().world().clone();
        game.frame(FRAME_S);
        let now = game.session().live().unwrap().world();
        match now.changes_since(&before) {
            None => println!("  a tick rewrites: every entity must be looked at"),
            Some(changes) => {
                let named: Vec<&str> = changes
                    .changed
                    .iter()
                    .filter_map(|id| now.entity(*id))
                    .filter(|e| e.parent.is_none() && !e.name.is_empty())
                    .map(|e| e.name.as_str())
                    .take(8)
                    .collect();
                println!(
                    "  a tick rewrites {} entities and removes {}; those without a parent: \
                     {named:?}",
                    changes.changed.len(),
                    changes.removed.len(),
                );
            }
        }
    }
    #[cfg(feature = "profile")]
    let stages = {
        use std::cell::RefCell;
        use std::collections::BTreeMap;
        use std::rc::Rc;
        let stages: Rc<RefCell<BTreeMap<&'static str, (f64, u64)>>> = Rc::default();
        let kept = Rc::clone(&stages);
        gamecraft_sim::profile::set_hook(Some(Box::new(move |stage| {
            let took = LAST.with(|last| {
                let took = last
                    .get()
                    .map_or(0.0, |at| at.elapsed().as_secs_f64() * 1e3);
                last.set(Some(Instant::now()));
                took
            });
            let mut kept = kept.borrow_mut();
            let entry = kept.entry(stage).or_default();
            entry.0 += took;
            entry.1 += 1;
        })));
        stages
    };
    let places = gamecraft_world::entity_walk_places();
    let diffs = gamecraft_world::entity_diffs();
    let ways = gamecraft_sim::sound::ways_measured();
    let mut ticks = 0_u32;
    let mut after_last_mark = 0.0_f64;
    let mut each = Vec::with_capacity(TICKS as usize);
    let clock = Instant::now();
    for _ in 0..TICKS {
        let started = Instant::now();
        LAST.with(|last| last.set(Some(started)));
        ticks += game.frame(FRAME_S);
        // What the game's frame did after the last mark of the step.
        after_last_mark += LAST.with(|last| {
            last.get()
                .map_or(0.0, |at| at.elapsed().as_secs_f64() * 1e3)
        });
        each.push(started.elapsed().as_secs_f64() * 1e3);
    }
    let whole = clock.elapsed().as_secs_f64() * 1e3;
    #[cfg(feature = "profile")]
    gamecraft_sim::profile::set_hook(None);
    each.sort_by(f64::total_cmp);
    let n = f64::from(TICKS);
    println!(
        "== {TICKS} frames of a sixtieth, {ticks} ticks: {:.4} ms a frame (median {:.4}, \
         least {:.4}, most {:.4})",
        whole / n,
        each[each.len() / 2],
        each[0],
        each[each.len() - 1],
    );
    println!(
        "  entries the stores' diffs looked at: {:.1} a frame",
        (gamecraft_world::entity_diffs() - diffs) as f64 / n
    );
    println!(
        "  ways of the lasting sounds measured through the world: {:.2} a frame",
        (gamecraft_sim::sound::ways_measured() - ways) as f64 / n
    );
    let walked = gamecraft_world::entity_walk_places_since(&places);
    println!(
        "  walks over the entities: {:.2} a frame",
        walked.values().sum::<u64>() as f64 / n
    );
    for (place, count) in &walked {
        println!("    {count} in the stretch at {place}");
    }
    #[cfg(feature = "profile")]
    {
        let stages = stages.borrow();
        let mut rows: Vec<(&str, f64, u64)> = stages
            .iter()
            .map(|(stage, (ms, marks))| (*stage, *ms, *marks))
            .collect();
        rows.push((
            "(the game's frame after the step's last mark)",
            after_last_mark,
            0,
        ));
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        println!("  by stage (the first mark of a frame ends the game's work before the step):");
        for (stage, ms, marks) in rows {
            println!(
                "    {:8.4} ms {:5.1} %  {stage} ({:.1} marks a frame)",
                ms / n,
                100.0 * ms / whole,
                marks as f64 / n
            );
        }
    }
    #[cfg(not(feature = "profile"))]
    let _ = after_last_mark;
    // For a sampler outside: go on ticking while it looks.
    if let Some(seconds) = std::env::var("IDLETICK_SPIN_S")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
    {
        if let Ok(file) = std::env::var("IDLETICK_PID") {
            std::fs::write(file, std::process::id().to_string()).unwrap();
        }
        let clock = Instant::now();
        let mut spun = 0_u64;
        while clock.elapsed().as_secs_f64() < seconds {
            game.frame(FRAME_S);
            spun += 1;
        }
        println!("  spun {spun} more frames for the sampler");
    }
}
