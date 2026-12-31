//! Treatment as a command (`docs/design/ballistics.md`, *Treatment by one key*):
//! `body.treat`, which makes a character apply a treatment between two ticks, as a press of a
//! key does through an action and a trigger, beside `sim.input`'s `treat` as `body.take`
//! stands beside `grab`. A zone or an item left out is chosen by the simulation's one rule
//! (`gamecraft_sim::Sim::default_treat`), the same for the input, the command and an AI; the
//! answer says what was chosen. The same refusals and events as the input, a sentence for
//! every refusal. In a session of peers it runs inside a tick, from a trigger or a script, on
//! every peer alike; from the host's level the gate refuses it (`crate::rollback`).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::{MAX_TREAT_S, Sim, SimError, Treat, TreatKind, Treating};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: treat_spec,
    handler: Handler::Play(treat),
}];

/// How the simulation says what a wound is to a body, in the words of `body.treat`: the
/// simulation names the fields of the input's `treat` (`treat.zone`); the command's are its
/// own (`zone`), and the treater is `by`, not `entity`.
fn refused(error: SimError) -> CommandError {
    let said = match error {
        SimError::BadInput(why) => why,
        SimError::NoEntity(id) => return failed(format!("no entity {id} in the running world")),
        SimError::NotACharacter(id) => {
            return failed(format!(
                "`by` names {id}, which has no `character` component: a character treats"
            ));
        }
        other => other.to_string(),
    };
    failed(
        said.replace("`treat.", "`")
            .replacen("`entity` names", "`by` names", 1),
    )
}

/// The kind named by `kind`, as the input's `treat.kind` reads it.
fn kind_of(p: &Params<'_>) -> Result<Option<TreatKind>, CommandError> {
    let Some(name) = p.str("kind")? else {
        return Ok(None);
    };
    let kinds = TreatKind::ALL.iter().map(|k| k.name());
    let names: Vec<&str> = kinds.clone().collect();
    Ok(Some(TreatKind::parse(name).ok_or_else(|| {
        let hint = crate::spec::nearest(name, kinds)
            .map(|n| format!("; did you mean `{n}`?"))
            .unwrap_or_default();
        bad(format!(
            "`kind` is {}, which is not a treatment; the kinds are {}{hint}",
            crate::spec::excerpt(name),
            names.join(", ")
        ))
    })?))
}

fn treat_spec() -> CommandSpec {
    spec(
        "body.treat",
        "Treat A Wound",
        "The character `by` applies a treatment to the character `target`, as a press of a key \
         does through an action of the record and a trigger on it \
         (`docs/design/ballistics.md`, Treatment by one key): from now on `by` \
         stands still, hands free, within reach, until the application is done, and then the \
         treatment acts as `sim.input`'s `treat` does (a tourniquet stops its zone's bleeding \
         whole, a dressing a share of it, a splint raises a limb's function, a broken bone \
         included: the bone stays broken, and the leg carries weight at a walk, never runs \
         or jumps, a heal restores \
         health and blood, a revive stands a character that is down and alive up). A \
         `treating` event says when it will be done and a `treated` event when it is; an \
         input that moves, jumps, vaults or fires, a hit, a fall or a target out of reach \
         interrupts it (`treatment_interrupted`) and nothing is applied. `target` left out is \
         `by` itself (self-aid). `item` names a treatment item `by` carries (its prefab's id \
         or its name), whose `treatment` says the kind, the zones, the seconds and the effect, \
         and one unit of which is used up when it is done; or `kind` is \"tourniquet\" with \
         `duration_s`, the game's seconds, for a tourniquet without an item, and `remove: \
         true` takes one off. Left out, the simulation chooses by one rule, the input's too: \
         `zone` is the worst wound the kind can treat (a tourniquet and a dressing on the \
         zone that bleeds most, a splint on the limb that works worst; ties by the body's \
         zone order), and `item`, with no kind named, is chosen with its zone, the worst \
         wound first: the worst zone where a carried tourniquet or a dressing has work is \
         the zone treated, with a tourniquet when a carried one goes on it and it bleeds \
         heavy (alone it would down the body within ten minutes), else with a dressing (ties \
         by slot order); where only a tourniquet goes on the worst zone and it bleeds light, \
         the dressing goes on the worst zone where one has work; where nothing bleeds that a \
         carried tourniquet or a dressing treats, the carried splint goes on the limb that \
         works worst, a broken bone included (since 2026-12-31: a leg a round broke without \
         opening a wound that bleeds is splinted by a press). With `kind` and no `item`, \
         the carried item of that kind. The answer \
         says the zone, the kind and the item chosen, and `treating`. Refused with a sentence \
         for a treater that is down, moving, in the air, firing or dragging a body, a target \
         that died or is out of reach, a zone with nothing to do, nothing the kind can treat, \
         and nothing of the kind carried (a light bleeding with a tourniquet only: the \
         sentence says `kind` forces one). In a session of peers the command runs inside a \
         tick, from a trigger or a script, on every peer alike, and is refused from the \
         host's level (`docs/design/rollback.md`).",
        vec![
            param(
                "by",
                T::Entity,
                "The character that treats: its id or name.",
            )
            .required(),
            param(
                "target",
                T::Entity,
                "The character treated: its id or name. Left out: `by` itself.",
            ),
            param(
                "zone",
                T::String,
                "The zone of the target's body, as the body names it (`leg_right`). Left out: \
                 the worst wound the kind can treat.",
            ),
            param(
                "item",
                T::String,
                "A treatment item `by` carries, by its prefab's id or its name. Left out: the \
                 carried one the worst wound asks for, as the summary says.",
            ),
            param(
                "kind",
                T::String,
                "What is applied: `tourniquet`, `dressing`, `splint`, `heal` or `revive`. With \
                 `duration_s` and no `item`: a tourniquet in the game's seconds. With neither: \
                 the carried item of that kind.",
            ),
            param(
                "duration_s",
                T::Number,
                "How long the application takes, seconds, 0 to 600, with `kind` and no `item`. \
                 Left out with an item, whose `duration_s` it is.",
            ),
            param(
                "remove",
                T::Boolean,
                "Take the tourniquet off `zone` instead of putting one on. Default false.",
            ),
        ],
        "{by, target, zone, kind, item?, remove?, treating}",
        json!({"by": "Scout", "target": "Patient"}),
    )
    .play()
}

