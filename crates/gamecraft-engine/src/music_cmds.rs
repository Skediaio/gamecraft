//! Music as data and as commands (`docs/design/sound.md`, *Music and the mixer*): a world's
//! `audio.music` lists tracks (files under `assets/`, a loop, a volume and a bus);
//! `music.play` crossfades from what plays to a track and `music.stop` fades out. What plays
//! is the session's mixer's (`mixer`): not simulation state, in no state hash and in no
//! journal, because a listener's ears are not the world; a trigger, a script or a game master
//! starts a track while the world plays (AGENTS.md rule 6).

use crate::error::{CommandError, bad, failed};
use crate::mixer::{DEFAULT_FADE_S, MAX_FADE_S};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};
use gamecraft_world::mixer::{
    Audio, MAX_TRACK_FILES, Track, VOLUME_MAX_DB, VOLUME_MIN_DB, is_bus_name, is_sample_path,
};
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
        spec: play_spec,
        handler: Handler::Play(play),
    },
    Registration {
        spec: stop_spec,
        handler: Handler::Play(stop),
    },
    Registration {
        spec: state_spec,
        handler: Handler::Query(state),
    },
];

const STATE_RESULT: &str = "{time_s, track, position_s, fade: {from, from_position_s, \
     outgoing_gain, incoming_gain, elapsed_s, duration_s, remaining_s} | null}: `track` and \
     `position_s` are null while nothing plays; `fade` is the crossfade under way, from the \
     track that goes (`from`) to the one that comes, both gains 0 to 1 (equal power)";

const PLAY_SUMMARY: &str = "Music is not simulation state: it changes no state hash and \
     nothing of the world, and is in no journal; a trigger's `do`, a script or a game master \
     starts it while the world plays (AGENTS.md rule 6). The window streams the files from \
     the pack; without a sound device music.state tells what plays.";

fn fade_param() -> crate::spec::ParamSpec {
    param(
        "fade_s",
        T::Number,
        "How long the crossfade from what plays takes, 0 to 60 seconds (equal power: the old \
         track fades out as the new one fades in). Default 1. 0 changes at once.",
    )
    .unit("s")
    .default(json!(1))
}

fn add_spec() -> CommandSpec {
    spec(
        "music.add",
        "Add Music Track",
        "Adds a music track to the world: files under the pack's `assets/`, played one after \
         another, starting again at the end when `loop` is set, at `volume_db` on `bus`. Each \
         file has its licence record as every asset has. `music.play` plays it by `id`. \
         While playing it changes the running world.",
        vec![
            param(
                "id",
                T::String,
                "The track's id, 1 to 64 ASCII letters, digits, `-`, `_` and `.`; one no \
                 track has yet.",
            )
            .required(),
            param(
                "files",
                T::Array,
                "The files, 1 to 64: paths under assets/ to a .wav or an .ogg (Vorbis), like \
                 assets/music/menu.ogg, in the order they play.",
            )
            .required(),
            param(
                "loop",
                T::Boolean,
                "Whether the track starts again at its end. Default true.",
            )
            .default(json!(true)),
            param(
                "volume_db",
                T::Number,
                "The track's volume, decibels, -80 to +12. Default 0.",
            )
            .unit("dB")
            .default(json!(0)),
            param(
                "bus",
                T::String,
                "The bus it plays on: a bus that exists (audio.bus.list). Default music.",
            ),
        ],
        "{track: {id, files, loop, volume_db, bus}}",
        json!({"id": "menu", "files": ["assets/music/menu.ogg"]}),
    )
}

fn remove_spec() -> CommandSpec {
    spec(
        "music.remove",
        "Remove Music Track",
        "Removes a track the world lists. What plays keeps its id and its files until the \
         window loads them again; stop it first with music.stop.",
        vec![param("id", T::String, "The track's id.").required()],
        "{removed}",
        json!({"id": "menu"}),
    )
}

fn play_spec() -> CommandSpec {
    spec(
        "music.play",
        "Play Music",
        &format!(
            "Plays the track `track` from its start, crossfading from what plays in `fade_s`. \
             A play of the track that already plays changes nothing (a trigger that fires \
             every tick does not restart it). {PLAY_SUMMARY}"
        ),
        vec![
            param(
                "track",
                T::String,
                "The id of a track of the world's audio.music (music.add).",
            )
            .required(),
            fade_param(),
        ],
        STATE_RESULT,
        json!({"track": "menu", "fade_s": 2}),
    )
    .play()
}

fn stop_spec() -> CommandSpec {
    spec(
        "music.stop",
        "Stop Music",
        &format!(
            "Fades the music out in `fade_s`; nothing plays after. A stop while nothing plays \
             changes nothing. {PLAY_SUMMARY}"
        ),
        vec![fade_param()],
        STATE_RESULT,
        json!({"fade_s": 1}),
    )
    .play()
}

fn state_spec() -> CommandSpec {
    spec(
        "music.state",
        "Music State",
        "What music plays now: the track, how far it is (seconds since it started; the \
         window loops a track, this clock does not wrap) and the crossfade under way, with \
         the gains of the track that goes and the one that comes. The clock is the session's: \
         a running simulation's ticks, else the time a host hands over. Nothing of it is in \
         the world or in any state hash.",
        vec![],
        STATE_RESULT,
        json!({}),
    )
    .query()
}

