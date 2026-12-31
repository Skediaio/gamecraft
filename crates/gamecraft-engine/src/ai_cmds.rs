//! Soldiers' skill, what they know and where they take cover (`docs/design/ai.md`): `ai.set`
//! (a game master's or an agent's hand on skill, precision, detection, courage, cover and
//! alertness, one character or a squad, on a running world as on the document), `ai.inspect`
//! (what a behaviour knows and feels), `query.cover` (the simulation's own cover query) and
//! `ai.drive` (an order that drives: a seated driver's vehicle goes to a point at a speed,
//! `design/ai.md`, *Driving*). Presets (recruit, veteran) are a pack's data: these commands
//! take the numbers.

use crate::combat_cmds::behaviour_json;
use crate::error::{CommandError, bad, failed};
use crate::gm_cmds::order_targets;
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, param, spec};
use gamecraft_sim::Sim;
use gamecraft_sim::ai::{self, REACT_KNOWLEDGE};
use gamecraft_sim::aim::aim_point;
use gamecraft_sim::behaviour::{stand_of, team_of};
use gamecraft_sim::cover::{
    self, CoverAsk, DEFAULT_CONCEALMENT_WEIGHT, DEFAULT_COVER_SEARCH_M, MAX_COVER_CANDIDATES,
    MAX_COVER_THREATS, MIN_CONCEALMENT, Threat,
};
use gamecraft_sim::drive::{DRIVE_SPEED_DEFAULT_MPS, DRIVE_SPEED_MAX_MPS};
use gamecraft_world::limits::{
    AIM_ERROR_MAX_MRAD, BEHAVIOUR_PACE_MIN, BEHAVIOUR_RANGE_MAX_M, BEHAVIOUR_TIME_MAX_S,
    COVER_SEARCH_MAX_M, COVER_TRIES_MAX,
};
use gamecraft_world::{
    Alertness, Behaviour, BehaviourMode, Component, Entity, EntityId, Relation, World,
};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: inspect_spec,
        handler: Handler::Query(inspect),
    },
    Registration {
        spec: drive_spec,
        handler: Handler::Play(drive),
    },
    Registration {
        spec: cover_spec,
        handler: Handler::Query(cover),
    },
];

/// Candidates `query.cover` lists when `limit` is left out.
const DEFAULT_COVER_LIMIT: u64 = 20;

/// The numbers `ai.set` takes: name, smallest, largest, unit (for the sentences).
const NUMBERS: [(&str, f64, f64, &str); 18] = [
    ("skill", 0.0, 1.0, ""),
    ("precision", 0.0, 1.0, ""),
    ("courage", 0.0, 1.0, ""),
    ("spot_time_s", 0.0, BEHAVIOUR_TIME_MAX_S, " seconds"),
    ("aim_settle_s", 0.0, BEHAVIOUR_TIME_MAX_S, " seconds"),
    ("reaction_s", 0.0, BEHAVIOUR_TIME_MAX_S, " seconds"),
    ("calm_s", 0.0, BEHAVIOUR_TIME_MAX_S, " seconds"),
    ("aim_error_mrad", 0.0, AIM_ERROR_MAX_MRAD, " milliradians"),
    (
        "aim_error_floor_mrad",
        0.0,
        AIM_ERROR_MAX_MRAD,
        " milliradians",
    ),
    ("cover_search_m", 0.0, COVER_SEARCH_MAX_M, " metres"),
    ("concealment_weight", 0.0, 1.0, ""),
    (
        "concealed_fire_range_m",
        0.0,
        BEHAVIOUR_RANGE_MAX_M,
        " metres",
    ),
    ("wounded_below", 0.0, 1.0, ""),
    ("close_fight_m", 0.0, BEHAVIOUR_RANGE_MAX_M, " metres"),
    ("cover_tries", 0.0, COVER_TRIES_MAX as f64, ""),
    ("wary_pace", BEHAVIOUR_PACE_MIN, 1.0, ""),
    ("wary_pause_s", 0.0, BEHAVIOUR_TIME_MAX_S, " seconds"),
    ("wary_s", 0.0, BEHAVIOUR_TIME_MAX_S, " seconds"),
];

/// The `held` block of a behaviour `ai.set` takes (`held_after_s`, `held_tries`), as
/// [`gamecraft_world::HeldRule`] validates them.
const HELD: [(&str, f64, f64, &str); 2] = [
    (
        "held_after_s",
        gamecraft_world::limits::HELD_AFTER_S_MIN,
        gamecraft_world::limits::HELD_AFTER_S_MAX,
        " seconds",
    ),
    (
        "held_tries",
        0.0,
        gamecraft_world::limits::HELD_TRIES_MAX as f64,
        "",
    ),
];

/// The alertness thresholds `ai.set` takes: the parameter, and what it is the threshold of.
const THRESHOLDS: [(&str, &str); 2] = [
    (
        "wary_at",
        "from which a patrol is wary: it walks slowly, pauses at the corners and looks",
    ),
    (
        "alert_at",
        "from which a patrol leaves its route to search where it last knew an enemy or heard a \
         shot",
    ),
];