/// The application `who` applies, as the answer says it; `null` while it applies none (one
/// that takes no time is done at once).
fn applying(sim: &Sim, who: EntityId) -> Value {
    sim.applying(who)
        .map(|treating| treating_json(&treating, sim.tick()))
        .unwrap_or(Value::Null)
}

/// As `sim.state` shows the treatment a character applies, with who is treated.
fn treating_json(treating: &Treating, tick: u64) -> Value {
    crate::play_cmds::treating_json(treating, tick, true)
}

fn running(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

fn treat(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let world = sim.world();
    let by = p
        .entity_named("by", world)?
        .ok_or_else(|| bad("missing `by` (id or name)"))?;
    let target = p.entity_named("target", world)?.unwrap_or(by);
    let kind = kind_of(&p)?;
    let duration_s = p.f64("duration_s")?;
    if let Some(seconds) = duration_s
        && !(0.0..=MAX_TREAT_S).contains(&seconds)
    {
        return Err(bad(format!(
            "`duration_s` is {seconds}; it must be from 0 to {MAX_TREAT_S} seconds, how long \
             the application takes"
        )));
    }
    let asked = Treat {
        target,
        zone: p.str("zone")?.map(str::to_owned),
        item: p.str("item")?.map(str::to_owned),
        kind,
        duration_s,
        remove: p.bool("remove")?.unwrap_or(false),
    };
    // What the rule chooses, for the answer: the same the treatment reads.
    let chosen = sim.default_treat(by, &asked).map_err(refused)?;
    sim.treat(by, asked).map_err(refused)?;
    session.bump_view();
    let sim = running(session)?;
    // What started says the kind and the zone (a treatment done at once is read before the
    // tick takes it); the item is the one the rule chose, a tourniquet by its kind has none.
    let started = sim.applying(by);
    let (kind, zone) = match started.as_ref() {
        Some(treating) => (Some(treating.kind), Some(treating.zone.clone())),
        None => (chosen.kind, chosen.zone),
    };
    let mut answer = json!({
        "by": by.0,
        "target": target.0,
        "zone": zone.unwrap_or_default(),
        "kind": kind.unwrap_or(TreatKind::Tourniquet).name(),
        "treating": applying(sim, by),
    });
    if let Some(object) = answer.as_object_mut() {
        if let Some(item) = chosen.item {
            object.insert("item".to_owned(), json!(item));
        }
        if chosen.remove {
            object.insert("remove".to_owned(), json!(true));
        }
    }
    Ok(answer)
}
