//! The mixer's commands (`docs/design/sound.md`, *Music and the mixer*): the buses a world
//! lists beside the engine's five, each with a volume and a mute, changed at once or over a
//! fade; and the ducks that turn one bus down while another sounds. The music is
//! `music_cmds`; the state of the session's mixer is `mixer`.

use crate::error::{CommandError, bad, failed};
use crate::mixer::MAX_FADE_S;
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};
use gamecraft_world::World;
use gamecraft_world::mixer::{
    Audio, BUS_MASTER, Bus, DUCK_MIN_DB, DUCK_TIME_MAX_S, Duck, Track, VOLUME_MAX_DB,
    VOLUME_MIN_DB, is_bus_name,
};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: player_spec,
        handler: Handler::Play(player),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
    Registration {
        spec: duck_spec,
        handler: Handler::World(duck),
    },
    Registration {
        spec: duck_remove_spec,
        handler: Handler::World(duck_remove),
    },
];

const BUILTINS: &str = "master, effects, music, ui and voice";
const BUS_PARAM: &str = "A bus that exists: one of master, effects, music, ui, voice, or one the \
     world lists (audio.bus.list).";
const VOLUME_PARAM: &str = "The volume, decibels, -80 (what a mixer calls silence) to +12.";
const LIST_RESULT: &str = "{time_s, buses: [{name, parent (null for master), builtin, \
     volume_db, muted, level_db (its own level now, null while silent), gain_db (the volume \
     of its chain up to master, null while silent), fade: {from_db, to_db, elapsed_s, \
     duration_s, remaining_s} | null, ducked_by: [{under, amount_db, attack_s, release_s}]}]}";

fn fade_param() -> crate::spec::ParamSpec {
    param(
        "fade_s",
        T::Number,
        "How long the window takes to move from the level now to the new one, 0 to 60 \
         seconds. Default 0: at once. The world has the new volume at once; only what sounds \
         moves.",
    )
    .unit("s")
    .default(json!(0))
}

fn add_spec() -> CommandSpec {
    spec(
        "audio.bus.add",
        "Add Audio Bus",
        "Adds a bus to the world's mixer: the sounds routed to it (`bus` on a pack's sound \
         layer or on a music track) pass through its volume and its mute on their way to its \
         parent, and so up to `master`. Every world has master, effects, music, ui and voice; \
         a world adds its own under them (design/sound.md, Music and the mixer). A parent \
         that does not exist, and a chain of parents that loops or lies more than fifteen \
         deep, is refused naming the bus. While playing it changes the running world at once.",
        vec![
            param(
                "name",
                T::String,
                "The bus's name, 1 to 64 ASCII letters, digits, `-`, `_` and `.`; one no bus \
                 has yet.",
            )
            .required(),
            param(
                "parent",
                T::String,
                "The bus it feeds: a bus that exists. Default master.",
            ),
            param("volume_db", T::Number, VOLUME_PARAM)
                .unit("dB")
                .default(json!(0)),
            param(
                "muted",
                T::Boolean,
                "Whether nothing of it sounds. Default false.",
            )
            .default(json!(false)),
        ],
        "{bus: {name, parent, volume_db, muted}}",
        json!({"name": "ambience", "parent": "music", "volume_db": -6}),
    )
}

fn set_spec() -> CommandSpec {
    spec(
        "audio.bus.set",
        "Set Audio Bus",
        "Changes the volume or the mute of a bus, on the document or, while playing, on the \
         running world: a game turns its effects down, mutes the music of a menu, a script \
         silences speech. `fade_s` is how long the window takes to move from the level now to \
         the new one; the world has the new volume at once. audio.bus.list shows every bus, \
         its level now and its fade (design/sound.md, Music and the mixer).",
        vec![
            param("bus", T::String, BUS_PARAM).required(),
            param("volume_db", T::Number, VOLUME_PARAM).unit("dB"),
            param("muted", T::Boolean, "Whether nothing of it sounds."),
            fade_param(),
        ],
        "{bus: {name, parent, volume_db, muted}, fade: {from_db, to_db, elapsed_s, \
         duration_s, remaining_s} | null}",
        json!({"bus": "music", "volume_db": -6, "fade_s": 0.5}),
    )
}

