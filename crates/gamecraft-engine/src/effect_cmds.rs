//! The effect commands (`docs/design/effects.md`): `effect.emit`, `effect.burst`,
//! `effect.stop` and `effect.clear` while the world plays, `effect.presets` for the presets
//! there are (the engine's and the packs') and `query.particles` for what a host is drawing. The engine keeps runs of emitters, never particles: a host steps them
//! with VisionCraft's particles when it draws ([`crate::effects`]).

use gamecraft_math::{DQuat, DVec3};
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{Effect, Emission, Emitter};
use serde_json::{Map, Value, json};

use crate::effects::{
    Anchor, EFFECT_DEFAULT_BURST, PARTICLES_PER_RUN, PARTICLES_TOTAL, RUNS_MAX, Run, Source, frame,
};
use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};

pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: emit_spec,
        handler: Handler::Play(emit),
    },
    Registration {
        spec: burst_spec,
        handler: Handler::Play(burst),
    },
    Registration {
        spec: stop_spec,
        handler: Handler::Play(stop),
    },
    Registration {
        spec: clear_spec,
        handler: Handler::Play(clear),
    },
    Registration {
        spec: presets_spec,
        handler: Handler::Query(presets),
    },
    Registration {
        spec: particles_spec,
        handler: Handler::Query(particles),
    },
];

const EMITTER_DOC: &str = "The emitter, as the file format writes an effect: `preset` (smoke, \
     dust, sparks, splash, or one a pack gives in its effects.json: effect.presets lists them; \
     default smoke) with any field of the emitter over it (`count`, \
     `per_s`, `duration_s`, `lifetime_s`, `speed_mps`, `spread_deg`, `direction`, `shape`, \
     `radius_m`, `box_m`, `angle_deg`, `gravity`, `drag`, `wind`, `size_m`, `color`, \
     `spin_degps`, `blend`, `sprite`, `lit`, `seed`, `offset_m`), each checked as a \
     component's is";

const PLACE_DOC: &str = "Where it stands: give `entity` to follow an entity (a camp fire on a \
     cart goes with the cart; the emitter's `offset_m` is from the entity's origin, in its \
     frame), or `at` for a place in the world";

fn emit_spec() -> CommandSpec {
    spec(
        "effect.emit",
        "Emit Effect",
        &format!(
            "Starts an emitter while the world plays: particles come out at a rate (`per_s`, or \
             the preset's) from `entity` (following it) or `at`, until `duration_s` has passed, \
             effect.stop ends it or the simulation stops; what its preset and fields look like \
             is in the presets (smoke, dust, sparks, splash). A trigger's `do`, a script or a \
             game master may start it. Nothing of it is in the state hash (it follows from the \
             commands, which a journal replays). A host draws the particles with its own \
             stepper (VisionCraft's), so a picture shows them from the tick they started. At \
             most {RUNS_MAX} effects play at once and {PARTICLES_TOTAL} particles are alive over \
             all of them: a run that asks for more than there is room for is cut, and the \
             answer's `capped` says so. Only while the world plays."
        ),
        vec![
            param("emitter", T::Object, EMITTER_DOC).required(),
            param("entity", T::Entity, PLACE_DOC),
            param("at", T::Point3, PLACE_DOC).unit("m"),
            param(
                "yaw_deg",
                T::Number,
                "Turns the emitter's frame about its up, counter-clockwise seen from above, \
                 over the turn of `entity`; 0 to 360. Default 0.",
            )
            .unit("deg")
            .default(json!(0)),
            param(
                "duration_s",
                T::Number,
                "How long it lets particles out, seconds, above 0; left out: until it is \
                 stopped.",
            )
            .unit("s"),
        ],
        "{id, tick, start_s, emission: {per_s}, particles, capped?}",
        json!({"emitter": {"preset": "smoke", "per_s": 6}, "at": [6, 0, -4]}),
    )
    .play()
}