fn set_spec() -> CommandSpec {
    spec(
        "ai.set",
        "Set AI",
        "Sets how good soldiers are, as numbers (a pack keeps presets such as recruit or \
         veteran as data): `skill` scales the reaction and spot times and how often it \
         looks for cover again (1: as given, 0: twice as long); `precision` scales the aim \
         error only (1: as given, 0: four times as large); `spot_time_s` is how long an \
         enemy in plain view at half the view range takes to be fully known (0: at first \
         sight; it reacts from knowledge 0.25 and fires from 1); `aim_settle_s` and \
         `aim_error_floor_mrad` let the aim error shrink while the target stays in view; \
         `courage` resists the stress of near misses (1: none); `cover_search_m` above 0 \
         makes it fight from cover in combat, and `concealment_weight` (0 to 1) how much \
         the leaves of the plants count against a wall in its choice (0.5: a bush that hides \
         it all is worth half a wall; 0: it never hides in vegetation); a behaviour hidden in \
         vegetation fires only within `concealed_fire_range_m` or once the enemy engages it; \
         behind its cover it stays down below `wounded_below` of its health, fights an enemy it \
         sees within `close_fight_m` from where it is, and leaves a cover where it is seen for a \
         better one `cover_tries` times in a row; \
         `calm_s` is how long what it knows of an enemy out of sight takes to fade; `state` \
         puts it in an alertness and keeps it at least that alert; `graph` is the state \
         machine it decides with (`behaviour`: the engine's own). A patrol with the numbers \
         follows its alertness: from `wary_at` (default aware) it walks at `wary_pace`, \
         pauses `wary_pause_s` at each corner of its route and looks towards the last shot it \
         heard (remembered for `wary_s`) or the enemy it last knew; from `alert_at` (default \
         combat) it leaves its route to search there for `search_s`, and returns. With \
         `crouch_when_wary` (default false) that patrol, or a guard (2026-12-11), crouches from \
         `wary_at` on, in whatever state it is, until it is calm again, unless ordered to stand \
         or lie (`gm.order`) or held down by a cover that names a stance. \
         Leaves the \
         rest of the behaviour (team, mode, route, ranges) as it is; a character without a \
         behaviour gets one with the defaults. `held_after_s` (0.1 to 60, default 1) is how \
         long a character makes less than a quarter of the progress it set out to make before \
         it says it is held back by something the mesh does not know, walking the mesh, straight \
         or as its input says (since 2026-12-21 for the last two), and `held_tries` (a whole \
         number, 0 to 10, default 2) how many times the engine gets round it a character that \
         walks the mesh before its order fails: the first try a sidestep, the others a new way, \
         each with the blocker's footprint kept out; 0 only says so, and one that walks straight \
         or by input is only said to be held at any number \
         (`design/navigation.md`, *Held back by what the mesh does not know*). One command sets \
         a squad: `entity` takes a list and `tag:<tag>`. Works on the running world as on the \
         document (`design/ai.md`).",
        vec![
            param(
                "entity",
                T::Any,
                "Who: a character's id or name, `tag:<tag>` for every character with that tag, \
                 or a list of these (at most 256).",
            )
            .required(),
            param("skill", T::Number, "General skill, 0 to 1."),
            param("precision", T::Number, "Aim precision, 0 to 1."),
            param(
                "spot_time_s",
                T::Number,
                "Seconds to know an enemy at half the view range, 0 to 3600.",
            )
            .unit("s"),
            param(
                "aim_settle_s",
                T::Number,
                "Seconds over which the aim settles, 0 to 3600 (0: it does not).",
            )
            .unit("s"),
            param(
                "aim_error_mrad",
                T::Number,
                "The aim error at first sight, 0 to 1000.",
            )
            .unit("mrad"),
            param(
                "aim_error_floor_mrad",
                T::Number,
                "The aim error of a settled aim, 0 to 1000.",
            )
            .unit("mrad"),
            param("reaction_s", T::Number, "Reaction time, 0 to 3600.").unit("s"),
            param("courage", T::Number, "Courage against near misses, 0 to 1."),
            param(
                "cover_search_m",
                T::Number,
                "How far it looks for cover in combat, 0 to 100 (0: it does not).",
            )
            .unit("m"),
            param(
                "calm_s",
                T::Number,
                "Seconds without contact in which what it knows of an enemy fades away, 0 to \
                 3600 (0: at once).",
            )
            .unit("s"),
            param(
                "concealment_weight",
                T::Number,
                "How much the leaves of the plants count against a wall in its choice of a \
                 cover, 0 to 1 (0.5: what hides it fully is worth half a wall; 0: it never \
                 hides in vegetation).",
            ),
            param(
                "concealed_fire_range_m",
                T::Number,
                "From how close to an enemy it fires out of concealment, 0 to 10000.",
            )
            .unit("m"),
            param(
                "wounded_below",
                T::Number,
                "The share of its health below which it stays down behind its cover, 0 (never) \
                 to 1 (from the first wound). Default 0.3.",
            ),
            param(
                "close_fight_m",
                T::Number,
                "How close an enemy it sees from behind its cover is for it to stay and fight \
                 there instead of leaving for a better cover, and how near one it hears outside its \
                 view for it to turn to him, 0 to 10000. Default 20.",
            )
            .unit("m"),
            param(
                "cover_tries",
                T::Number,
                "How many times in a row it leaves a cover where an enemy sees it for a better \
                 one before it fights from where it is, a whole number 0 to 10. Default 2.",
            ),
            param(
                "wary_at",
                T::String,
                "The alertness from which a patrol is wary (it walks at `wary_pace`, pauses at \
                 the corners of its route and looks towards the last shot it heard or the enemy \
                 it last knew).",
            )
            .allowed(&Alertness::NAMES),
            param(
                "alert_at",
                T::String,
                "The alertness from which a patrol leaves its route to search where it last \
                 knew an enemy or heard a shot, for `search_s`; at least `wary_at`.",
            )
            .allowed(&Alertness::NAMES),
            param(
                "wary_pace",
                T::Number,
                "The pace of a wary patrol, a share of its walking speed, 0.25 to 1.",
            ),
            param(
                "wary_pause_s",
                T::Number,
                "How long a wary patrol stands at each corner of its route, 0 to 3600.",
            )
            .unit("s"),
            param(
                "wary_s",
                T::Number,
                "How long a patrol remembers a shot it heard, and is wary of it, 0 to 3600 (0: \
                 it is forgotten at once).",
            )
            .unit("s"),
            param(
                "crouch_when_wary",
                T::Boolean,
                "Whether a patrol, or a guard (2026-12-11), crouches while it is wary or alert, \
                 from `wary_at` until it is calm again, in whatever state it is; a stance \
                 ordered with `gm.order` wins, and so does a cover that names a stance (a \
                 fallen trunk's, a low wall's). Default false.",
            ),
            param(
                "held_after_s",
                T::Number,
                "How long a character makes less than a quarter of the progress it set out to \
                 make before it says it is held back, walking the mesh, straight or as its \
                 input says, seconds, 0.1 to 60 (default 1).",
            )
            .unit("s"),
            param(
                "held_tries",
                T::Number,
                "How many times the engine gets a held character that walks the mesh round \
                 what holds it before its order fails, a whole number 0 to 10 (default 2): the \
                 first try a sidestep, the others a new way; 0 only says so, and one that walks \
                 straight or by input is only said to be held.",
            ),
            param(
                "state",
                T::String,
                "The alertness to put it in and keep it at least at.",
            )
            .allowed(&Alertness::NAMES),
            param(
                "graph",
                T::String,
                "The id of the state machine it decides with: a graph of graph.list with \
                 `behaviour: true`, or `behaviour` for the engine's own (the default: written \
                 only when set). Whether the graph is there is said when the simulation starts, \
                 in its problems (design/state-machines.md).",
            ),
        ],
        "{set: [{id, name, behaviour: {graph, skill, precision, spot_time_s, aim_settle_s, \
         aim_error_mrad, aim_error_floor_mrad, reaction_s, courage, cover_search_m, \
         concealment_weight, concealed_fire_range_m, wounded_below, close_fight_m, \
         cover_tries, calm_s, alertness, wary_at, alert_at, \
         wary_pace, wary_pause_s, wary_s, crouch_when_wary, held?}}]}",
        json!({"entity": "Scout", "skill": 0.8, "precision": 0.4, "spot_time_s": 2, "courage": 0.5,
               "held_after_s": 0.5, "held_tries": 1, "crouch_when_wary": true}),
    )
}