fn remove_spec() -> CommandSpec {
    spec(
        "audio.bus.remove",
        "Remove Audio Bus",
        "Removes a bus the world listed. The engine's own stay (mute one with audio.bus.set); \
         a bus that others feed, that a track plays on or that a duck names is refused until \
         they are moved.",
        vec![param("bus", T::String, BUS_PARAM).required()],
        "{removed}",
        json!({"bus": "ambience"}),
    )
}

fn list_spec() -> CommandSpec {
    spec(
        "audio.bus.list",
        "List Audio Buses",
        "Every bus of the world, the engine's five first and then those it lists, as the \
         document has each and as it sounds now: its volume, its mute, its own level and the \
         gain of its chain up to master (a bus at -6 dB under a parent at -6 dB gives -12 dB; \
         silence is null), a fade under way, and the ducks that turn it down. Without a sound \
         device too (design/sound.md, Music and the mixer).",
        vec![],
        LIST_RESULT,
        json!({}),
    )
    .query()
}

fn player_spec() -> CommandSpec {
    spec(
        "audio.player.set",
        "Set Player Volume",
        "Sets the player's own volume of a bus, 0 to 1: what the pause menu's sliders change. \
         It is the session's mixer's, like what music plays: in no world, no state hash and no \
         journal, and the window keeps it in the player's own settings (as the controls), never \
         in a document. The bus's world volume (audio.bus.set) and the player's multiply. The \
         pause menu has sliders for master, music, effects and ui; any bus may be set.",
        vec![
            param("bus", T::String, BUS_PARAM).required(),
            param(
                "volume",
                T::Number,
                "The player's volume, 0 (silence) to 1 (as the world mixes it).",
            )
            .required(),
        ],
        "{bus, volume}",
        json!({"bus": "music", "volume": 0.5}),
    )
    .play()
}

fn duck_spec() -> CommandSpec {
    spec(
        "audio.duck",
        "Duck Audio Bus",
        "Turns a bus down while another sounds: while a sound plays on `under`, `bus` is \
         `amount_db` lower once `attack_s` has passed, and comes back over `release_s` once \
         it stops (the music under speech, the effects under a radio call). A duck is data of \
         the world, like a bus, and the window applies it as it mixes; one of the same bus \
         under the same bus replaces this one. While playing it changes the running world.",
        vec![
            param(
                "bus",
                T::String,
                &format!("The bus that is turned down. {BUS_PARAM}"),
            )
            .required(),
            param(
                "under",
                T::String,
                "The bus whose sounding turns it down: another bus that exists.",
            )
            .required(),
            param(
                "amount_db",
                T::Number,
                "How far down, decibels: -80 (to silence) to 0 (none).",
            )
            .unit("dB")
            .required(),
            param(
                "attack_s",
                T::Number,
                "How long it takes to go down, 0 to 60 seconds.",
            )
            .unit("s")
            .required(),
            param(
                "release_s",
                T::Number,
                "How long it takes to come back once `under` is silent, 0 to 60 seconds.",
            )
            .unit("s")
            .required(),
        ],
        "{duck: {bus, under, amount_db, attack_s, release_s}}",
        json!({"bus": "music", "under": "voice", "amount_db": -12, "attack_s": 0.2, "release_s": 1.0}),
    )
}

fn duck_remove_spec() -> CommandSpec {
    spec(
        "audio.duck.remove",
        "Remove Audio Duck",
        "Removes the duck that turns `bus` down while `under` sounds.",
        vec![
            param("bus", T::String, "The bus that was turned down.").required(),
            param("under", T::String, "The bus whose sounding turned it down.").required(),
        ],
        "{removed: true}",
        json!({"bus": "music", "under": "voice"}),
    )
}

/// The buses a world has, for an error that names what there is (at most ten).
pub(crate) fn known_buses(audio: &Audio) -> String {
    let names: Vec<String> = audio
        .all_buses()
        .into_iter()
        .take(10)
        .map(|b| b.name)
        .collect();
    format!("the buses are {}", names.join(", "))
}