fn burst_spec() -> CommandSpec {
    spec(
        "effect.burst",
        "Burst Effect",
        &format!(
            "Lets out one burst of particles while the world plays, from `entity` or `at`: \
             `emitter.count` particles at once (default: the preset's own count, {EFFECT_DEFAULT_BURST} \
             for smoke), in the direction and at the speed of the preset. A burst is over \
             once its last particle lived its lifetime; effect.clear forgets it. A trigger's \
             `do`, a script or a game master may run it. Nothing of it is in the state hash. \
             Cut to the room there is, as effect.emit is, and `capped` says so. Only while the \
             world plays."
        ),
        vec![
            param("emitter", T::Object, EMITTER_DOC).required(),
            param("entity", T::Entity, PLACE_DOC),
            param("at", T::Point3, PLACE_DOC).unit("m"),
            param(
                "yaw_deg",
                T::Number,
                "Turns the emitter's frame about its up, counter-clockwise seen from above, \
                 over the turn of `entity`; 0 to 360. Default 0.",
            )
            .unit("deg")
            .default(json!(0)),
        ],
        "{id, tick, start_s, emission: {count}, particles, capped?}",
        json!({"emitter": {"preset": "sparks", "count": 24}, "at": [6, 0.5, -4]}),
    )
    .play()
}

fn stop_spec() -> CommandSpec {
    spec(
        "effect.stop",
        "Stop Effect",
        "Stops letting particles out the emitter with id `id` (as effect.emit answered), or \
         every emitter a command started (`effect.stop` with no id, as a trigger's `do` runs \
         it when a fire goes out): what is already in the air lives out its lifetime. A burst \
         cannot be stopped (it is over the tick it starts). Only while the world plays.",
        vec![param(
            "id",
            T::Integer,
            "The run to stop, as effect.emit answered it; left out: every run a command \
             started.",
        )],
        "{stopped: [id]} (with `id`) | {stopped: count} (every run a command started); both \
         with `runs` and `particles` left",
        json!({"id": 1}),
    )
    .play()
}

fn clear_spec() -> CommandSpec {
    spec(
        "effect.clear",
        "Clear Effects",
        "Forgets the run with id `id`, or with no id every run: its particles are not drawn \
             from the next picture on (the standing emitters of the world's entities and the \
             dust of wheels start again at the next tick, so `effect.clear` with no id is a \
             way to start every effect over). Only while the world plays.",
        vec![param(
            "id",
            T::Integer,
            "The run to forget, as effect.emit answered it; left out: every run.",
        )],
        "{cleared, runs, particles}",
        json!({"id": 1}),
    )
    .play()
}

fn presets_spec() -> CommandSpec {
    spec(
        "effect.presets",
        "Effect Presets",
        "The effect presets there are: the engine's four (smoke, dust, sparks, splash) and \
         those of the open project's packs (their effects.json, layered by id: a pack's of the \
         id of an earlier one's, or of one of the engine's own, stands in its place), in the \
         engine's order and then by id. Each with the emitter whole, as a picture draws it \
         when nothing is given over it, and where it comes from. A component, a material and \
         effect.emit and effect.burst name one by `preset`.",
        vec![],
        "{presets: [{id, origin, emitter}]}",
        json!({}),
    )
    .query()
}

fn particles_spec() -> CommandSpec {
    spec(
        "query.particles",
        "Query Particles",
        &format!(
            "What a host is drawing: with `id`, that run; with `preset`, the emitter of a \
             preset (the engine's or a pack's) as a picture draws it (`emitter` gives fields \
             over it); with neither, \
             every run playing with what it asks of the caps ({PARTICLES_PER_RUN} particles in a \
             run, {PARTICLES_TOTAL} over all, {RUNS_MAX} runs), and the runs a cap refused. The \
             runs start and stop with the simulation; nothing of them is in the state hash."
        ),
        vec![
            param(
                "id",
                T::Integer,
                "The run to show, as effect.emit answered it.",
            ),
            param(
                "preset",
                T::String,
                "The name of a preset (the engine's smoke, dust, sparks, splash, or one a pack \
                 gives: effect.presets lists them) to show the emitter of.",
            ),
            param(
                "emitter",
                T::Object,
                "Fields over the preset, as effect.emit takes them.",
            ),
        ],
        "{playing, tick, particles, capacity: {per_run, total, runs}, dropped, runs: [{id, \
         start_s, stop_s?, emitting, over, source, entity?, particles, at?, origins, capped?, \
         emitter}]} | {run: {...} | null} (with `id`) | {preset, origin, emitter} (with \
         `preset`)",
        json!({}),
    )
    .query()
}