/// The AI numbers of a behaviour, and the graph it decides with.
fn numbers_json(b: &Behaviour) -> Value {
    let mut v = json!({
        "graph": b.graph,
        "skill": b.skill,
        "precision": b.precision,
        "spot_time_s": b.spot_time_s,
        "aim_settle_s": b.aim_settle_s,
        "aim_error_mrad": b.aim_error_mrad,
        "aim_error_floor_mrad": b.aim_error_floor_mrad,
        "reaction_s": b.reaction_s,
        "courage": b.courage,
        "cover_search_m": b.cover_search_m,
        "concealment_weight": b.concealment_weight,
        "concealed_fire_range_m": b.concealed_fire_range_m,
        "wounded_below": b.wounded_below,
        "close_fight_m": b.close_fight_m,
        "cover_tries": b.cover_tries,
        "calm_s": b.calm_s,
        "alertness": b.alertness.name(),
        "wary_at": b.wary_at.name(),
        "alert_at": b.alert_at.name(),
        "wary_pace": b.wary_pace,
        "wary_pause_s": b.wary_pause_s,
        "wary_s": b.wary_s,
        "crouch_when_wary": b.crouch_when_wary,
    });
    // Only a behaviour given the block: one without it goes by the engine's numbers.
    if let Some(held) = &b.held
        && let Value::Object(fields) = &mut v
    {
        fields.insert("held".into(), json!(held));
    }
    v
}

/// Refuses a count with a fraction, naming it.
fn whole(name: &str, v: f64, min: f64, max: f64) -> Result<(), CommandError> {
    if v.fract() == 0.0 {
        Ok(())
    } else {
        Err(bad(format!(
            "`{name}` is {v}; it must be a whole number from {min} to {max}"
        )))
    }
}

/// The number `name` within its range, or an error that names it.
fn number(
    p: &Params<'_>,
    name: &str,
    min: f64,
    max: f64,
    unit: &str,
) -> Result<Option<f64>, CommandError> {
    let Some(v) = p.f64(name)? else {
        return Ok(None);
    };
    if (min..=max).contains(&v) {
        Ok(Some(v))
    } else {
        Err(bad(format!(
            "`{name}` is {v}; it must be from {min} to {max}{unit} (nearest: {})",
            v.clamp(min, max)
        )))
    }
}

