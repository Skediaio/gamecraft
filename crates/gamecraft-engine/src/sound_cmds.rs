//! Sound as data a world hears by (`docs/design/sound.md`): `sound.set` gives a world its
//! sound settings, changes them and takes them away again, and `sound.audible` lists what is
//! audible at a point of a running world. The rule itself is the simulation's
//! (`gamecraft_sim::sound`).

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::sound::AUDIBLE_TICKS;
use gamecraft_world::{Footsteps, Sound};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: audible_spec,
        handler: Handler::Query(audible),
    },
];

const SET_SUMMARY: &str = "Gives the world sound settings, and changes the fields given: from \
     then on a sound is heard where its level at the ear is above `threshold_db`. A shot is \
     `sound_db` at 1 m (a launcher's, less what its mounts silence), a step is by speed and \
     stance, an impact `impact_db`; the air takes `air_db_per_km` and every solid between \
     `solid_db` (6 dB: a wall costs what a doubling of the distance does); a round passing \
     within `flyby_m` of a listener is heard as a flyby. A world without \
     settings hears a shot within its launcher's `sound_range_m`, and nothing else sounds: \
     `enabled: false` takes them away, and a world that never had them is given the defaults \
     (design/sound.md states them and what they let be heard) by any other call. While \
     playing it acts on the running world at once.";

fn threshold_param() -> crate::spec::ParamSpec {
    param(
        "threshold_db",
        T::Number,
        "The level at the ear, decibels, above which a character notices a sound: it hears it \
         (`heard`) and a behaviour that is not fighting searches towards it. 0 to 200. Default \
         40, a quiet night.",
    )
    .unit("dB")
}

