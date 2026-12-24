//! A worked site is saved in the middle of a job and plays on to the hash of the run it came
//! from (`save-site`, 2026-12-21; `docs/design/save.md`, *A site that is saved mid-job*): the
//! engine's own site (`gamecraft-engine/tests/common/save_site.rs`), with a soil layer, a
//! pond in a hollow, a bucket on a hinge chain in motion, a laden dumper in its ruts, rain
//! that grows heavier and a spill in progress, is saved by `sim.save` at its save tick, loaded
//! by `sim.load` into a session that never saw it, and both play on under the same orders,
//! compared at every tick.

use crate::{Hashes, hex};
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

// The engine's site, by path: the same data for the engine's tests, the automation's and this
// scene.
#[path = "../../gamecraft-engine/tests/common/save_site.rs"]
mod common;

use common::{OPEN_BUCKET_AFTER, PLAY_ON_TICKS, SAVE_TICK};

fn run(session: &mut Session, command: &str, params: &Value) -> Result<Value, String> {
    session.run(command, params).map_err(|e| e.to_string())
}

/// The save-site scene: the hash at the save tick, of the loaded copy, and then every second
/// of the play on to its end, with the reads of the end under a name of their own. The scene itself
/// checks that no tick differs, that a save of the copy is the save byte for byte and that the
/// reads at the end are the same (a failure there is the outcome's error); here the bits are
/// pinned.
pub(crate) fn scenario(hashes: &mut Hashes) -> Result<(), String> {
    let mut site = common::site()?;
    site.start()?;
    site.play_to_the_save_tick()?;
    hashes.push((
        format!("tick {SAVE_TICK}"),
        hex(common::state(&site.session)?.1),
    ));
    let mut uninterrupted = site.session.clone();
    let saved = run(&mut site.session, "sim.save", &json!({}))?;
    let bytes = serde_json::to_vec(&saved).map_err(|e| e.to_string())?;
    let back: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut resumed = Session::new(World::new("a fresh session", 0));
    run(&mut resumed, "sim.load", &json!({"save": back}))?;
    let (tick, hash) = common::state(&resumed)?;
    hashes.push((format!("loaded at tick {tick}"), hex(hash)));
    let again = run(&mut resumed, "sim.save", &json!({}))?;
    if serde_json::to_vec(&again).map_err(|e| e.to_string())? != bytes {
        return Err("saving the loaded copy at once gave other bytes".to_owned());
    }
    let mut pushed = 0;
    for k in 1..=PLAY_ON_TICKS {
        if k == OPEN_BUCKET_AFTER {
            for session in [&mut uninterrupted, &mut resumed] {
                common::bucket_opening(session, &site)?;
            }
        }
        common::step(&mut uninterrupted, 1, false)?;
        common::step(&mut resumed, 1, false)?;
        let (tick, hash) = common::state(&uninterrupted)?;
        let (other_tick, other) = common::state(&resumed)?;
        if (tick, hash) != (other_tick, other) {
            return Err(format!(
                "tick {tick}: the run has {hash:016x}, the loaded copy has {other:016x}"
            ));
        }
        if k % 60 == 0 {
            hashes.push((format!("tick {tick}"), hex(hash)));
            pushed += 1;
        }
    }
    if pushed != 7 {
        return Err(format!("{pushed} checkpoints of the play on, not 7"));
    }
    let a = common::reads(&mut uninterrupted, &site)?;
    let b = common::reads(&mut resumed, &site)?;
    if a != b {
        return Err("the run and the loaded copy do not read the same at the end".to_owned());
    }
    hashes.push((
        "the reads at the end".to_owned(),
        crate::hash_text(&a.to_string()),
    ));
    Ok(())
}