fn fade(p: Params<'_>) -> Result<f64, CommandError> {
    let Some(v) = p.f64("fade_s")? else {
        return Ok(DEFAULT_FADE_S);
    };
    if (0.0..=MAX_FADE_S).contains(&v) {
        Ok(v)
    } else {
        Err(bad(format!(
            "`fade_s` is {v}; it must be a number of seconds from 0 to 60"
        )))
    }
}

/// The track a `track` parameter names: it must exist, or the error names the nearest.
fn track_param(p: Params<'_>, audio: &Audio) -> Result<String, CommandError> {
    let given = p
        .str("track")?
        .ok_or_else(|| bad("missing `track` (string), the id of a track"))?;
    if audio.track(given).is_none() {
        let ids: Vec<String> = audio.music.iter().map(|t| t.id.clone()).collect();
        let hint = nearest(given, ids.iter().map(String::as_str))
            .map(|n| format!("; did you mean `{n}`?"))
            .unwrap_or_default();
        let listed = if ids.is_empty() {
            "the world lists no tracks (music.add)".to_owned()
        } else {
            format!(
                "the tracks are {}",
                ids.iter().take(10).cloned().collect::<Vec<_>>().join(", ")
            )
        };
        return Err(failed(format!(
            "no track has the id {given:?}{hint}; {listed}"
        )));
    }
    Ok(given.to_owned())
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p
        .str("id")?
        .ok_or_else(|| bad("missing `id` (string), the track's id"))?;
    if !is_bus_name(id) {
        return Err(bad(format!(
            "`id` is {:?}: a track's id is 1 to 64 ASCII letters, digits, `-`, `_` and `.`",
            crate::spec::excerpt(id)
        )));
    }
    {
        let audio = Audio::of(&edit.world);
        if audio.track(id).is_some() {
            return Err(failed(format!(
                "the track {id:?} exists; remove it with music.remove to add it again"
            )));
        }
        if let Some(bus) = p.str("bus")?
            && audio.bus(bus).is_none()
        {
            return Err(bad(format!(
                "`bus` is {bus:?}: no bus has that name; {}",
                crate::audio_cmds::known_buses(audio)
            )));
        }
    }
    let files = p
        .value("files")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("missing `files` (array), the files of the track"))?;
    if files.is_empty() || files.len() > MAX_TRACK_FILES {
        return Err(bad(format!(
            "`files` holds {}: a track plays 1 to {MAX_TRACK_FILES} files",
            files.len()
        )));
    }
    let mut paths = Vec::with_capacity(files.len());
    for (i, file) in files.iter().enumerate() {
        let Some(path) = file.as_str() else {
            return Err(bad(format!(
                "`files[{i}]` must be a string, a path under assets/, got {}",
                crate::spec::kind_of(file)
            )));
        };
        if !is_sample_path(path) {
            return Err(bad(format!(
                "`files[{i}]` is {path:?}: a path under assets/ to a .wav or an .ogg (Vorbis) \
                 file, like assets/music/menu.ogg"
            )));
        }
        paths.push(path.to_owned());
    }
    let volume_db = p.f64("volume_db")?.unwrap_or(0.0);
    if !(VOLUME_MIN_DB..=VOLUME_MAX_DB).contains(&volume_db) {
        return Err(bad(format!(
            "`volume_db` is {volume_db}; it must be a number of decibels from -80 to 12"
        )));
    }
    let added = Track {
        id: id.to_owned(),
        files: paths,
        loop_: p.bool("loop")?.unwrap_or(true),
        volume_db,
        bus: p.str("bus")?.map(str::to_owned),
    };
    edit.world
        .audio
        .get_or_insert_with(Audio::default)
        .music
        .push(added);
    edit.world
        .validate_change(edit.before)
        .map_err(|e| bad(e.to_string()))?;
    let track = Audio::of(&edit.world)
        .track(id)
        .ok_or_else(|| failed(format!("the track {id:?} was not added")))?;
    Ok(json!({ "track": crate::audio_cmds::track_json(track) }))
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = {
        let audio = Audio::of(&edit.world);
        let given = p
            .str("id")?
            .ok_or_else(|| bad("missing `id` (string), the track's id"))?;
        if audio.track(given).is_none() {
            let ids: Vec<String> = audio.music.iter().map(|t| t.id.clone()).collect();
            let hint = nearest(given, ids.iter().map(String::as_str))
                .map(|n| format!("; did you mean `{n}`?"))
                .unwrap_or_default();
            return Err(failed(format!(
                "no track has the id {given:?}{hint}; {}",
                if ids.is_empty() {
                    "the world lists no tracks".to_owned()
                } else {
                    format!("the tracks are {}", ids.join(", "))
                }
            )));
        }
        given.to_owned()
    };
    if let Some(audio) = edit.world.audio.as_mut() {
        audio.music.retain(|t| t.id != id);
        if audio.is_empty() {
            edit.world.audio = None;
        }
    }
    Ok(json!({ "removed": id }))
}

fn play(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let track = track_param(p, Audio::of(session.current_world()))?;
    let fade_s = fade(p)?;
    session.mixer_mut().play(&track, fade_s);
    Ok(session.music_json())
}

fn stop(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let fade_s = fade(p)?;
    session.mixer_mut().stop(fade_s);
    Ok(session.music_json())
}

fn state(session: &Session, _: Params<'_>) -> Result<Value, CommandError> {
    Ok(session.music_json())
}