fn set_spec() -> CommandSpec {
    spec(
        "sound.set",
        "Set Sound",
        SET_SUMMARY,
        vec![
            param(
                "enabled",
                T::Boolean,
                "false takes the settings away: a shot is heard within its launcher's \
                 sound_range_m and nothing else sounds, as in a world that never had settings. \
                 true gives them (the defaults where the world had none); left out, a world \
                 keeps whether it has them.",
            )
            .default(json!(true)),
            threshold_param(),
            param(
                "air_db_per_km",
                T::Number,
                "What the air takes from a sound per kilometre of its way, 0 to 1000. Default \
                 10.",
            )
            .unit("dB/km"),
            param(
                "solid_db",
                T::Number,
                "What each solid the line from a sound to a listener passes through takes from \
                 it: a `shape` with `solid`, a model with a solid collider, and the terrain, \
                 each once. 0 to 100. Default 6.",
            )
            .unit("dB"),
            param(
                "impact_db",
                T::Number,
                "The sound of a projectile's impact at 1 m, 0 to 200. Default 85.",
            )
            .unit("dB"),
            param(
                "flyby_m",
                T::Number,
                "How near a round passes a listener for the hiss of its going by to be heard, \
                 metres, 0 (none) to 1000: a `heard` event of kind `flyby` for each listener \
                 it passes so near, once per round, with its miss distance and its speed, \
                 sub- or supersonic alike. Default 10.",
            )
            .unit("m"),
            param(
                "stride_m",
                T::Number,
                "Metres of the way on the ground between two steps of a character, 0.05 to 10. \
                 Default 0.75.",
            )
            .unit("m"),
            param(
                "walk_db",
                T::Number,
                "A step of a standing character at its walking speed, or slower, at 1 m, 0 to \
                 200. Default 60.",
            )
            .unit("dB"),
            param(
                "run_db",
                T::Number,
                "A step of a standing character at its running speed, at 1 m, 0 to 200; \
                 between the two speeds the level is in proportion. Default 75.",
            )
            .unit("dB"),
            param(
                "crouch_db",
                T::Number,
                "A step of a crouched character at 1 m, 0 to 200. Default 50.",
            )
            .unit("dB"),
            param(
                "prone_db",
                T::Number,
                "A pull of a prone body along the ground at 1 m, 0 to 200. Default 45.",
            )
            .unit("dB"),
        ],
        "{sound: {threshold_db, air_db_per_km, solid_db, footstep: {stride_m, walk_db, run_db, \
         crouch_db, prone_db}, impact_db, flyby_m} | null}",
        json!({"threshold_db": 45, "solid_db": 12}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let enabled = p.bool("enabled")?;
    let given = [
        "threshold_db",
        "air_db_per_km",
        "solid_db",
        "impact_db",
        "flyby_m",
        "stride_m",
        "walk_db",
        "run_db",
        "crouch_db",
        "prone_db",
    ]
    .iter()
    .any(|name| p.has(name));
    if enabled == Some(false) {
        if given {
            return Err(bad(
                "enabled is false, so there are no settings to change: give enabled true (or \
                 leave it out) to change threshold_db, air_db_per_km, solid_db, impact_db, \
                 flyby_m, stride_m, walk_db, run_db, crouch_db or prone_db",
            ));
        }
        edit.world.sound = None;
        return Ok(json!({ "sound": null }));
    }
    let sound = edit.world.sound.get_or_insert_with(Sound::default);
    if let Some(v) = p.f64("threshold_db")? {
        sound.threshold_db = v;
    }
    if let Some(v) = p.f64("air_db_per_km")? {
        sound.air_db_per_km = v;
    }
    if let Some(v) = p.f64("solid_db")? {
        sound.solid_db = v;
    }
    if let Some(v) = p.f64("impact_db")? {
        sound.impact_db = v;
    }
    if let Some(v) = p.f64("flyby_m")? {
        sound.flyby_m = v;
    }
    let footstep = &mut sound.footstep;
    if let Some(v) = p.f64("stride_m")? {
        footstep.stride_m = v;
    }
    if let Some(v) = p.f64("walk_db")? {
        footstep.walk_db = v;
    }
    if let Some(v) = p.f64("run_db")? {
        footstep.run_db = v;
    }
    if let Some(v) = p.f64("crouch_db")? {
        footstep.crouch_db = v;
    }
    if let Some(v) = p.f64("prone_db")? {
        footstep.prone_db = v;
    }
    sound.validate().map_err(|e| bad(e.to_string()))?;
    Ok(json!({ "sound": sound_json(sound) }))
}

/// The sound settings as JSON shows them everywhere: every field, also the defaults a file
/// leaves out; `null` without settings.
pub(crate) fn sound_json(sound: &Sound) -> Value {
    let Footsteps {
        stride_m,
        walk_db,
        run_db,
        crouch_db,
        prone_db,
    } = sound.footstep.clone();
    json!({
        "threshold_db": sound.threshold_db,
        "air_db_per_km": sound.air_db_per_km,
        "solid_db": sound.solid_db,
        "footstep": {
            "stride_m": stride_m,
            "walk_db": walk_db,
            "run_db": run_db,
            "crouch_db": crouch_db,
            "prone_db": prone_db,
        },
        "impact_db": sound.impact_db,
        "flyby_m": sound.flyby_m,
    })
}

/// The settings of `world` as `world.inspect` shows them, `null` without any.
pub(crate) fn sound_of(world: &gamecraft_world::World) -> Value {
    world.sound.as_ref().map_or(Value::Null, sound_json)
}

fn audible_spec() -> CommandSpec {
    spec(
        "sound.audible",
        "Audible Sounds",
        &format!(
            "What a listener at `at` would notice of the sounds of the running simulation: the \
             shots (where the muzzle was), the impacts (where the projectile struck) and the \
             steps of characters on the ground, each with who caused it (`source`: the \
             shooter, the character that stepped), where it started, how far away it is, in \
             which direction (degrees as a character's rotation_y_deg: counter-clockwise from \
             north, 90 west), its level at `at`, how many solids the line from it crosses and \
             when it reaches `at` (`arrive_tick`, and `arrive_offset_s` into it; \
             design/sound.md). Left out `at_tick`: the sounds the last {AUDIBLE_TICKS} ticks \
             started, in the order they started. With `at_tick`: those that reach `at` within \
             {AUDIBLE_TICKS} ticks either side of it, in the order they arrive, from every \
             sound still on its way (a shot 686 m away arrives two seconds later). A sound is \
             listed when its level at `at` is above the world's `threshold_db` (sound.set); \
             `radius` leaves out what starts farther than that. The same rule the characters \
             hear by: what is listed for where a character stands is what it hears. Nothing is \
             listed, and `why` says so, while no simulation runs or the world has no sound \
             settings.",
        ),
        vec![
            param(
                "at",
                T::Point3,
                "The point to listen at: a character's eye, or anywhere else.",
            )
            .required()
            .unit("m"),
            param(
                "radius",
                T::Number,
                "Leave out the sounds that start farther than this from `at`. All when left \
                 out.",
            )
            .unit("m"),
            param(
                "at_tick",
                T::Integer,
                "A tick of the running simulation: the sounds that reach `at` within \
                 {AUDIBLE_TICKS} ticks either side of it, in the order they arrive, from every \
                 sound still on its way, not only what started in the last second. Left out: \
                 the sounds the last {AUDIBLE_TICKS} ticks started.",
            ),
        ],
        "{at, tick, threshold_db, sounds: [{kind: \"shot\" | \"footstep\" | \"impact\", source, \
         point, tick, distance_m, direction_deg (null at `at` itself), solids, level_db, \
         arrive_tick, arrive_offset_s, surface? (a step on a surface that names a material)}], \
         at_tick?, from_tick?, to_tick?, why?}: `at_tick` is the tick asked and `from_tick` to \
         `to_tick` the ticks its window covers, when `at_tick` is given. `why` says why nothing \
         can be listed: no simulation is running (tick is null then), or the world has no \
         sound settings (threshold_db is null then).",
        json!({"at": [0, 1.65, -40]}),
    )
    .query()
}

fn audible(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let at = p
        .point3("at")?
        .ok_or_else(|| bad("missing `at`, the point to listen at: [x, y, z]"))?;
    let radius = p.f64("radius")?;
    if let Some(radius) = radius
        && !(radius.is_finite() && radius > 0.0)
    {
        return Err(bad(format!(
            "`radius` is {radius}; it must be a number of metres above 0, or left out"
        )));
    }
    let at_tick = p.u64("at_tick")?;
    let window = at_tick.map(|tick| {
        (
            tick.saturating_sub(AUDIBLE_TICKS),
            tick.saturating_add(AUDIBLE_TICKS),
        )
    });
    let Some(sim) = session.live() else {
        return Ok(json!({
            "at": at,
            "tick": null,
            "threshold_db": null,
            "sounds": [],
            "why": format!(
                "nothing is playing: sound.audible lists the sounds of the last {AUDIBLE_TICKS} \
                 ticks of a running simulation; start one with sim.start"
            ),
        }));
    };
    let Some(sound) = sim.world().sound.as_ref() else {
        return Ok(json!({
            "at": at,
            "tick": sim.tick(),
            "threshold_db": null,
            "sounds": [],
            "why": "the world has no sound settings: a shot is heard within its launcher's \
                    sound_range_m and nothing else sounds; give them with sound.set",
        }));
    };
    let sounds: Vec<Value> = sim
        .audible_in(at, radius, window)
        .iter()
        .map(|a| {
            let mut listed = json!({
                "kind": a.kind.name(),
                "source": a.source.0,
                "point": a.point,
                "tick": a.tick,
                "distance_m": (a.distance_m * 1000.0).round() / 1000.0,
                "direction_deg": a.direction_deg,
                "solids": a.solids,
                "level_db": (a.level_db * 100.0).round() / 100.0,
                "arrive_tick": a.arrive_tick,
                "arrive_offset_s": (a.arrive_offset_s * 10_000.0).round() / 10_000.0,
            });
            if let Some(surface) = a.surface.as_deref()
                && let Some(object) = listed.as_object_mut()
            {
                object.insert("surface".into(), json!(surface));
            }
            listed
        })
        .collect();
    let mut answer = json!({
        "at": at,
        "tick": sim.tick(),
        "threshold_db": sound.threshold_db,
        "sounds": sounds,
    });
    if let (Some(at_tick), Some((from_tick, to_tick)), Some(object)) =
        (at_tick, window, answer.as_object_mut())
    {
        object.insert("at_tick".into(), json!(at_tick));
        object.insert("from_tick".into(), json!(from_tick));
        object.insert("to_tick".into(), json!(to_tick));
    }
    Ok(answer)
}