/// The bus a `bus` parameter names: it must exist, or the error names the parameter and the
/// nearest bus.
fn bus_param(p: Params<'_>, name: &str, audio: &Audio) -> Result<String, CommandError> {
    let given = p
        .str(name)?
        .ok_or_else(|| bad(format!("missing `{name}` (string), a bus that exists")))?;
    if audio.bus(given).is_none() {
        let names: Vec<String> = audio.all_buses().into_iter().map(|b| b.name).collect();
        let hint = nearest(given, names.iter().map(String::as_str))
            .map(|n| format!("; did you mean `{n}`?"))
            .unwrap_or_default();
        return Err(bad(format!(
            "`{name}` is {given:?}: no bus has that name{hint}; {}",
            known_buses(audio)
        )));
    }
    Ok(given.to_owned())
}

/// A number of `name` within `min..=max`; `what` ends the sentence of an error.
fn in_range(
    p: Params<'_>,
    name: &str,
    min: f64,
    max: f64,
    what: &str,
) -> Result<Option<f64>, CommandError> {
    let Some(v) = p.f64(name)? else {
        return Ok(None);
    };
    if (min..=max).contains(&v) {
        Ok(Some(v))
    } else {
        Err(bad(format!("`{name}` is {v}; it must be {what}")))
    }
}

fn volume(p: Params<'_>, name: &str) -> Result<Option<f64>, CommandError> {
    in_range(
        p,
        name,
        VOLUME_MIN_DB,
        VOLUME_MAX_DB,
        "a number of decibels from -80 to 12",
    )
}

fn fade_s(p: Params<'_>) -> Result<Option<f64>, CommandError> {
    in_range(
        p,
        "fade_s",
        0.0,
        MAX_FADE_S,
        "a number of seconds from 0 to 60",
    )
}

/// A bus as the answers show it: its parent resolved (`master` when left out), null for master.
fn bus_json(bus: &Bus) -> Value {
    json!({
        "name": bus.name,
        "parent": if bus.name == BUS_MASTER { Value::Null } else { json!(bus.parent_or_master()) },
        "volume_db": bus.volume_db,
        "muted": bus.muted,
    })
}

fn duck_json(duck: &Duck) -> Value {
    json!({
        "bus": duck.bus,
        "under": duck.under,
        "amount_db": duck.amount_db,
        "attack_s": duck.attack_s,
        "release_s": duck.release_s,
    })
}

/// The world's `audio` entry as `world.inspect` shows it: the buses, tracks and ducks as the
/// document holds them, or null without any.
pub(crate) fn audio_of(world: &World) -> Value {
    world
        .audio
        .as_ref()
        .filter(|a| !a.is_empty())
        .map_or(Value::Null, |a| {
            json!({
                "buses": a.buses.iter().map(bus_json).collect::<Vec<_>>(),
                "music": a.music.iter().map(track_json).collect::<Vec<_>>(),
                "ducks": a.ducks.iter().map(duck_json).collect::<Vec<_>>(),
            })
        })
}

/// A track as the answers show it: its bus resolved (`music` when left out).
pub(crate) fn track_json(track: &Track) -> Value {
    json!({
        "id": track.id,
        "files": track.files,
        "loop": track.loop_,
        "volume_db": track.volume_db,
        "bus": track.bus_or_music(),
    })
}

