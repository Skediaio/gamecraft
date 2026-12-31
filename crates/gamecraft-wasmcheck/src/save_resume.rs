//! Checkpoint continuations, comparing the running hash on every tick.

use crate::{Hashes, hex};
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: &Value) -> Result<Value, String> {
    session.run(command, params).map_err(|e| e.to_string())
}

fn state(session: &Session) -> Result<(u64, u64), String> {
    session
        .live()
        .map(|sim| (sim.tick(), sim.state_hash()))
        .ok_or_else(|| "the simulation stopped during the play".to_owned())
}

pub(crate) fn rewind(session: &mut Session) -> Result<Session, String> {
    let save = run(session, "sim.save", &json!({}))?;
    // Pass through UTF-8 JSON just like a host loading from storage.
    let bytes = serde_json::to_vec(&save).map_err(|e| e.to_string())?;
    let save: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut resumed = Session::new(World::new("fresh session", 0));
    hand_over(session, &mut resumed)?;
    run(&mut resumed, "sim.load", &json!({"save": save}))?;
    compare(session, &resumed)?;
    let saved_again = run(&mut resumed, "sim.save", &json!({}))?;
    if serde_json::to_vec(&saved_again).map_err(|e| e.to_string())? != bytes {
        return Err("saving immediately after loading produced different JSON bytes".into());
    }
    Ok(resumed)
}

