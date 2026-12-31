//! Sound as data a world hears by (`docs/design/sound.md`): `sound.set` gives a world its
//! sound settings, changes them and takes them away again, `sound.audible` lists what is
//! audible at a point of a running world, and `sound.emit` starts a sound at a thing (a bell,
//! a chime, a door) whose echo shows the surfaces around it for a while. The rule itself is
//! the simulation's (`gamecraft_sim::sound`).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::DT;
use gamecraft_sim::sound::{AUDIBLE_TICKS, ECHO_LOSS_DB, MAX_ECHO_RAYS, SoundKind};
use gamecraft_world::{EntityId, Footsteps, Sound};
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
    Registration {
        spec: emit_spec,
        handler: Handler::Play(emit),
    },
];

/// How high over a character's feet a carried thing sounds by default (a hand bell, rung at
/// the hip): metres.
pub(crate) const DEFAULT_EMIT_HEIGHT_M: f64 = 1.0;
/// How high over its entity a sound may start: metres.
pub(crate) const MAX_EMIT_HEIGHT_M: f64 = 100.0;
/// How far from a sound `sound.emit` still finds the surfaces its echo comes back from, by
/// default: metres.
pub(crate) const DEFAULT_ECHO_MAX_M: f64 = 30.0;
/// How long `sound.emit` shows the surfaces its echo found, by default: seconds.
pub(crate) const DEFAULT_REVEAL_S: f64 = 3.0;
/// The longest a sound's surfaces are shown, seconds.
pub(crate) const MAX_REVEAL_S: f64 = 60.0;
/// The colour the surfaces an echo found are lit with, by default: linear RGB, a pale blue.
pub(crate) const DEFAULT_REVEAL_COLOR: [f64; 3] = [0.35, 0.65, 1.0];
/// What `sound.emit` can start: a thing's `signal`, or a character's `voice`.
pub(crate) const EMIT_KINDS: [&str; 2] = ["signal", "voice"];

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
             steps of characters on the ground and the sounds commands started (a signal, a \
             voice), each with who caused it (`source`: the shooter, the character that \
             stepped or spoke), where it started, how far away it is, in \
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
        "{at, tick, threshold_db, sounds: [{kind: \"shot\" | \"footstep\" | \"impact\" | \"splash\" | \
         \"signal\" | \"voice\", source, point, tick, distance_m, direction_deg (null at `at` itself), \
         solids, level_db, arrive_tick, arrive_offset_s, surface? (a step on a surface that \
         names a material, or a splash and the material of its water area), event? (the sound \
         event a signal or a voice names)}], \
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
            if let Some(event) = a.event.as_deref()
                && let Some(object) = listed.as_object_mut()
            {
                object.insert("event".into(), json!(event));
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

/// The limits of the name of a pack's sound event, as the manifest allows one.
pub(crate) fn check_event_name(name: &str) -> Result<(), CommandError> {
    if name.is_empty()
        || name.len() > 64
        || !name.bytes().all(|b| b.is_ascii_graphic() && b != b'"')
    {
        return Err(bad(format!(
            "`event` is {:?}; it must be the name of a sound event of the pack's sounds.events, \
             1 to 64 characters",
            name
        )));
    }
    Ok(())
}

fn emit_spec() -> CommandSpec {
    spec(
        "sound.emit",
        "Emit Sound",
        &format!(
            "Starts a sound at the entity `entity`, or at the point `at` of no entity: a thing \
             that is no weapon (a bell, a chime, a door), or with `kind` \"voice\" a character's own voice (a cry, a \
             shout, a word on the radio). `level_db` at 1 m, heard by every ear it reaches, \
             the thing's own included (a character that rings a bell hears it), travelling at \
             343 m/s as every sound does and named by `event` for the window, as \
            a launcher's sound_event names its shot. With `echo_rays` the surfaces around it \
             are found, in that many directions up to `echo_max_m`, and each one's echo comes \
             back: heard as an `echo` by every ear it reaches back, {ECHO_LOSS_DB} dB under the \
             sound and by the length of its way there and back (a surface 5 m away is heard \
             29 ms later), and shown as a light that fades over `reveal_s`, in `color`, for \
             whoever looks (the window, a picture). The sound starts `height_m` over the \
             entity (a carried thing at hand height). The answer lists the surfaces found: \
             where, how far, which way, so an agent reads the space around the thing as a \
             sonar reads it. A trigger's `do`, a script or a game master may start it. Nothing \
             of it is in the state hash (it follows from the commands, which a journal \
             replays), but what a behaviour remembers of a friend's voice is. Only while the \
             world plays, and it needs sound settings (sound.set). \
             A behaviour that is not fighting searches towards a `signal`, unless it is its \
             own, and towards a `voice` unless the character it comes from is its friend: a \
             voice of its own side moves it not at all and is remembered (`ai.inspect`, \
             `voice`; design/sound.md, *A voice*).",
        ),
        vec![
            param(
                "entity",
                T::Entity,
                "The thing that sounds: the sound starts at its position, and its own ear \
                 hears it. For `kind` \"voice\": the character that speaks or cries; refused \
                 for anything else, naming `entity`. Give this or `at`, not both.",
            ),
            param(
                "at",
                T::Point3,
                "The point the sound starts at, of no entity: its `heard` events have no \
                 `target` (null). Give this or `entity`, not both; with it `height_m` is 0 \
                 unless it is given, and `kind` can only be `signal`.",
            )
            .unit("m"),
            param(
                "ai_hears",
                T::Boolean,
                "Whether characters with a `behaviour` hear the sound and its echo. false: a \
                 sound for the players and the window alone, which no behaviour goes looking \
                 for.",
            )
            .default(json!(true)),
            param(
                "kind",
                T::String,
                "What the sound is: `signal`, a thing's (a bell, a chime, a door); or `voice`, \
                 a character's own (a cry, a shout, a word on the radio). Both are heard by \
                 every ear the same way, and the `heard` events say the kind and who it came \
                 from. A behaviour searches towards a signal as it always did, and towards a \
                 voice unless the character it comes from is its friend: a friend's voice \
                 gives it no search, no pause and no alertness, and is remembered for \
                 `ai.inspect` (`voice`).",
            )
            .allowed(&EMIT_KINDS)
            .default(json!("signal")),
            param(
                "height_m",
                T::Number,
                &format!(
                    "How far over the entity's position the sound starts, metres, 0 to \
                     {MAX_EMIT_HEIGHT_M}: the feet of a character, so a carried thing sounds at \
                     its hand height, and a voice at {DEFAULT_EMIT_HEIGHT_M}. Default \
                     {DEFAULT_EMIT_HEIGHT_M}. With `at` it is over that point, and 0 unless given."
                ),
            )
            .unit("m")
            .default(json!(DEFAULT_EMIT_HEIGHT_M)),
            param(
                "level_db",
                T::Number,
                "The sound's level at 1 m, decibels of sound pressure, 0 to 200: a hand bell \
                 about 95, a shouted word 85 at arm's length.",
            )
            .unit("dB")
            .required(),
            param(
                "event",
                T::String,
                "The name of the pack's sound event the window plays where the sound and its \
                 echoes are heard (`bell.ring`: an event of sounds.events of the pack's \
                 pack.json), as a launcher's `sound_event` names its shot's. Left out, or a \
                 name the pack has no event of: the window's own sample.",
            ),
            param(
                "echo_rays",
                T::Integer,
                &format!(
                    "How many directions the surfaces around the sound are sought in, spread \
                     evenly over the sphere, 0 to {MAX_ECHO_RAYS}. 0 (the default): no echo is \
                     sought, the sound is heard only on its way out."
                ),
            )
            .default(json!(0)),
            param(
                "echo_max_m",
                T::Number,
                &format!(
                    "How far from the sound a surface is still found, metres, above 0 and at \
                     most 1000. Default {DEFAULT_ECHO_MAX_M}."
                ),
            )
            .unit("m")
            .default(json!(DEFAULT_ECHO_MAX_M)),
            param(
                "reveal_s",
                T::Number,
                &format!(
                    "How long the surfaces the echo found are shown, seconds, 0 to \
                     {MAX_REVEAL_S} (0: they are heard and not shown). Default \
                     {DEFAULT_REVEAL_S}."
                ),
            )
            .unit("s")
            .default(json!(DEFAULT_REVEAL_S)),
            param(
                "color",
                T::Color,
                "The colour the surfaces found are lit with while they are shown, linear RGB. \
                 Default [0.35, 0.65, 1.0], a pale blue.",
            )
            .default(json!(DEFAULT_REVEAL_COLOR)),
        ],
        "{tick, entity (null for a sound at a point), point, height_m, level_db, event?, echoes: [{point, normal, entity \
         (null for the ground), distance_m, direction_deg, level_db}], shown_until_tick}: \
         `echoes` in the \
         order of the directions, each with where the sound met the surface, how far it is \
         from the sound, in which direction (degrees as a character's rotation_y_deg) and the \
         level of the echo that comes back to the sound. `shown_until_tick` is the last tick \
         the surfaces are shown in, when any are.",
        json!({"entity": "Crate", "level_db": 100, "echo_rays": 32, "echo_max_m": 20}),
    )
    .play()
}

fn emit(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let Some(sim) = session.live_mut() else {
        return Err(failed(
            "no simulation is running: a sound is heard while the world plays; start one with \
             sim.start",
        ));
    };
    let at = p.point3("at")?;
    let source = match (p.entity("entity", sim.world())?, at) {
        (Some(_), Some(_)) => {
            return Err(bad(
                "`entity` and `at` are both given; a sound starts at an entity or at a point: \
                 leave one out",
            ));
        }
        (Some(id), None) => id,
        (None, Some(_)) => EntityId::NOBODY,
        (None, None) => {
            return Err(bad(
                "missing `entity` (the thing that sounds) or `at` (the point the sound starts \
                 at, [x, y, z])",
            ));
        }
    };
    let ai_hears = p.bool("ai_hears")?.unwrap_or(true);
    let voice = p.str("kind")?.is_some_and(|kind| kind == "voice");
    if voice && at.is_some() {
        return Err(bad(
            "`at` starts a sound of nobody, and a voice is somebody's: name the character by \
             `entity`, or leave `kind` out",
        ));
    }
    if voice
        && sim
            .world()
            .entity(source)
            .is_none_or(|e| e.character().is_none())
    {
        return Err(bad(format!(
            "`entity` names entity {source}, which is not a character: a voice is somebody's. \
             Name a character for `kind` \"voice\", or leave `kind` out to sound a thing's \
             signal",
        )));
    }
    let height_m = p.f64("height_m")?.unwrap_or(if at.is_some() {
        0.0
    } else {
        DEFAULT_EMIT_HEIGHT_M
    });
    let level_db = p
        .f64("level_db")?
        .ok_or_else(|| bad("missing `level_db` (number of decibels at 1 m)"))?;
    let event = p.str("event")?;
    if let Some(event) = event {
        check_event_name(event)?;
    }
    let rays = p.u64("echo_rays")?.unwrap_or(0);
    let max_m = p.f64("echo_max_m")?.unwrap_or(DEFAULT_ECHO_MAX_M);
    let reveal_s = p.f64("reveal_s")?.unwrap_or(DEFAULT_REVEAL_S);
    let color = p.rgb("color")?.unwrap_or(DEFAULT_REVEAL_COLOR);
    if rays > MAX_ECHO_RAYS as u64 {
        return Err(bad(format!(
            "`echo_rays` is {rays}; it must be a whole number from 0 to {MAX_ECHO_RAYS}"
        )));
    }
    if !(max_m.is_finite() && max_m > 0.0 && max_m <= 1000.0) {
        return Err(bad(format!(
            "`echo_max_m` is {max_m}; it must be a number of metres above 0 and at most 1000"
        )));
    }
    if !(reveal_s.is_finite() && (0.0..=MAX_REVEAL_S).contains(&reveal_s)) {
        return Err(bad(format!(
            "`reveal_s` is {reveal_s}; it must be a number of seconds from 0 to {MAX_REVEAL_S}"
        )));
    }
    if !(level_db.is_finite() && (0.0..=200.0).contains(&level_db)) {
        return Err(bad(format!(
            "`level_db` is {level_db}; it must be a number of decibels from 0 to 200"
        )));
    }
    for (i, c) in color.iter().enumerate() {
        if !(*c >= 0.0 && *c <= 1.0) {
            return Err(bad(format!(
                "`color[{i}]` is {c}; each of red, green and blue is 0 to 1"
            )));
        }
    }
    if !(height_m.is_finite() && (0.0..=MAX_EMIT_HEIGHT_M).contains(&height_m)) {
        return Err(bad(format!(
            "`height_m` is {height_m}; it must be a number of metres from 0 to \
             {MAX_EMIT_HEIGHT_M}"
        )));
    }
    let echo = (rays > 0).then(|| gamecraft_sim::sound::Echo {
        rays: rays as usize,
        max_m,
        reveal_ticks: (reveal_s / DT).round() as u64,
        color: [color[0] as f32, color[1] as f32, color[2] as f32],
    });
    let tick = sim.tick();
    // Where it starts: the point given, or the entity's position, `height_m` over either.
    let base = match at {
        Some(at) => at,
        None => sim.world().entity(source).map_or([0.0; 3], |e| e.position),
    };
    let point = [base[0], base[1] + height_m, base[2]];
    let kind = if voice {
        SoundKind::Voice
    } else {
        SoundKind::Signal
    };
    let found = sim
        .emit(kind, source, point, level_db, event, echo, ai_hears)
        .map_err(failed)?;
    let mut shown_until_tick = None;
    if echo.is_some() {
        shown_until_tick = sim.reveals().map(|r| r.until_tick).max();
    }
    let echoes: Vec<Value> = found
        .iter()
        .map(|found| {
            json!({
                "point": found.point,
                "normal": found.normal,
                "entity": found.entity.map(|e| e.0),
                "distance_m": (found.distance_m * 1000.0).round() / 1000.0,
                "direction_deg": gamecraft_math::yaw_of(
                    found.point[0] - point[0],
                    found.point[2] - point[2]
                ),
                "level_db": (found.level_db * 100.0).round() / 100.0,
            })
        })
        .collect();
    Ok(json!({
        "tick": tick,
        "entity": source.somebody().map(|e| e.0),
        "point": point,
        "height_m": height_m,
        "level_db": level_db,
        "event": event,
        "echoes": echoes,
        "shown_until_tick": shown_until_tick,
    }))
}
