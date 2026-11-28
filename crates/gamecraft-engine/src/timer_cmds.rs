//! Timers of a scenario (`docs/design/scenarios.md`): `timer.add` and `timer.remove` change
//! the world's timers, which are scenario data like objectives; `timer.start` and
//! `timer.stop` work on the running simulation. A started timer counts down from its
//! `duration_s` and a `timer` event happens when it reaches zero, for triggers that wait for
//! it; where a timer stands is listed by `sim.state`, `gm.overview` and `scenario.inspect`.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::scenario_cmds::{list_or, probe};
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, param, spec};
use gamecraft_sim::{DT, Sim, TimerRun};
use gamecraft_world::{Timer, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: start_spec,
        handler: Handler::Play(start),
    },
    Registration {
        spec: stop_spec,
        handler: Handler::Play(stop),
    },
];

fn add_spec() -> CommandSpec {
    spec(
        "timer.add",
        "Add Timer",
        "Adds a timer to the scenario, at the end of the list: a named countdown of \
         `duration_s` that timer.start starts while playing. A `timer` event happens each time \
         it runs down to zero, for triggers that wait for it. Works on the running world too.",
        vec![
            param(
                "id",
                T::String,
                "Its id, unique among the timers, at most 200 characters.",
            )
            .required(),
            param(
                "duration_s",
                T::Number,
                "How long it counts each time it is started, above 0 and at most 86400.",
            )
            .unit("s")
            .required(),
        ],
        "{id, duration_s}",
        json!({"id": "bell", "duration_s": 30}),
    )
}

fn required_id<'a>(p: &Params<'a>, name: &str) -> Result<&'a str, CommandError> {
    p.str(name)?
        .ok_or_else(|| bad(format!("missing `{name}` (string)")))
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = required_id(&p, "id")?;
    let duration_s = p
        .f64("duration_s")?
        .ok_or_else(|| bad("missing `duration_s` (number of seconds)"))?;
    let timer = Timer {
        id: id.to_string(),
        duration_s,
    };
    let checked = timer.clone();
    probe(|w| w.timers.push(checked))?;
    if edit.world.timer(id).is_some() {
        return Err(failed(format!(
            "a timer with the id \"{}\" exists; remove it with timer.remove or give another id",
            excerpt(id)
        )));
    }
    edit.world.timers.push(timer);
    Ok(json!({"id": id, "duration_s": duration_s}))
}

fn remove_spec() -> CommandSpec {
    spec(
        "timer.remove",
        "Remove Timer",
        "Removes a timer. A countdown it was running stops without an event.",
        vec![param("id", T::String, "The timer's id.").required()],
        "null",
        json!({"id": "chime"}),
    )
}

fn no_timer(world: &World, id: &str) -> CommandError {
    let ids: Vec<&str> = world.timers.iter().map(|t| t.id.as_str()).collect();
    let hint = if ids.is_empty() {
        String::new()
    } else {
        "; add one with timer.add".to_string()
    };
    failed(format!(
        "no timer has the id \"{}\"; the timers are: {}{hint}",
        excerpt(id),
        list_or(ids, "none (add one with timer.add)")
    ))
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = required_id(&p, "id")?;
    let Some(index) = edit.world.timers.iter().position(|t| t.id == id) else {
        return Err(no_timer(&edit.world, id));
    };
    edit.world.timers.remove(index);
    Ok(Value::Null)
}

fn start_spec() -> CommandSpec {
    spec(
        "timer.start",
        "Start Timer",
        "Starts the timer again from its whole duration: it counts down while the simulation \
         steps and a `timer` event happens when it reaches zero. A running timer starts over; \
         an elapsed or stopped one runs again. Its countdown is part of the state and of the \
         journal, and is not kept by sim.stop. Only while playing.",
        vec![param("id", T::String, "The timer's id.").required()],
        "{id, state: \"running\", remaining_s, ends_at_s}",
        json!({"id": "chime"}),
    )
    .play()
}

fn stop_spec() -> CommandSpec {
    spec(
        "timer.stop",
        "Stop Timer",
        "Stops the timer: it counts no longer and gives no event; `timer.start` runs it again. \
         Stopping a timer that does not run changes nothing. A trigger may stop a timer when \
         what it threatened is no longer possible.",
        vec![param("id", T::String, "The timer's id.").required()],
        "{id, state: \"idle\", remaining_s: null}",
        json!({"id": "chime"}),
    )
    .play()
}

/// The running simulation, or why a timer cannot be started or stopped now.
fn playing(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session.live_mut().ok_or_else(|| {
        failed("no simulation is running; timers count while playing; start one with sim.start")
    })
}

/// The seconds from `tick` to `ends_tick`, as [`Sim::time_s`] counts them.
fn seconds(ends_tick: u64, tick: u64) -> f64 {
    ends_tick.saturating_sub(tick) as f64 * DT
}

/// The answer of `timer.start`: `{id, state, remaining_s, ends_at_s}`.
fn started(timer: &Timer, ends_tick: u64, tick: u64) -> Value {
    json!({
        "id": timer.id,
        "state": "running",
        "remaining_s": seconds(ends_tick, tick),
        "ends_at_s": ends_tick as f64 * DT,
    })
}

fn start(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = required_id(&p, "id")?;
    let sim = playing(session)?;
    if sim.world().timer(id).is_none() {
        return Err(no_timer(sim.world(), id));
    }
    let ends_tick = sim.start_timer(id).map_err(failed)?;
    let tick = sim.tick();
    let Some(timer) = sim.world().timer(id) else {
        return Err(failed(format!("no timer has the id \"{id}\"")));
    };
    Ok(started(timer, ends_tick, tick))
}

fn stop(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = required_id(&p, "id")?;
    let sim = playing(session)?;
    if sim.world().timer(id).is_none() {
        return Err(no_timer(sim.world(), id));
    }
    sim.stop_timer(id).map_err(failed)?;
    Ok(json!({"id": id, "state": "idle", "remaining_s": Value::Null}))
}

/// The timers of `world`, in order, as `sim.state`, `gm.overview` and `scenario.inspect` list
/// them: `{id, duration_s, state, remaining_s}`. While playing `state` is `idle` (never
/// started, or stopped since), `running` or `elapsed`, and `remaining_s` is given for a
/// running one; while editing, when no countdown runs, `state` is null.
pub(crate) fn timers_json(world: &World, sim: Option<&Sim>) -> Value {
    let tick = sim.map_or(0, Sim::tick);
    Value::Array(
        world
            .timers
            .iter()
            .map(|t| {
                let run = sim.and_then(|s| s.timer_run(&t.id));
                let state = match run {
                    _ if sim.is_none() => Value::Null,
                    None => json!("idle"),
                    Some(TimerRun::Running { .. }) => json!("running"),
                    Some(TimerRun::Elapsed) => json!("elapsed"),
                };
                let remaining_s = match run {
                    Some(TimerRun::Running { ends_tick }) => json!(seconds(ends_tick, tick)),
                    _ => Value::Null,
                };
                json!({
                    "id": t.id,
                    "duration_s": t.duration_s,
                    "state": state,
                    "remaining_s": remaining_s,
                })
            })
            .collect(),
    )
}