/// The emitter of an `emitter` parameter: the file format's effect, checked as a component's
/// is over the presets the world has (the engine's and the packs'), resolved over its preset;
/// it may not be `none`.
fn emitter_of(session: &Session, p: &Params<'_>) -> Result<Emitter, CommandError> {
    let value = p
        .value("emitter")
        .ok_or_else(|| bad("missing `emitter` (the effect as the file format writes it)"))?;
    let effect: Effect = serde_json::from_value(value.clone())
        .map_err(|e| bad(format!("`emitter` is not an effect: {e}")))?;
    let world = session.current_world();
    checked(world.check_effect(&effect, "emitter"))?;
    checked(world.resolve_effect(&effect))?.ok_or_else(|| {
        let names: Vec<String> = world
            .effect_presets()
            .iter()
            .map(|p| p.id.clone())
            .collect();
        bad(format!(
            "`emitter.preset` is \"none\"; name a preset: {}",
            names.join(", ")
        ))
    })
}

/// What the world says of an `emitter`, as a command says it: the field in backticks
/// (`` `emitter.preset` is "fire"; it must name a preset: ... ``).
fn checked<T>(result: Result<T, gamecraft_world::WorldError>) -> Result<T, CommandError> {
    result.map_err(|e| match e {
        gamecraft_world::WorldError::Invalid {
            field,
            value,
            expected,
            ..
        } => bad(format!("`{field}` is {value}; {expected}")),
        other => failed(other),
    })
}

/// Where the emitter stands and how it is turned.
fn place(
    session: &Session,
    p: &Params<'_>,
    emitter: &Emitter,
) -> Result<(Anchor, [f64; 3], [f64; 4]), CommandError> {
    let world = session.current_world();
    let entity = p.entity_named("entity", world)?;
    let at = p.point3("at")?;
    let yaw = p.f64("yaw_deg")?.unwrap_or(0.0);
    if !yaw.is_finite() {
        return Err(bad(format!(
            "`yaw_deg` is {yaw}; it must be a finite number of degrees"
        )));
    }
    match (entity, at) {
        (Some(_), Some(_)) => Err(bad("give `entity` or `at`, not both")),
        (Some(entity), None) => {
            let Some(e) = world.entity(entity) else {
                return Err(failed(format!(
                    "`entity`: no entity has the id {}; refer to an entity named \"{0}\" with the \
                     string \"{0}\"",
                    entity.0
                )));
            };
            let rotation = e.orientation().quaternion()
                * DQuat::from_rotation_y(gamecraft_math::deg_to_rad(yaw));
            let position =
                DVec3::from_array(e.position) + rotation * DVec3::from_array(emitter.offset_m);
            Ok((
                Anchor::Entity {
                    entity,
                    offset_m: emitter.offset_m,
                },
                position.to_array(),
                rotation.to_array(),
            ))
        }
        (None, Some(at)) => {
            if !at.iter().all(|c| c.is_finite()) {
                return Err(bad(format!(
                    "`at` is {:?}; each of x, y and z must be a finite number of metres",
                    at
                )));
            }
            let rotation = frame(emitter.direction, yaw);
            let position = DVec3::from_array(at)
                + DQuat::from_array(rotation) * DVec3::from_array(emitter.offset_m);
            Ok((
                Anchor::Free {
                    position: position.to_array(),
                    rotation,
                },
                position.to_array(),
                rotation,
            ))
        }
        (None, None) => Err(bad("missing `entity` (id or name) or `at` ([x, y, z])")),
    }
}

fn tick_of(session: &Session) -> Result<u64, CommandError> {
    session.live().map(Sim::tick).ok_or_else(not_playing)
}

fn not_playing() -> CommandError {
    failed("no simulation is running: effects play while the world plays; start one with sim.start")
}