/// The bus entry `name` of the document, created beside the built-in one it overrides when
/// the world lists none for it yet.
fn entry_of<'a>(audio: &'a mut Audio, name: &str) -> Result<&'a mut Bus, CommandError> {
    if let Some(index) = audio.buses.iter().position(|b| b.name == name) {
        return audio
            .buses
            .get_mut(index)
            .ok_or_else(|| failed(format!("the bus {name:?} is gone")));
    }
    audio.buses.push(Bus {
        name: name.to_owned(),
        ..Bus::default()
    });
    audio
        .buses
        .last_mut()
        .ok_or_else(|| failed(format!("the bus {name:?} was not added")))
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p
        .str("name")?
        .ok_or_else(|| bad("missing `name` (string), the bus's name"))?;
    if !is_bus_name(name) {
        return Err(bad(format!(
            "`name` is {:?}: a bus's name is 1 to 64 ASCII letters, digits, `-`, `_` and `.`",
            crate::spec::excerpt(name)
        )));
    }
    let (exists, parent) = {
        let audio = Audio::of(&edit.world);
        let exists = audio.bus(name).is_some();
        let parent = match p.str("parent")? {
            Some(parent) if audio.bus(parent).is_none() => {
                return Err(bad(format!(
                    "`parent` is {parent:?}: no bus has that name; {}",
                    known_buses(audio)
                )));
            }
            other => other
                .filter(|parent| *parent != BUS_MASTER)
                .map(str::to_owned),
        };
        (exists, parent)
    };
    if exists {
        return Err(failed(format!(
            "the bus {name:?} exists; change it with audio.bus.set"
        )));
    }
    let volume_db = volume(p, "volume_db")?;
    let muted = p.bool("muted")?;
    let added = Bus {
        name: name.to_owned(),
        parent,
        volume_db: volume_db.unwrap_or(0.0),
        muted: muted.unwrap_or(false),
    };
    edit.world
        .audio
        .get_or_insert_with(Audio::default)
        .buses
        .push(added);
    // A chain that loops or lies too deep is the world's to refuse, naming the bus.
    edit.world
        .validate_change(edit.before)
        .map_err(|e| bad(e.to_string()))?;
    let bus = Audio::of(&edit.world)
        .bus(name)
        .ok_or_else(|| failed(format!("the bus {name:?} was not added")))?;
    Ok(json!({ "bus": bus_json(&bus) }))
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (name, before) = {
        let audio = Audio::of(&edit.world);
        let name = bus_param(p, "bus", audio)?;
        let before = audio.bus(&name);
        (name, before)
    };
    let volume_db = volume(p, "volume_db")?;
    let muted = p.bool("muted")?;
    let fade = fade_s(p)?.unwrap_or(0.0);
    if volume_db.is_none() && muted.is_none() {
        return Err(bad(
            "give volume_db or muted (or both); fade_s only says how fast the window moves \
             to them",
        ));
    }
    let from_db = before.map_or(0.0, |b| b.own_db());
    let entry = entry_of(edit.world.audio.get_or_insert_with(Audio::default), &name)?;
    if let Some(v) = volume_db {
        entry.volume_db = v;
    }
    if let Some(m) = muted {
        entry.muted = m;
    }
    let to_db = entry.own_db();
    // An engine bus back at its defaults needs no entry of the document.
    let at_default = Audio::is_builtin(&name) && entry.volume_db == 0.0 && !entry.muted;
    if at_default && let Some(audio) = edit.world.audio.as_mut() {
        audio.buses.retain(|b| b.name != name);
        if audio.is_empty() {
            edit.world.audio = None;
        }
    }
    edit.world
        .validate_change(edit.before)
        .map_err(|e| bad(e.to_string()))?;
    let bus = Audio::of(&edit.world)
        .bus(&name)
        .ok_or_else(|| failed(format!("the bus {name:?} is gone")))?;
    // What sounds moves over the fade: the session's, once the change is taken.
    edit.after(move |result, session| {
        session.fade_bus(&name, from_db, to_db, fade);
        if let Value::Object(out) = result {
            out.insert("fade".into(), session.bus_fade_json(&name));
        }
    });
    Ok(json!({ "bus": bus_json(&bus) }))
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = {
        let audio = Audio::of(&edit.world);
        let name = bus_param(p, "bus", audio)?;
        if Audio::is_builtin(&name) {
            return Err(failed(format!(
                "{name:?} is one of the engine's buses ({BUILTINS}); mute it with audio.bus.set"
            )));
        }
        let children: Vec<String> = audio
            .all_buses()
            .iter()
            .filter(|b| b.name != name && b.parent_or_master() == name)
            .map(|b| b.name.clone())
            .collect();
        if !children.is_empty() {
            return Err(failed(format!(
                "the buses {} feed {name:?}; give them another parent (audio.bus.add) or \
                 remove them first",
                children.join(", ")
            )));
        }
        let tracks: Vec<&str> = audio
            .music
            .iter()
            .filter(|t| t.bus_or_music() == name)
            .map(|t| t.id.as_str())
            .collect();
        if !tracks.is_empty() {
            return Err(failed(format!(
                "the tracks {} play on {name:?}; give them another bus (music.add) or remove \
                 them first",
                tracks.join(", ")
            )));
        }
        let ducks: Vec<String> = audio
            .ducks
            .iter()
            .filter(|d| d.bus == name || d.under == name)
            .map(|d| format!("{} under {}", d.bus, d.under))
            .collect();
        if !ducks.is_empty() {
            return Err(failed(format!(
                "the ducks {} name {name:?}; remove them first (audio.duck.remove)",
                ducks.join(", ")
            )));
        }
        name
    };
    if let Some(audio) = edit.world.audio.as_mut() {
        audio.buses.retain(|b| b.name != name);
        if audio.is_empty() {
            edit.world.audio = None;
        }
    }
    Ok(json!({ "removed": name }))
}

