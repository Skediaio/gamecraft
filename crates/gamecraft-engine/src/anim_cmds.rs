//! Playing a clip by name (`docs/design/animation.md`, *Playing a clip by name*):
//! `anim.play` makes a character play a clip of its model, whole body or as a layer over the
//! locomotion, once or looped, with a fade in and out; `anim.stop` ends it with its fade-out;
//! `anim.playing` says what plays. The simulation is the clock (`gamecraft_sim::clips`): the
//! same commands give the same clip times on every platform, a play of a known length ends on
//! a whole tick with a `clip_ended` event, and what plays is in the state hash. The picture
//! is the host's: it reads the play's time and weight and poses the model with them.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::scenario_cmds::list_or;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, nearest, param, spec};
use gamecraft_sim::{ClipLayer, ClipPhase, ClipPlay, ClipPlaying, DEFAULT_BLEND_S, Sim};
use gamecraft_world::{EntityId, ModelClip, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: play_spec,
        handler: Handler::Play(play),
    },
    Registration {
        spec: stop_spec,
        handler: Handler::Play(stop),
    },
    Registration {
        spec: playing_spec,
        handler: Handler::Query(playing),
    },
];

fn play_spec() -> CommandSpec {
    spec(
        "anim.play",
        "Play Clip",
        "Makes a character play a clip of its model by name: the whole body, or a layer over \
         the locomotion that goes on underneath (the upper body, the arms, or the clip's own \
         channels), so a wave does not stop a walk. Once, or looped until anim.stop. The layer \
         fades in over blend_in_s and out over the last blend_out_s; a clip played on a \
         character replaces the one it plays. A clip_ended event (reason ended, stopped or \
         replaced) says when it ends. While playing only: the simulation is the clip's clock.",
        vec![
            param("entity", T::Entity, "The character (id or name).").required(),
            param(
                "clip",
                T::String,
                "The clip's name, as the model's file names it; when the host handed over the \
                 model's clips, the nearest one is named when it is unknown.",
            )
            .required(),
            param(
                "layer",
                T::String,
                "The joints the clip is a layer over: body (the whole character; what the clip \
                 has no channel for takes its rest pose), upper_body, arms, or channels.",
            )
            .default(json!("upper_body"))
            .allowed(ClipLayer::NAMES.as_slice()),
            param(
                "loop",
                T::Boolean,
                "Whether it starts over at its end, until anim.stop. Left out: what the clip \
                 was made for (a clip of unknown make plays once).",
            )
            .default(json!(false)),
            param(
                "duration_s",
                T::Number,
                "How long one play takes, 0 to 3600: left out, the clip's own length; a number \
                 plays a cut of it, and repeats it when loop is true. 0, or nothing known (the \
                 host did not hand over the model's clips), it plays until anim.stop and gives \
                 no event.",
            )
            .unit("s"),
            param(
                "blend_in_s",
                T::Number,
                "How long the layer takes to come to its full weight, 0 to 10.",
            )
            .unit("s")
            .default(json!(DEFAULT_BLEND_S)),
            param(
                "blend_out_s",
                T::Number,
                "How long the layer takes to leave before the play ends, or from anim.stop, 0 \
                 to 10.",
            )
            .unit("s")
            .default(json!(DEFAULT_BLEND_S)),
        ],
        "{entity, clip, layer, loop, time_s, elapsed_s, duration_s, progress, weight, phase, \
         ends_at_s, left_s, replaced}",
        json!({"entity": "Scout", "clip": "wave"}),
    )
}

fn stop_spec() -> CommandSpec {
    spec(
        "anim.stop",
        "Stop Clip",
        "Ends the clip a character plays with anim.play: its layer fades out over the play's \
         blend_out_s (over_s in the answer) and a clip_ended event says when it has gone. \
         Stopping a character that plays nothing changes nothing.",
        vec![param("entity", T::Entity, "The character (id or name).").required()],
        "{entity, clip, state, over_s}",
        json!({"entity": "Scout"}),
    )
}

fn playing_spec() -> CommandSpec {
    spec(
        "anim.playing",
        "Clips Playing",
        "The clips characters play with anim.play: the clip, its layer, its time on the \
         simulation's clock, how far it has come, its weight and whether it is fading in, \
         holding or leaving (then ends_at_s and left_s say when it goes). Empty while \
         editing.",
        vec![param(
            "entity",
            T::Entity,
            "Only this character (id or name); every character when left out.",
        )],
        "{playing: [{entity, clip, layer, loop, time_s, elapsed_s, duration_s, progress, \
         weight, phase, ends_at_s, left_s}]}",
        json!({"entity": "Scout"}),
    )
}

/// The running simulation, or why no clip can be played now.
fn running(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session.live_mut().ok_or_else(|| {
        failed(
            "no simulation is running; the simulation is a clip's clock; start one with sim.start",
        )
    })
}

/// The character `p` names in the running world, and that it is one.
fn character_of(p: &Params<'_>, sim: &Sim) -> Result<EntityId, CommandError> {
    let id = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    if sim
        .world()
        .entity(id)
        .is_none_or(|e| e.character().is_none())
    {
        return Err(failed(format!(
            "`entity` names entity {id}, which is not a character; only characters play a clip"
        )));
    }
    Ok(id)
}

/// The clip `clip` of the model asset `asset`, when the host handed the asset's clips over:
/// the one of that name, or an error that names the nearest. `Ok(None)` when the host gave
/// none for the asset (a model without clips is handed over as an empty list, and refuses).
fn known_clip<'a>(
    world: &'a World,
    asset: &'a str,
    clip: &str,
) -> Result<Option<&'a ModelClip>, CommandError> {
    let Some(clips) = world.model_clips(asset) else {
        return Ok(None);
    };
    match clips.iter().find(|c| c.name == clip) {
        Some(found) => Ok(Some(found)),
        None => Err(no_clip(asset, clips, clip)),
    }
}