/// Starts a run and answers with it.
fn start_run(session: &mut Session, run: Run) -> Result<Value, CommandError> {
    let tick = tick_of(session)?;
    let notes = session.play_mut().effects.push(run, tick).map_err(failed)?;
    let Some(run) = session.effects().runs().last() else {
        return Err(failed("the effect could not be started"));
    };
    Ok(run_json(run, tick, &notes))
}

/// What a run says about itself, with what it lets out; `notes` are the cuts its start made.
fn run_json(run: &Run, tick: u64, notes: &[String]) -> Value {
    let emission = match run.emitter.emission {
        Emission::Burst { count } => json!({ "count": count }),
        Emission::Rate { per_s } => json!({ "per_s": per_s }),
    };
    let mut answer = run_json_full(run, tick);
    if let Value::Object(map) = &mut answer {
        map.insert("emission".into(), emission);
        if let Some(note) = run.capped.as_ref().or(notes.first()) {
            map.insert("capped".into(), json!(note));
        }
    }
    answer
}

/// A run as `query.particles` shows it.
fn run_json_full(run: &Run, tick: u64) -> Value {
    let mut row = Map::new();
    row.insert("id".into(), json!(run.id));
    row.insert("start_s".into(), json!(run.start_tick as f64 * DT));
    row.insert("emitting".into(), json!(run.emitting_at(tick)));
    row.insert("over".into(), json!(run.over_at(tick)));
    row.insert("source".into(), json!(run.source.name()));
    row.insert("particles".into(), json!(run.demand()));
    row.insert("origins".into(), json!(run.origins.len()));
    // Where it stands (its last origin): where a hit, a splash or a glancing round put it.
    if let Some(origin) = run.origins.last() {
        row.insert("at".into(), json!(origin.position));
    }
    row.insert("emitter".into(), json!(run.emitter));
    if let Some(stop) = run.end_tick() {
        row.insert("stop_s".into(), json!(stop as f64 * DT));
    }
    if let Some(capped) = &run.capped {
        row.insert("capped".into(), json!(capped));
    }
    if let Source::Standing(entity)
    | Source::Wheels(entity, _)
    | Source::Splash(entity)
    | Source::Soil(entity)
    | Source::SoilDust(entity) = run.source
    {
        row.insert("entity".into(), json!(entity));
    }
    Value::Object(row)
}

fn emit(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    if session.live().is_none() {
        return Err(not_playing());
    }
    let mut emitter = emitter_of(session, &p)?;
    let duration = p.f64("duration_s")?;
    if let Some(d) = duration
        && !(d.is_finite() && d > 0.0)
    {
        return Err(bad(format!(
            "`duration_s` is {d}; it must be a number of seconds above 0"
        )));
    }
    if let Emission::Burst { count } = emitter.emission {
        return Err(bad(format!(
            "`emitter` is a burst of {count} particles; an emitter lets particles out at a \
             rate: give `per_s` (effect.burst is a burst)"
        )));
    }
    if let Some(d) = duration {
        emitter.duration_s = Some(d);
    }
    let (anchor, position, rotation) = place(session, &p, &emitter)?;
    let run = Run {
        id: 0,
        emitter,
        anchor,
        source: Source::Command,
        start_tick: 0,
        stop_tick: None,
        capped: None,
        origins: vec![crate::effects::Origin {
            tick: 0,
            position,
            rotation,
        }],
    };
    start_run(session, run)
}

fn burst(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    if session.live().is_none() {
        return Err(not_playing());
    }
    let mut emitter = emitter_of(session, &p)?;
    if let Emission::Rate { per_s } = emitter.emission {
        if per_s > 0.0 && p.value("emitter").and_then(|v| v.get("per_s")).is_some() {
            return Err(bad(
                "`emitter.per_s` is for an emitter that lasts (effect.emit); a burst takes \
                 `count`",
            ));
        }
        emitter.emission = Emission::Burst {
            count: EFFECT_DEFAULT_BURST,
        };
    }
    emitter.duration_s = None;
    let (anchor, position, rotation) = place(session, &p, &emitter)?;
    let run = Run {
        id: 0,
        emitter,
        anchor,
        source: Source::Command,
        start_tick: 0,
        stop_tick: None,
        capped: None,
        origins: vec![crate::effects::Origin {
            tick: 0,
            position,
            rotation,
        }],
    };
    start_run(session, run)
}

