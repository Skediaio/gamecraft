//! What arrives in a running world (`arrivals`; `docs/design/scenarios.md`, *What arrives*).

use crate::scenarios::run;
use crate::{Hashes, hex};
use gamecraft_engine::Session;
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// The tick at which the crate is placed.
const LANDS: u64 = 30;
/// How long the scene plays: longer than a chain of rules may get.
const TICKS: u64 = 90;

/// The arrivals scene: a crate placed while the world plays is filled by a trigger in the next
/// tick, with items that a script answers by placing a marker beside each marker, until the
/// chain of rules is as deep as it may be. The hash of every tick up to the filling, of the end
/// and of every `spawned` event; the scene itself checks that the crate was empty the tick
/// before and full the tick after.
pub(crate) fn scenario(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("arrivals", 5);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut session = Session::new(world);
    for (command, params) in [
        (
            "prefab.add",
            json!({"id": "crate_a", "components": [
                {"type": "tags", "tags": ["arsenal"]},
                {"type": "container", "slots": [{"name": "box"}]}]}),
        ),
        (
            "prefab.add",
            json!({"id": "frag_a", "components": [{"type": "item", "mass_kg": 0.4}]}),
        ),
        (
            "prefab.add",
            json!({"id": "marker_a", "components": [{"type": "tags", "tags": ["mark"]}]}),
        ),
        (
            "trigger.add",
            json!({"id": "fill", "when": {"event": "spawned", "tag": "arsenal"}, "do": [
                {"command": "inventory.spawn", "params": {"prefab": "frag_a", "name": "Grenade 1",
                    "into": {"container": "$target", "slot": "box"}}},
                {"command": "prefab.spawn", "params": {"prefab": "marker_a", "at": [0, 0]}}]}),
        ),
        (
            "script.add",
            json!({"id": "beside", "when": {"event": "spawned", "prefab": "marker_a"}, "source":
                "let p = position($target); \
                 emit(\"prefab.spawn\", #{prefab: event.prefab, at: [p[0] + 0.3, p[2] - 0.7]});"}),
        ),
        ("sim.start", json!({})),
        ("sim.step", json!({"ticks": LANDS})),
    ] {
        run(&mut session, command, &params)?;
    }
    let mut record = |session: &Session| -> Result<(), String> {
        let sim = session.live().ok_or("the simulation stopped")?;
        hashes.push((format!("tick {}", sim.tick()), hex(sim.state_hash())));
        Ok(())
    };
    let placed = run(
        &mut session,
        "prefab.spawn",
        &json!({"prefab": "crate_a", "at": [4, 4]}),
    )?;
    let of_crate = json!({"entity": placed.get("id")});
    record(&session)?;
    let mut said: Vec<Value> = Vec::new();
    let mut held = vec![items(&mut session, &of_crate)?];
    for _ in LANDS..TICKS {
        let answer = run(&mut session, "sim.step", &json!({"ticks": 1}))?;
        let events = answer.get("events").and_then(Value::as_array);
        said.extend(
            events
                .into_iter()
                .flatten()
                .filter(|e| e.get("event").is_some_and(|name| name == "spawned"))
                .cloned(),
        );
        if held.len() == 1 {
            held.push(items(&mut session, &of_crate)?);
            record(&session)?;
        }
    }
    record(&session)?;
    if held != [0, 1] {
        return Err(format!(
            "the crate held {held:?} items before and after the tick"
        ));
    }
    hashes.push(("arrivals".to_owned(), said.len().to_string()));
    hashes.push((
        "what was said of them".to_owned(),
        crate::hash_text(&Value::Array(said).to_string()),
    ));
    Ok(())
}

/// How many items the crate holds.
fn items(session: &mut Session, of: &Value) -> Result<usize, String> {
    let answer = run(session, "inventory.get", of)?;
    answer
        .pointer("/slots/0/items")
        .and_then(Value::as_array)
        .map(Vec::len)
        .ok_or_else(|| format!("no items in {answer}"))
}