fn no_clip(asset: &str, clips: &[ModelClip], clip: &str) -> CommandError {
    let names: Vec<&str> = clips.iter().map(|c| c.name.as_str()).collect();
    let hint = match nearest(clip, names.iter().copied()) {
        Some(near) => format!("; the nearest is \"{near}\""),
        None => String::new(),
    };
    failed(format!(
        "`clip` \"{}\": the model `{}` has no clip named \"{}\"{hint}; its clips are: {}",
        excerpt(clip),
        excerpt(asset),
        excerpt(clip),
        list_or(names, "none")
    ))
}

/// What a play comes to, as `anim.play`, `anim.stop`, `anim.playing` and `sim.state` tell it.
pub(crate) fn playing_json(who: EntityId, run: &ClipPlaying) -> Value {
    json!({
        "entity": who.0,
        "clip": run.clip,
        "layer": run.layer.name(),
        "loop": run.looping,
        "time_s": run.time_s,
        "elapsed_s": run.elapsed_s,
        "duration_s": run.duration_s.map(Value::from).unwrap_or(Value::Null),
        "progress": run.progress.map(Value::from).unwrap_or(Value::Null),
        "weight": run.weight,
        "phase": serde_json::to_value(run.phase).unwrap_or_else(|_| json!("holding")),
        "ends_at_s": run.ends_at_s.map(Value::from).unwrap_or(Value::Null),
        "left_s": run.left_s.map(Value::from).unwrap_or(Value::Null),
    })
}

/// The plays of the simulation, in id order.
pub(crate) fn plays_json(sim: &Sim) -> Value {
    Value::Array(
        sim.clips_playing()
            .map(|(who, run)| playing_json(who, &run))
            .collect(),
    )
}

fn play(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let who = character_of(&p, sim)?;
    let clip = p
        .str("clip")?
        .ok_or_else(|| bad("missing `clip` (string): the name of a clip of the model"))?;
    let layer_name = p.str("layer")?.unwrap_or(ClipLayer::UpperBody.name());
    let layer = ClipLayer::of_name(layer_name).ok_or_else(|| {
        let hint = match nearest(layer_name, ClipLayer::NAMES.into_iter()) {
            Some(near) => format!("; the nearest is \"{near}\""),
            None => String::new(),
        };
        bad(format!(
            "`layer` \"{}\" is not a layer{hint}; the layers are: {}",
            excerpt(layer_name),
            ClipLayer::NAMES.join(", ")
        ))
    })?;
    // What the host knows of the clip, read before anything changes.
    let entity = sim.world().entity(who);
    if entity.is_some_and(|e| e.is_down()) {
        return Err(failed(format!(
            "`entity` names entity {who}, which is down and plays no clip"
        )));
    }
    let asset = entity
        .and_then(|e| e.model().map(|m| m.asset.clone()))
        .unwrap_or_default();
    let known = known_clip(sim.world(), &asset, clip)?;
    let (made_for, length) = match known {
        Some(c) => (Some(c.loops), Some(c.duration_s)),
        None => (None, None),
    };
    let looping = p.bool("loop")?.or(made_for).unwrap_or(false);
    let duration_s = p.f64("duration_s")?.or(length);
    let blend_in_s = p.f64("blend_in_s")?.unwrap_or(DEFAULT_BLEND_S);
    let blend_out_s = p.f64("blend_out_s")?.unwrap_or(DEFAULT_BLEND_S);
    let replaced = sim.clip_playing(who).map(|run| run.clip);
    let play = ClipPlay::new(
        clip,
        layer,
        looping,
        duration_s,
        blend_in_s,
        blend_out_s,
        sim.tick(),
    )
    .map_err(|e| bad(e.0))?;
    sim.play_clip(who, play).map_err(failed)?;
    let run = sim
        .clip_playing(who)
        .ok_or_else(|| failed("the play is not kept"))?;
    let mut answer = playing_json(who, &run);
    if let Value::Object(map) = &mut answer {
        map.insert(
            "replaced".into(),
            replaced.map_or(Value::Null, |clip| json!({"clip": clip})),
        );
    }
    Ok(answer)
}

fn stop(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let who = character_of(&p, sim)?;
    let was = sim.stop_clip(who).map(|play| play.clip.clone());
    let run = sim.clip_playing(who);
    let (clip, state, over_s) = match (&was, &run) {
        (Some(clip), Some(run)) => (json!(clip), json!("stopping"), json!(run.left_s)),
        (None, Some(run)) if run.phase == ClipPhase::FadingOut => {
            (json!(run.clip), json!("stopping"), json!(run.left_s))
        }
        (None, Some(run)) => (json!(run.clip), json!("playing"), Value::Null),
        _ => (Value::Null, json!("idle"), Value::Null),
    };
    Ok(json!({"entity": who.0, "clip": clip, "state": state, "over_s": over_s}))
}

fn playing(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let only = p.entity_named("entity", session.current_world())?;
    let Some(sim) = session.live() else {
        return Ok(json!({"playing": []}));
    };
    let found: Vec<Value> = sim
        .clips_playing()
        .filter(|(who, _)| only.is_none_or(|wanted| wanted == *who))
        .map(|(who, run)| playing_json(who, &run))
        .collect();
    Ok(json!({"playing": found}))
}