fn put(b: &mut Behaviour, name: &str, v: f64) {
    match name {
        "skill" => b.skill = v,
        "precision" => b.precision = v,
        "courage" => b.courage = v,
        "spot_time_s" => b.spot_time_s = v,
        "aim_settle_s" => b.aim_settle_s = v,
        "reaction_s" => b.reaction_s = v,
        "calm_s" => b.calm_s = v,
        "aim_error_mrad" => b.aim_error_mrad = v,
        "aim_error_floor_mrad" => b.aim_error_floor_mrad = v,
        "cover_search_m" => b.cover_search_m = v,
        "concealment_weight" => b.concealment_weight = v,
        "concealed_fire_range_m" => b.concealed_fire_range_m = v,
        "wounded_below" => b.wounded_below = v,
        "close_fight_m" => b.close_fight_m = v,
        // Whole and within its range: `whole` and `number` saw to it.
        "cover_tries" => b.cover_tries = v as u8,
        "wary_pace" => b.wary_pace = v,
        "wary_pause_s" => b.wary_pause_s = v,
        "wary_s" => b.wary_s = v,
        _ => {}
    }
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let mut given = Vec::new();
    for (name, min, max, unit) in NUMBERS {
        if let Some(v) = number(&p, name, min, max, unit)? {
            if name == "cover_tries" {
                whole(name, v, min, max)?;
            }
            given.push((name, v));
        }
    }
    let state = match p.str("state")? {
        Some(s) => Some(Alertness::from_name(s).ok_or_else(|| {
            bad(format!(
                "`state` is \"{}\"; it must be one of {}",
                excerpt(s),
                Alertness::NAMES.join(", ")
            ))
        })?),
        None => None,
    };
    let mut thresholds = Vec::new();
    for (name, _) in THRESHOLDS {
        let Some(s) = p.str(name)? else {
            continue;
        };
        let level = Alertness::from_name(s).ok_or_else(|| {
            bad(format!(
                "`{name}` is \"{}\"; it must be one of {}",
                excerpt(s),
                Alertness::NAMES.join(", ")
            ))
        })?;
        thresholds.push((name, level));
    }
    let graph = p.str("graph")?.map(str::to_owned);
    let crouch_when_wary = p.bool("crouch_when_wary")?;
    // The `held` block: its seconds, and its tries as a whole number.
    let mut held = gamecraft_world::HeldRule::default();
    let mut held_given: Vec<&str> = Vec::new();
    for (name, min, max, unit) in HELD {
        let Some(v) = number(&p, name, min, max, unit)? else {
            continue;
        };
        if name == "held_tries" {
            whole(name, v, min, max)?;
            held.tries = v as u8;
        } else {
            held.after_s = v;
        }
        held_given.push(name);
    }
    if given.is_empty()
        && state.is_none()
        && thresholds.is_empty()
        && graph.is_none()
        && held_given.is_empty()
        && crouch_when_wary.is_none()
    {
        let names: Vec<&str> = NUMBERS.iter().map(|n| n.0).collect();
        return Err(bad(format!(
            "nothing to set; give at least one of {}, `wary_at`, `alert_at`, `state`, `graph`, \
             `held_after_s`, `held_tries` or `crouch_when_wary`",
            names.join(", ")
        )));
    }
    let targets = order_targets(&edit.world, &p)?;
    let mut set = Vec::new();
    for id in targets {
        let entity = edit
            .world
            .entity_mut(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        let mut b: Behaviour = entity.behaviour().cloned().unwrap_or_default();
        for (name, v) in &given {
            put(&mut b, name, *v);
        }
        for (name, level) in &thresholds {
            match *name {
                "wary_at" => b.wary_at = *level,
                _ => b.alert_at = *level,
            }
        }
        if let Some(a) = state {
            b.alertness = a;
        }
        if let Some(c) = crouch_when_wary {
            b.crouch_when_wary = c;
        }
        if let Some(g) = &graph {
            b.graph = g.clone();
        }
        if !held_given.is_empty() {
            // What is left out keeps what the block had, else the default.
            let mut rule = gamecraft_world::HeldRule::or_default(b.held.as_ref());
            for name in &held_given {
                match *name {
                    "held_after_s" => rule.after_s = held.after_s,
                    _ => rule.tries = held.tries,
                }
            }
            b.held = Some(rule);
        }
        let summary = json!({"id": id.0, "name": entity.name, "behaviour": numbers_json(&b)});
        entity.set_component(Component::Behaviour(b));
        entity
            .validate()
            .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", entity.name)))?;
        set.push(summary);
    }
    Ok(json!({ "set": set }))
}

fn inspect_spec() -> CommandSpec {
    spec(
        "ai.inspect",
        "Inspect AI",
        "What a character's behaviour is made of and, while playing, what it knows and feels: \
         its numbers (skill, precision, spot time, aim, courage, cover, calm), the times and \
         aim error they make now, its state, its alertness, its stress from near misses, its \
         knowledge of every enemy it noticed (0 to 1, whether it sees it now, where it last \
         knew it to be, and where the knowledge came from: `from` is the member of its team \
         that told it, null while it knows it by itself), the cover it chose (the point, the \
         corners on the way, its peek point, its protection from the threats, as the query weighed it and as sight finds it \
         once it is down there, its concealment \
         by the plants, what it does there (`phase`), which of the threats it knows see it now, \
         each from where it was last known (`seen_by`), and why it moves or stays (`why`: \
         to_cover, step_back, pause, suppressed, no_rounds, wounded, expects, no_peek, in_leaves, \
         nothing_hides_it, step_out or at_peek), and behind a hedge or a fallen trunk its `source` \
         and the `stance` it goes down into there) and, for a patrol, its mode: `calm` (it walks \
         its route), `wary` (it walks at its pace, pauses at the corners and looks towards \
         the last shot it heard, `noise`, or the enemy it last knew) or `alert` (it left its \
         route to search there); `squad` is the team it is a member of, with its role; \
         `graph` is the state machine it decides with: the one the behaviour names (`named`, \
         null for the engine's own), the one it runs or would run (`id`; the engine's own \
         when the one it names cannot be run: `refused` says why) and, while playing, its \
         state with the doing, what the last step was fed and what it found odd \
         (`design/state-machines.md`); `waits_for_cover_since` is there only while it waits its \
         turn to search for cover: the tick it asked in, when the searches of a tick were used \
         up; `voice` is there only while it remembers the last voice of its side it heard \
         (2026-12-30: a friend's cry moves a behaviour not at all, and is kept instead): whose \
         it was, where it started and the tick it reached the ear; `drive` is its order to \
         drive while it has one \
         (ai.drive). While editing, the running parts are null; a character \
         without a behaviour has `behaviour` null (`design/ai.md`).",
        vec![param("entity", T::Entity, "The character: its id or name.").required()],
        "{id, name, team, playing, behaviour: {skill, precision, ...} | null, effective: \
         {reaction_s, spot_time_s, aim_error_mrad} | null, state: {state, ...} | null, \
         alertness, stress, knowledge: [{entity, name, knowledge, seen, last_known, from, \
         since_tick}], cover: {point, via, peek, protection, concealment, score, phase, \
         left_s, seen_by, why, source?, stance?} | null, patrol: {mode, pause_left_s, noise} | null, \
         voice: {entity, name, point, tick}?, \
         squad: {id, name, leader, role, rank} | null, graph: {named, id, own, state: {id, \
         doing, time_s, since_s}, fed: \
         {name: value}, problems, refused} | null, drive: {to, speed_mps, arrived, gave_up, \
         since_tick, distance_m, vehicle, seat} | null, waits_for_cover_since?, taken_over}",
        json!({"entity": "Scout"}),
    )
    .query()
}

/// A point list of the corners of a way.
fn via_json(c: &cover::CoverPoint) -> Vec<[f64; 3]> {
    c.via.iter().flatten().copied().collect()
}

fn inspect(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let id = p
        .entity_named("entity", world)?
        .ok_or_else(|| bad("missing `entity`, the character (id or name)"))?;
    let e = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    if e.character().is_none() {
        return Err(failed(format!(
            "`entity` names entity {id} (\"{}\"), which is not a character; only characters \
             have a behaviour",
            e.name
        )));
    }
    let sim = session.live();
    let ai = sim.and_then(|s| s.ai(id));
    let behaviour = e.behaviour();
    let effective = behaviour.map(|b| {
        let tf = ai::time_factor(b.skill);
        let (settled, stress) = ai.map_or((0.0, 0.0), |a| (a.aim_settled_s, a.stress));
        json!({
            "reaction_s": b.reaction_s * tf,
            "spot_time_s": b.spot_time_s * tf,
            "aim_error_mrad": ai::aim_error_mrad(b, settled, stress),
        })
    });
    let knowledge: Vec<Value> = ai
        .map(|a| {
            a.knowledge
                .iter()
                .map(|(other, k)| {
                    json!({
                        "entity": other.0,
                        "name": world.entity(*other).map(|o| o.name.as_str()),
                        "knowledge": k.knowledge,
                        "seen": k.seen,
                        "last_known": k.last_known,
                        "from": k.from.map(|f| f.0),
                        "since_tick": k.since,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let squad = crate::team_cmds::squad_of(world, id);
    let cover = ai.and_then(|a| a.cover).map(|c| {
        let (phase, left_s) = match c.phase {
            gamecraft_sim::CoverPhase::Move { left_s } => ("move", left_s),
            gamecraft_sim::CoverPhase::Hide { left_s } => ("hide", left_s),
            gamecraft_sim::CoverPhase::Peek { left_s } => ("peek", left_s),
        };
        let now = sim.and_then(|s| s.cover_now(id));
        // Where the cover comes from and the stance it needs are said where they are not the
        // ones every cover always had (a shape, standing), so that the text of every other
        // cover is the one it was.
        let mut value = json!({
            "point": c.at.point,
            "via": via_json(&c.at),
            "peek": c.at.peek,
            "protection": c.at.protection,
            "concealment": c.at.concealment,
            "score": c.at.score,
            "phase": phase,
            "left_s": left_s,
        });
        let Some(object) = value.as_object_mut() else {
            return value;
        };
        if let Some(now) = &now {
            let seen_by: Vec<u64> = now.seen_by.iter().map(|t| t.0).collect();
            object.insert("seen_by".into(), json!(seen_by));
            object.insert("why".into(), json!(now.why.name()));
        }
        if matches!(
            c.at.source,
            cover::CoverSource::Hedge | cover::CoverSource::Trunk
        ) {
            object.insert("source".into(), json!(c.at.source));
        }
        if c.at.stance != gamecraft_sim::Stance::Stand {
            object.insert("stance".into(), json!(c.at.stance));
        }
        value
    });
    // What a patrol is doing with its alertness, from what it knows now; null for any other
    // mode and while editing.
    let patrol = match (ai, behaviour) {
        (Some(a), Some(b)) if b.mode == BehaviourMode::Patrol => json!({
            "mode": a.patrol.mode(a, b).name(),
            "pause_left_s": a.patrol.pause_s,
            "noise": a.patrol.noise.map(|n| n.point),
        }),
        _ => Value::Null,
    };
    let mut answer = json!({
        "id": id.0,
        "name": e.name,
        "team": team_of(e),
        "playing": sim.is_some(),
        "behaviour": behaviour.map(numbers_json),
        "effective": effective,
        "state": sim.map_or(Value::Null, |s| behaviour_json(s, id)),
        "alertness": ai.map(|a| a.alertness.name()),
        "stress": ai.map(|a| a.stress),
        "knowledge": knowledge,
        "cover": cover,
        "patrol": patrol,
        "squad": squad,
        "graph": behaviour.map(|b| graph_json(session, sim, id, b)),
        "drive": sim.map_or(Value::Null, |s| drive_json(s, id)),
        "taken_over": sim.is_some_and(|s| s.is_taken_over(id)),
    });
    // Said only while it waits, so that the text of every other answer is the one it was.
    if let Some(since) = ai.and_then(|a| a.cover_waits_since)
        && let Some(object) = answer.as_object_mut()
    {
        object.insert("waits_for_cover_since".into(), json!(since));
    }
    // As it is: the last voice of its side it heard, said only while it remembers one.
    if let Some(voice) = sim.and_then(|s| s.brain(id)).and_then(|b| b.voice)
        && let Some(object) = answer.as_object_mut()
    {
        object.insert(
            "voice".into(),
            json!({
                "entity": voice.who.0,
                "name": world.entity(voice.who).map(|o| o.name.as_str()),
                "point": voice.point,
                "tick": voice.tick,
            }),
        );
    }
    Ok(answer)
}

/// The order that drives `id`, as `ai.inspect` shows it: where to, how fast, how it goes,
/// and how far the vehicle is from its point now.
pub(crate) fn drive_json(sim: &Sim, id: EntityId) -> Value {
    let Some(drive) = sim.drive(id) else {
        return Value::Null;
    };
    let seated = sim.seated(id);
    let (vehicle, distance) = seated.map_or((EntityId(0), 0.0), |seated| {
        let distance = sim.world().entity(seated.vehicle).map_or(0.0, |e| {
            let (dx, dz) = (drive.to[0] - e.position[0], drive.to[1] - e.position[2]);
            (dx * dx + dz * dz).sqrt()
        });
        (seated.vehicle, distance)
    });
    json!({
        "to": drive.to,
        "speed_mps": drive.speed_mps,
        "arrived": drive.arrived,
        "gave_up": drive.gave_up,
        "since_tick": drive.since_tick,
        "distance_m": distance,
        "vehicle": vehicle.0,
        "seat": crate::seat_cmds::seated(sim, id).map(|(seat, _)| seat.id.clone()),
    })
}

fn drive_spec() -> CommandSpec {
    spec(
        "ai.drive",
        "Drive",
        "Gives a character seated in a driver's seat the order to drive its vehicle to the \
         point `to` at `speed_mps`: every tick a pure-pursuit controller writes the steering \
         into its input and the throttle or brake towards the speed it wants, slowing into \
         its turns (3 m/s^2 sideways) and stopping within 2 m of the point (the brake stays on \
         from then on); an order that comes no closer for 30 s gives up the same way. `to` left \
         out or null ends the order, an input of the driver's own (sim.input) ends it too, and \
         so does the driver going down (since 2026-12-28: from that tick its seat asks nothing, \
         as an empty seat, and nothing brakes the vehicle; the reason is among the next \
         sim.step's `problems`). The controller sees neither the road nor what stands on it and \
         never reverses: a \
         point straight behind it is reached in a turn to the left. The same vehicle, speed \
         and point give the same input on every run. ai.inspect shows the order (`drive`) and \
         how far the vehicle is from its point. Refused, by name, for a character on foot or \
         in no driver's seat, a driver that is down (until it is up again), a vehicle without \
         steering or driven wheels, a point outside the \
         world or a speed out of range. While playing only.",
        vec![
            param("entity", T::Entity, "The driver: its id or name.").required(),
            param(
                "to",
                T::Point2,
                "The point on the ground to drive to. Left out or null: the order ends.",
            ),
            param(
                "speed_mps",
                T::Number,
                &format!(
                    "The speed to drive at, 0 to {DRIVE_SPEED_MAX_MPS}. Left out, \
                     {DRIVE_SPEED_DEFAULT_MPS}."
                ),
            )
            .unit("m/s"),
        ],
        "{entity, drive: {to, speed_mps, arrived, gave_up, since_tick, distance_m, vehicle, seat}}",
        json!({"entity": "Scout", "to": [0, -20], "speed_mps": 6}),
    )
    .play()
}

fn drive(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    // `to` left out or null ends the order: nothing else is looked at.
    let Some(to) = p.point2("to")? else {
        sim.set_drive(id, None, None)
            .map_err(|why| failed(why.to_string()))?;
        return Ok(json!({"entity": id.0, "drive": Value::Null}));
    };
    sim.set_drive(id, Some(to), p.f64("speed_mps")?)
        .map_err(|why| failed(why.to_string()))?;
    Ok(json!({"entity": id.0, "drive": drive_json(sim, id)}))
}

/// The state machine a behaviour decides with ([`gamecraft_sim::GraphRun`]): the graph the
/// behaviour names (`null`: the engine's own), the one it runs or would run (the engine's own
/// again when the one it names cannot be run: `refused` says why), and while playing the
/// state it is in with its doing, what the last step was fed and what it found odd.
fn graph_json(session: &Session, sim: Option<&Sim>, id: EntityId, b: &Behaviour) -> Value {
    let run = sim.and_then(|s| s.behaviour_graph(id));
    let (machine_id, own, refused): (Value, Value, Value) = match run {
        Some(r) => (json!(r.machine.id), json!(r.own), json!(r.refused)),
        // While editing: the graph it would run with the graphs there are, and why it would
        // run the engine's own.
        None => {
            let (id, own, refused) = session.graphs.resolves(&b.graph);
            (json!(id), json!(own), json!(refused))
        }
    };
    let state = run.map(|run| {
        let state = run
            .instance
            .current()
            .and_then(|s| run.machine.states.get(s));
        json!({
            "id": state.map(|s| s.id.as_str()),
            "doing": state.and_then(|s| s.clip.as_deref()),
            "time_s": run.instance.layers().last().map(|l| l.time_s),
            "since_s": run.instance.layers().last().map(|l| l.since_s),
        })
    });
    json!({
        "named": if b.graph.is_empty() { Value::Null } else { json!(b.graph) },
        "id": machine_id,
        "own": own,
        "state": state,
        "fed": run.map(|r| r.fed.to_json(&r.machine)),
        "problems": run.map(|r| json!(r.problems)),
        "refused": refused,
    })
}

fn cover_spec() -> CommandSpec {
    spec(
        "query.cover",
        "Cover",
        &format!(
            "Where a character (or a character standing at `position`) can take cover from \
             threats, with the simulation's own cover query, scored best first: candidates \
             where it stands (of a character seated in a seat that says where its eyes are, \
             the place it sits, weighed as it sits: by its seated eyes and chest), around \
             every solid shape and model within `radius_m`, and on \
             two rings at half and all of it; `protection` is the share of the threats (at \
             most {MAX_COVER_THREATS}) that cannot see it there, neither its eyes nor its chest \
             (as a character's sight judges, design/ballistics.md, Perception: the same rays \
             as the simulation's sight and rounds; terrain, shapes and models block, and a door \
             that stands open (door.open) is met where its panel stands, in a document as in a \
             running world; what hides \
             the chest only is no cover) and `concealment` what the plants along their lines of \
             sight take away of it, 0 to 1 (the mean over the threats of 1 - visibility, as a \
             character's sight counts the leaves; 0 with none); a behaviour takes a candidate \
             with any protection before one that only conceals (at least \
             {MIN_CONCEALMENT}), and scores `2 * (protection + concealment_weight * \
             concealment)`: in a bush (source \"plant\": the plant's own place, or behind it \
             as the first threat sees it) when no cover is in reach. A hedge is a wall of \
             leaves: plants of a species the library grows as a hedge (its category in \
             species.list), standing within 2 m of the next, are one line, and the places \
             behind the row come as source \"hedge\", scored as concealment. A solid cylinder \
             lying on its side is a fallen trunk: the places behind it come as source \
             \"trunk\" with the `stance` that fits under it (crouch, prone), weighed with the \
             body in that stance; every other candidate says `stance: \"stand\". `reachable` whether it \
             can walk there (straight or round one or two corners of the solid in the way, \
             `via`; null when not checked, the 8 best only), `peek` where it steps to fire at \
             the first threat (the 8 best reachable only), `crowding` how near friends are, \
             and `protected_by` the entity of the solid that protects it (the one that blocks \
             the lines of the most threats it is hidden from; null for the relief of the \
             terrain, or with no protection). `threat` is a point [x, y, z] or an entity (a character's eyes: where it sees \
             from, its seat's too while it sits in one that says where they are); left out, the \
             threats the character's behaviour knows of while playing (knowledge from \
             {REACT_KNOWLEDGE}), each from where it sees. A read (`design/ai.md`)."
        ),
        vec![
            param(
                "entity",
                T::Entity,
                "The character looking for cover: its id or name. Or give `position`.",
            ),
            param(
                "position",
                T::Point3,
                "Where a default character stands (its feet), instead of `entity`.",
            )
            .unit("m"),
            param(
                "threat",
                T::Any,
                "Whom to hide from: a point [x, y, z] in metres or an entity (id or name).",
            ),
            param(
                "radius_m",
                T::Number,
                "How far around to look, above 0 and at most 100; default the behaviour's \
                 cover_search_m when above 0, else 15.",
            )
            .unit("m"),
            param("limit", T::Integer, "Most candidates listed, 1 to 64.")
                .default(json!(DEFAULT_COVER_LIMIT)),
        ],
        "{from: [x, y, z], radius_m, threats: [{point, entity}], count, candidates: [{point, \
         source: \"here\" | \"solid\" | \"plant\" | \"ring\", protection, concealment, \
         distance_m, via: [[x, y, z], ...], reachable, peek, crowding, score, \
         protected_by}]}",
        json!({"entity": "Scout", "threat": [0, 1.5, -30]}),
    )
    .query()
}

/// Where the entity `e` sees from: a character's eyes as the running world `sim` has them
/// (`Sim::eye`: where its posture puts them, and where the seat puts them of one seated in a
/// seat that says so, `design/physics.md`, *Seats*; since 2026-12-09), else where a standing
/// one has them (the simulation's sight starts there, `design/ballistics.md`, *Perception*;
/// until 2026-12-06 a threat was its chest, half a metre lower, and a wall to the neck
/// counted as cover from a character that saw over it); the chest of anything else.
fn eye_of(e: &Entity, sim: Option<&gamecraft_sim::Sim>) -> [f64; 3] {
    match e.character() {
        Some(character) => sim.and_then(|s| s.eye(e.id)).unwrap_or_else(|| {
            gamecraft_sim::Posture::default().eye(e.position, e.rotation_y_deg, character)
        }),
        None => aim_point(e),
    }
}

/// The threat `threat` names, `None` when it is left out.
fn threat_param(
    p: &Params<'_>,
    world: &World,
    me: Option<EntityId>,
    sim: Option<&gamecraft_sim::Sim>,
) -> Result<Option<Threat>, CommandError> {
    let Some(v) = p.value("threat") else {
        return Ok(None);
    };
    if v.is_array() {
        let point = p
            .point3("threat")?
            .ok_or_else(|| bad("`threat` must be a point [x, y, z] in metres, or an entity"))?;
        return Ok(Some(Threat {
            point,
            entity: None,
        }));
    }
    if !(v.is_string() || v.is_u64()) {
        return Err(bad(format!(
            "`threat` is {}; it must be a point [x, y, z] in metres, or an entity (its id or \
             name)",
            excerpt(&v.to_string())
        )));
    }
    let id = p
        .entity_named("threat", world)?
        .ok_or_else(|| bad("missing `threat`"))?;
    if Some(id) == me {
        return Err(bad(format!(
            "`threat` is the character itself (entity {id}); give another entity or a point"
        )));
    }
    let e = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    Ok(Some(Threat {
        point: eye_of(e, sim),
        entity: Some(id),
    }))
}

/// Where the friends of `e` stand: of its side, or of one that stands to it as `friend`
/// ([`gamecraft_sim::behaviour::stand_of`]).
fn friends_of(world: &World, e: &Entity) -> Vec<[f64; 2]> {
    world
        .entities()
        .filter(|o| o.id != e.id && o.character().is_some() && !o.is_down())
        .filter(|o| stand_of(world, e, o) == Relation::Friend)
        .map(|o| [o.position[0], o.position[2]])
        .collect()
}

fn cover(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let entity = p.entity_named("entity", world)?;
    let position = p.point3("position")?;
    let me = match (entity, position) {
        (Some(_), Some(_)) => {
            return Err(bad(
                "give `entity` or `position`, not both: `position` is for a character that is \
                 not there",
            ));
        }
        (None, None) => {
            return Err(bad(
                "missing `entity` (the character looking for cover) or `position` (where one \
                 would stand)",
            ));
        }
        (Some(id), None) => {
            let e = world
                .entity(id)
                .ok_or_else(|| failed(format!("no entity {id}")))?;
            if e.character().is_none() {
                return Err(failed(format!(
                    "`entity` names entity {id} (\"{}\"), which is not a character; give a \
                     character or a `position`",
                    e.name
                )));
            }
            Some(e)
        }
        (None, Some(_)) => None,
    };
    let character = me.and_then(Entity::character).cloned().unwrap_or_default();
    let posture = me
        .and_then(|e| session.live().and_then(|s| s.posture(e.id).copied()))
        .unwrap_or_default();
    let feet = me.map_or(position.unwrap_or([0.0; 3]), |e| e.position);
    let radius = match p.f64("radius_m")? {
        Some(r) if r > 0.0 && r <= COVER_SEARCH_MAX_M => r,
        Some(r) => {
            return Err(bad(format!(
                "`radius_m` is {r}; it must be above 0 and at most {COVER_SEARCH_MAX_M} metres"
            )));
        }
        None => me
            .and_then(Entity::behaviour)
            .map(|b| b.cover_search_m)
            .filter(|r| *r > 0.0)
            .unwrap_or(DEFAULT_COVER_SEARCH_M),
    };
    let limit = p.u64("limit")?.unwrap_or(DEFAULT_COVER_LIMIT);
    if limit == 0 || limit > MAX_COVER_CANDIDATES as u64 {
        return Err(bad(format!(
            "`limit` is {limit}; it must be from 1 to {MAX_COVER_CANDIDATES}"
        )));
    }
    let me_id = me.map(|e| e.id);
    let threats: Vec<Threat> = match threat_param(&p, world, me_id, session.live())? {
        Some(t) => vec![t],
        None => {
            // Each from where it sees: a standing character's eyes over where it was last
            // known, and the seated eyes of one that sits in a seat that says where they are.
            let known = me_id
                .and_then(|id| {
                    let sim = session.live()?;
                    Some(sim.ai(id)?.threats(|id| sim.eye_rise(id)))
                })
                .unwrap_or_default();
            if known.is_empty() {
                return Err(bad(
                    "missing `threat`: a point [x, y, z] or an entity to hide from (without it, \
                     the character's behaviour must know of a threat while playing)",
                ));
            }
            known
        }
    };
    let friends = me.map(|e| friends_of(world, e)).unwrap_or_default();
    let ask = CoverAsk {
        me: me_id,
        feet,
        height_m: posture.collider_height(&character),
        chest_m: posture.chest([0.0; 3], 0.0, &character)[1],
        eye_m: posture.eye_height(&character),
        radius_m: character.radius_m,
        search_m: radius,
        threats: &threats,
        friends: &friends,
        concealment_weight: me
            .and_then(Entity::behaviour)
            .map_or(DEFAULT_CONCEALMENT_WEIGHT, |b| b.concealment_weight),
        towards: None,
        upright: posture.upright,
        // In a seat that says where its eyes are, where it sits is weighed as it sits.
        seated: session
            .live()
            .and_then(|sim| me_id.and_then(|id| sim.seated_body(id))),
    };
    let found = match session.live() {
        Some(sim) => sim.cover(&ask),
        // The document's shapes and models, gathered once between two changes
        // (`Session::cover_world`), and the document as its queries read it with its spatial
        // index (`Session::with_query_world`: a door that stands open where its panel
        // stands): what a gather for this question alone answers (`cover::evaluate_world`),
        // without walking the world for each.
        None => {
            let kept = session.cover_world();
            session.with_query_world(|read, index| {
                cover::evaluate_kept(
                    &kept,
                    read,
                    session.current_heights(),
                    index,
                    &session.plant_species(),
                    &ask,
                )
            })
        }
    };
    let count = found.len();
    let candidates: Vec<Value> = found
        .iter()
        .take(usize::try_from(limit).unwrap_or(MAX_COVER_CANDIDATES))
        .map(|c| {
            json!({
                "point": c.point,
                "source": c.source,
                "stance": c.stance,
                "protection": c.protection,
                "concealment": c.concealment,
                "distance_m": c.distance_m,
                "via": via_json(c),
                "reachable": c.reachable,
                "peek": c.peek,
                "crowding": c.crowding,
                "score": c.score,
                "protected_by": c.protected_by.map(|id| id.0),
            })
        })
        .collect();
    Ok(json!({
        "from": feet,
        "radius_m": radius,
        "threats": threats
            .iter()
            .map(|t| json!({"point": t.point, "entity": t.entity.map(|id| id.0)}))
            .collect::<Vec<_>>(),
        "count": count,
        "candidates": candidates,
    }))
}