fn list(session: &Session, _: Params<'_>) -> Result<Value, CommandError> {
    Ok(session.buses())
}

fn player(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let bus = bus_param(p, "bus", Audio::of(session.current_world()))?;
    let volume = p
        .f64("volume")?
        .ok_or_else(|| bad("missing `volume` (number), 0 to 1"))?;
    if !(0.0..=1.0).contains(&volume) {
        return Err(bad(format!(
            "`volume` is {volume}; it must be a number from 0 (silence) to 1"
        )));
    }
    session.mixer_mut().set_player(&bus, volume);
    Ok(json!({ "bus": bus, "volume": volume }))
}

fn duck(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (bus, under) = {
        let audio = Audio::of(&edit.world);
        let bus = bus_param(p, "bus", audio)?;
        let under = bus_param(p, "under", audio)?;
        (bus, under)
    };
    if bus == under {
        return Err(bad(format!(
            "`under` is {under:?}: a bus does not duck under itself; name the bus whose \
             sounding turns {bus:?} down"
        )));
    }
    let amount_db = in_range(
        p,
        "amount_db",
        DUCK_MIN_DB,
        0.0,
        "a number of decibels from -80 (to silence) to 0 (none)",
    )?
    .ok_or_else(|| bad("missing `amount_db` (number), how far down in decibels"))?;
    let attack_s = in_range(
        p,
        "attack_s",
        0.0,
        DUCK_TIME_MAX_S,
        "a number of seconds from 0 to 60",
    )?
    .ok_or_else(|| bad("missing `attack_s` (number), how long it takes to go down"))?;
    let release_s = in_range(
        p,
        "release_s",
        0.0,
        DUCK_TIME_MAX_S,
        "a number of seconds from 0 to 60",
    )?
    .ok_or_else(|| bad("missing `release_s` (number), how long it takes to come back"))?;
    let added = Duck {
        bus: bus.clone(),
        under: under.clone(),
        amount_db,
        attack_s,
        release_s,
    };
    let audio = edit.world.audio.get_or_insert_with(Audio::default);
    audio
        .ducks
        .retain(|d| !(d.bus == added.bus && d.under == added.under));
    audio.ducks.push(added);
    edit.world
        .validate_change(edit.before)
        .map_err(|e| bad(e.to_string()))?;
    let duck = Audio::of(&edit.world)
        .duck(&bus, &under)
        .ok_or_else(|| failed(format!("the duck of {bus:?} under {under:?} was not added")))?;
    Ok(json!({ "duck": duck_json(duck) }))
}

fn duck_remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let known = |world: &World| {
        world.audio.as_ref().map_or("none".to_owned(), |a| {
            a.ducks
                .iter()
                .map(|d| format!("{} under {}", d.bus, d.under))
                .collect::<Vec<_>>()
                .join(", ")
        })
    };
    let missing = |before: &World, bus: &str, under: &str| {
        failed(format!(
            "no duck turns {bus:?} down under {under:?}; the ducks are {}",
            known(before)
        ))
    };
    let (bus, under, before) = {
        let audio = Audio::of(&edit.world);
        let bus = bus_param(p, "bus", audio)?;
        let under = bus_param(p, "under", audio)?;
        (bus, under, known(&edit.world))
    };
    let Some(audio) = edit.world.audio.as_mut() else {
        return Err(missing(edit.before, &bus, &under));
    };
    let count = audio.ducks.len();
    audio.ducks.retain(|d| !(d.bus == bus && d.under == under));
    if audio.ducks.len() == count {
        return Err(failed(format!(
            "no duck turns {bus:?} down under {under:?}; the ducks are {before}"
        )));
    }
    if audio.is_empty() {
        edit.world.audio = None;
    }
    Ok(json!({ "removed": true }))
}