fn stop(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let tick = tick_of(session)?;
    let id = p.u64("id")?;
    let stopped = session.play_mut().effects.stop(id, tick);
    let mut answer = Map::new();
    if id.is_some() {
        answer.insert("stopped".into(), json!(stopped));
    } else {
        answer.insert("stopped".into(), json!(stopped.len()));
    }
    answer.insert("runs".into(), json!(session.effects().runs().len()));
    answer.insert("particles".into(), json!(session.effects().demand()));
    Ok(Value::Object(answer))
}

fn clear(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    if session.live().is_none() {
        return Err(not_playing());
    }
    let id = p.u64("id")?;
    let cleared = session.play_mut().effects.clear(id);
    // Every run forgotten: the standing emitters start again at the next tick, as the spec
    // says (the dust of wheels does so on its own).
    session.play_mut().standing_dirty |= id.is_none();
    let mut answer = Map::new();
    answer.insert("cleared".into(), json!(cleared));
    answer.insert("runs".into(), json!(session.effects().runs().len()));
    answer.insert("particles".into(), json!(session.effects().demand()));
    Ok(Value::Object(answer))
}

/// The presets there are, each with its origin and its emitter whole.
fn presets(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let rows: Vec<Value> = world
        .effect_presets()
        .iter()
        .map(|preset| {
            json!({
                "id": preset.id,
                "origin": preset.pack,
                "emitter": preset.emitter,
            })
        })
        .collect();
    Ok(json!({ "presets": rows }))
}

fn particles(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.u64("id")?;
    if let Some(id) = id {
        if p.value("preset").is_some() {
            return Err(bad("give `id` or `preset`, not both"));
        }
        let tick = session.live().map(Sim::tick).unwrap_or(0);
        let run = session.effects().get(id).map(|r| run_json_full(r, tick));
        let mut answer = Map::new();
        answer.insert("run".into(), run.unwrap_or(Value::Null));
        return Ok(Value::Object(answer));
    }
    if let Some(preset) = p.str("preset")? {
        let mut effect = match p.value("emitter") {
            Some(value) => serde_json::from_value::<Effect>(value.clone())
                .map_err(|e| bad(format!("`emitter` is not an effect: {e}")))?,
            None => Effect::default(),
        };
        effect.preset = preset.into();
        let world = session.current_world();
        checked(world.check_effect(&effect, "emitter"))?;
        let emitter = checked(world.resolve_effect(&effect))?.ok_or_else(|| {
            let names: Vec<String> = world
                .effect_presets()
                .iter()
                .map(|p| p.id.clone())
                .collect();
            bad(format!(
                "`preset` is \"none\"; name a preset: {}",
                names.join(", ")
            ))
        })?;
        let origin = world
            .effect_preset(preset)
            .map(|found| found.pack)
            .unwrap_or_else(|| gamecraft_world::EFFECT_PRESET_ENGINE.to_owned());
        return Ok(json!({ "preset": preset, "origin": origin, "emitter": emitter }));
    }
    let tick = session.live().map(Sim::tick).unwrap_or(0);
    let ring = session.effects();
    let mut answer = Map::new();
    answer.insert("playing".into(), json!(session.is_playing()));
    answer.insert("tick".into(), json!(tick));
    answer.insert("particles".into(), json!(ring.demand()));
    answer.insert(
        "capacity".into(),
        json!({ "per_run": PARTICLES_PER_RUN, "total": PARTICLES_TOTAL, "runs": RUNS_MAX }),
    );
    answer.insert("dropped".into(), json!(ring.dropped()));
    answer.insert(
        "runs".into(),
        Value::Array(ring.runs().iter().map(|r| run_json_full(r, tick)).collect()),
    );
    Ok(Value::Object(answer))
}