/// What a host measured of the models and the ground goes from `from` to `to`, as a host
/// that opened the pack hands it to every session it starts: a save's document does not
/// carry it (derived data), so `sim.load` rebuilds the replay with what the session it runs
/// in holds (`design/save.md`).
fn hand_over(from: &Session, to: &mut Session) -> Result<(), String> {
    let host = from.document();
    to.set_model_bounds(host.all_model_bounds().clone());
    to.set_model_parts(
        host.all_model_parts().clone(),
        host.all_model_part_materials().clone(),
    );
    to.set_model_hulls(host.all_model_hulls().clone());
    to.set_model_meshes(host.all_model_meshes().clone());
    to.set_model_decompositions(host.all_model_decompositions().clone());
    to.set_model_defaults(host.all_model_defaults().clone());
    to.set_model_sockets(host.all_model_sockets().clone());
    to.set_model_holds(host.all_model_held().clone());
    to.set_model_nodes(host.all_model_nodes().clone());
    to.set_model_clips(host.all_model_clips().clone());
    if let Some(tiles) = host.heightmap() {
        to.set_heightmap(tiles.clone()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn compare(uninterrupted: &Session, resumed: &Session) -> Result<(u64, u64), String> {
    let (tick, hash) = state(uninterrupted)?;
    let (resumed_tick, resumed_hash) = state(resumed)?;
    if (tick, hash) != (resumed_tick, resumed_hash) {
        return Err(format!(
            "the uninterrupted run has {hash:016x} at tick {tick}, the resumed run has              {resumed_hash:016x} at tick {resumed_tick}"
        ));
    }
    Ok((tick, hash))
}

pub(crate) fn step_ticks(
    uninterrupted: &mut Session,
    resumed: &mut Session,
    ticks: u64,
    mut record: impl FnMut(u64, u64),
) -> Result<(), String> {
    let one_tick = json!({"ticks": 1, "hash": false});
    for _ in 0..ticks {
        run(uninterrupted, "sim.step", &one_tick)?;
        run(resumed, "sim.step", &one_tick)?;
        let (tick, hash) = compare(uninterrupted, resumed)?;
        record(tick, hash);
    }
    Ok(())
}

fn on_flat_ground() -> Result<Session, String> {
    let mut session = Session::new(World::new("checkpoint", 29));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    Ok(session)
}

/// A round in flight and a falling character when a pending timer script is saved. The
/// continuation is compared after each tick, including the tick the timer fires.
pub(crate) fn scenario(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = on_flat_ground()?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Falling", "position": [5, 15, 0],
            "components": [{"type": "character"}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Gun", "position": [0, 0, 0], "components": [
            {"type": "launcher", "dispersion_mrad": 1.0, "max_flight_s": 2}
        ]}),
    )?;
    run(
        &mut session,
        "timer.add",
        &json!({"id": "bell", "duration_s": 1}),
    )?;
    run(
        &mut session,
        "script.add",
        &json!({"id": "bell-script", "when": {"event": "timer", "timer": "bell"},
            "source": "emit(\"var.set\", #{name: \"bell_rang\", value: true});"}),
    )?;
    run(&mut session, "sim.start", &json!({}))?;
    run(&mut session, "timer.start", &json!({"id": "bell"}))?;
    run(
        &mut session,
        "sim.fire",
        &json!({"entity": "Gun", "pitch_deg": 45}),
    )?;
    run(&mut session, "sim.step", &json!({"ticks": 15}))?;
    let sim = session.live().ok_or("the simulation stopped")?;
    if sim.projectiles().is_empty() {
        return Err("the checkpoint needs a projectile in flight".into());
    }
    if !sim
        .bodies()
        .any(|(_, body)| body.velocity.get(1).is_some_and(|speed| *speed < 0.0))
    {
        return Err("the checkpoint needs a falling character".into());
    }
    if sim.timer_run("bell").is_none() || sim.world().vars.contains_key("bell_rang") {
        return Err("the checkpoint needs a timer still waiting for its script".into());
    }
    let mut resumed = rewind(&mut session)?;
    let (tick, hash) = state(&resumed)?;
    hashes.push((format!("saved at tick {tick}"), hex(hash)));
    step_ticks(&mut session, &mut resumed, 120, |tick, hash| {
        hashes.push((format!("tick {tick}"), hex(hash)));
    })?;
    if resumed.current_world().vars.get("bell_rang") != Some(&gamecraft_world::VarValue::Bool(true))
    {
        return Err("the restored timer did not wake its script".into());
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Trace {
        world: World,
        start: Value,
        commands: Vec<Command>,
        end_tick: u64,
    }

    struct Command {
        id: String,
        params: Value,
        state: (u64, u64),
    }

    thread_local! {
        static TRACES: RefCell<Option<Vec<Trace>>> = const { RefCell::new(None) };
    }

    // Only the native test enables capture. The published scenarios keep their own step sizes
    // and hashes, including the case that compares two separate 60-tick runs.
    pub(crate) fn capture(session: &Session, command: &str, params: &Value) {
        TRACES.with_borrow_mut(|traces| {
            let (Some(traces), Some(sim)) = (traces, session.live()) else {
                return;
            };
            if command == "sim.start" {
                traces.push(Trace {
                    world: session.document().clone(),
                    start: params.clone(),
                    commands: Vec::new(),
                    end_tick: sim.tick(),
                });
            } else if let Some(trace) = traces.last_mut() {
                trace.commands.push(Command {
                    id: command.to_owned(),
                    params: params.clone(),
                    state: (sim.tick(), sim.state_hash()),
                });
                trace.end_tick = sim.tick();
            }
        });
    }

    impl Trace {
        fn compare_midpoint(self) -> Result<(), String> {
            let mut original = Session::new(self.world);
            run(&mut original, "sim.start", &self.start)?;
            let midpoint = self.end_tick / 2;
            let mut resumed = None;
            for command in self.commands {
                let (tick, _) = state(&original)?;
                if command.id == "sim.step" && tick < command.state.0 && midpoint <= command.state.0
                {
                    let before_save = midpoint.saturating_sub(tick);
                    if before_save > 0 {
                        run(&mut original, "sim.step", &json!({"ticks": before_save}))?;
                    }
                    if resumed.is_none() {
                        resumed = Some(rewind(&mut original)?);
                    }
                    let to_end = command.state.0 - state(&original)?.0;
                    if let Some(other) = &mut resumed {
                        step_ticks(&mut original, other, to_end, |_, _| {})?;
                    }
                } else {
                    run(&mut original, &command.id, &command.params)?;
                    if let Some(other) = &mut resumed {
                        run(other, &command.id, &command.params)?;
                        compare(&original, other)?;
                    }
                }
                let actual = state(&original)?;
                if actual != command.state {
                    return Err(format!(
                        "`{}` at tick {} ended with {:016x}, the recorded run had {:016x}",
                        command.id, actual.0, actual.1, command.state.1
                    ));
                }
            }
            if resumed.is_none() {
                return Err("the scenario never reached its checkpoint".into());
            }
            Ok(())
        }
    }

    fn command(session: &mut Session, id: &str, params: Value) -> Value {
        run(session, id, &params).unwrap_or_else(|error| panic!("{id}: {error}"))
    }

    fn entity(session: &mut Session, params: Value) -> gamecraft_world::EntityId {
        let added = command(session, "entity.add", params);
        gamecraft_world::EntityId(added["id"].as_u64().unwrap())
    }

    #[test]
    fn resumed_reload_completes_at_the_same_tick() {
        let mut original = on_flat_ground().unwrap();
        let shooter = entity(
            &mut original,
            json!({"name": "Shooter", "at": [0, 0], "components": [
                {"type": "character"},
                {"type": "launcher", "rate_s": 0.1, "magazine": 1, "reload_s": 1}
            ]}),
        );
        command(&mut original, "sim.start", json!({}));
        command(
            &mut original,
            "sim.fire",
            json!({"entity": shooter, "pitch_deg": 45}),
        );
        command(&mut original, "sim.step", json!({"ticks": 12}));
        let magazine = original.live().unwrap().magazine(shooter).unwrap();
        assert!(magazine.reloading, "{magazine:?}");
        assert_eq!(magazine.left, 0);
        let mut resumed = rewind(&mut original).unwrap();
        step_ticks(&mut original, &mut resumed, 60, |_, _| {}).unwrap();
        let magazine = resumed.live().unwrap().magazine(shooter).unwrap();
        assert!(!magazine.reloading, "{magazine:?}");
        assert_eq!(magazine.left, 1);
    }

    #[test]
    fn resumed_wound_keeps_bleeding() {
        let mut original = on_flat_ground().unwrap();
        let shooter = entity(
            &mut original,
            json!({"name": "Shooter", "position": [0.105, 0, 0], "components": [
                {"type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.00402,
                 "ballistic_coefficient": 135, "dispersion_mrad": 0, "rate_s": 0.1,
                 "magazine": 30, "damage_per_joule": 0.05, "diameter_mm": 5.7,
                 "penetrator": 0.6, "tissue_depth_m": 0.2, "muzzle_height_m": 0.4}
            ]}),
        );
        let target = entity(
            &mut original,
            json!({"name": "Target", "position": [0, 0, -10], "components": [
                {"type": "character"},
                {"type": "health", "max": 1000, "current": 1000,
                 "blood_volume_ml": 5000, "bleed_down_share": 0.05},
                {"type": "hit_zones", "zones": [
                    {"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4,
                     "offset": 0.35, "damage": 0.6, "limb": "leg_right",
                     "bleed_ml_per_min": 2000}
                ]}
            ]}),
        );
        command(&mut original, "sim.start", json!({}));
        command(&mut original, "sim.fire", json!({"entity": shooter}));
        command(&mut original, "sim.step", json!({"ticks": 30}));
        let before = original.live().unwrap().bleeding(target).unwrap();
        let mut resumed = rewind(&mut original).unwrap();
        step_ticks(&mut original, &mut resumed, 60, |_, _| {}).unwrap();
        let after = resumed.live().unwrap().bleeding(target).unwrap();
        assert!(after.lost_ml > before.lost_ml);
    }

    #[test]
    fn resumed_guard_finishes_searching() {
        let mut original = on_flat_ground().unwrap();
        let guard = entity(
            &mut original,
            json!({"name": "Guard", "at": [0, 0], "components": [
                {"type": "character"},
                {"type": "behaviour", "mode": "guard", "team": "red", "search_s": 1}
            ]}),
        );
        let shooter = entity(
            &mut original,
            json!({"name": "Shooter", "at": [0, 100], "components": [
                {"type": "launcher", "sound_range_m": 400, "dispersion_mrad": 0}
            ]}),
        );
        command(&mut original, "sim.start", json!({}));
        command(&mut original, "sim.step", json!({"ticks": 1}));
        command(
            &mut original,
            "sim.fire",
            json!({"entity": shooter, "yaw_deg": 180, "pitch_deg": 30}),
        );
        command(&mut original, "sim.step", json!({"ticks": 1}));
        let searching = |session: &Session| {
            session
                .live()
                .and_then(|sim| sim.brain(guard))
                .is_some_and(|brain| {
                    matches!(brain.state, gamecraft_sim::BrainState::Search { .. })
                })
        };
        assert!(searching(&original));
        let mut resumed = rewind(&mut original).unwrap();
        assert!(searching(&resumed));
        step_ticks(&mut original, &mut resumed, 120, |_, _| {}).unwrap();
        assert!(!searching(&resumed));
    }

    #[test]
    fn every_long_session_scenario_resumes_from_its_midpoint() {
        let mut tested = Vec::new();
        for scenario in crate::SCENARIOS.iter().filter(|s| {
            s.name != "save-resume" && s.name != "save-site" && s.name != "physics-600-ticks"
        }) {
            TRACES.with_borrow_mut(|traces| *traces = Some(Vec::new()));
            let outcome = crate::run_scenario(scenario);
            let traces = TRACES.with_borrow_mut(Option::take).unwrap();
            assert_eq!(outcome.error, None, "{}", scenario.name);
            for trace in traces.into_iter().filter(|trace| trace.end_tick > 100) {
                trace
                    .compare_midpoint()
                    .unwrap_or_else(|error| panic!("{}: {error}", scenario.name));
                tested.push(scenario.name);
            }
        }
        // The standalone physics adapter spike has no session or commands to save.
        assert!(tested.contains(&"bodies-600-ticks"), "{tested:?}");
        assert!(tested.contains(&"lantern-playthrough"), "{tested:?}");
        assert!(tested.contains(&"weapon-kit"), "{tested:?}");
    }
}
