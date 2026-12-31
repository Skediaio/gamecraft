//! Something that goes off (`docs/design/burst.md`): `burst.set_off`, which a game master, a
//! trigger or a script sets one off with, and what `sim.state` says of the bursts of a running
//! world. The mechanism is the simulation's (`gamecraft_sim::burst`).

use std::sync::Arc;

use gamecraft_sim::Sim;
use gamecraft_sim::burst::SetOff;
use gamecraft_world::limits::EFFECT_NONE;
use gamecraft_world::{Burst, EntityId, SurfaceSays, World};
use serde_json::{Value, json};

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: set_off_spec,
    handler: Handler::Play(set_off),
}];

/// The notation of the bursts of a running world in `sim.state`.
pub(crate) const BURSTS_DOC: &str = "{fuzes: [{item, who, left_s}], waiting, dropped, \
    live_fragments}";

fn set_off_spec() -> CommandSpec {
    spec(
        "burst.set_off",
        "Set Off Burst",
        "Sets off a burst in the running world, in its next tick: at a point (`at`) or at an \
         entity (`entity`), with a `burst` given here or that of a `round` of the ammunition \
         catalog. An entity that is an item with a `fuze` goes off as itself when neither is \
         given, and is gone. The pressure hurts every body with `health` in its reach by \
         distance and by the share of it the burst sees (nothing goes behind a solid) and \
         pushes the rigid bodies; the fragments are rounds from the next tick on. The `burst` \
         event says what it did, the `hit` events of its fragments name its number, and `who` \
         is whose doing all of it is. At most 16 go off in a tick, the rest in the ticks after; \
         refused while 256 wait. It does nothing by pressure to the zones of a vehicle \
         (fragments do) and sets no other off (design/burst.md).",
        vec![
            param(
                "at",
                T::Point3,
                "Where, a world point [x, y, z]; this or `entity`.",
            )
            .unit("m"),
            param(
                "entity",
                T::Entity,
                "The entity it goes off at: its id or name; this or `at`. In the middle of it, \
                 and its solid is no cover from it.",
            ),
            param(
                "burst",
                T::Object,
                "What goes off: {pressure?: {charge_kg, damage?, none_kpa?, full_kpa?, end_m}, \
                 fragments?: {count, mass_kg, speed_mps, ballistic_coefficient, \
                 damage_per_joule?, diameter_mm?, penetrator?, tissue_depth_m?, \
                 penetration_mm?, penetration_ref_mps?, max_flight_s?}, effect?, sound?: \
                 {level_db, event?, ai_hears?}, by_surface?: {<material>: {effect?, \
                 sound_event?}}} (design/burst.md).",
            ),
            param(
                "round",
                T::String,
                "The ammunition whose `burst` goes off, by its id in the catalog; this or \
                 `burst`.",
            ),
            param(
                "who",
                T::Entity,
                "Whose doing it is: the `who` of the burst and the `shooter` of its fragments. \
                 Left out, nobody's.",
            ),
        ],
        "{at: [x, y, z], entity?, who (null for nobody's), waiting (how many bursts wait for the \
         next tick, this one among them)}",
        json!({"at": [0, 1, -30], "burst": {
            "pressure": {"charge_kg": 0.2, "end_m": 8},
            "fragments": {"count": 60, "mass_kg": 0.0005, "speed_mps": 900,
                          "ballistic_coefficient": 12, "diameter_mm": 4},
            "effect": "dust",
            "sound": {"level_db": 165}
        }}),
    )
    .play()
}

/// Refuses an effect preset the world does not have, naming the nearest it has.
fn known_effects(world: &World, burst: &Burst) -> Result<(), CommandError> {
    let of_surfaces = burst
        .by_surface
        .values()
        .filter_map(|SurfaceSays { effect, .. }| effect.as_deref());
    for name in burst.effect.as_deref().into_iter().chain(of_surfaces) {
        if name == EFFECT_NONE || world.effect_preset(name).is_some() {
            continue;
        }
        let known: Vec<String> = world
            .effect_presets()
            .iter()
            .map(|p| p.id.clone())
            .collect();
        let near = nearest(name, known.iter().map(String::as_str))
            .map(|n| format!("; did you mean `{n}`?"))
            .unwrap_or_default();
        return Err(bad(format!(
            "`burst.effect` names no effect preset of this world: `{name}`{near} (effect.presets \
             lists them; `none` raises nothing)"
        )));
    }
    Ok(())
}

fn set_off(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let world = sim.world();
    let at = p.point3("at")?;
    let entity = p.entity("entity", world)?;
    let who = p.entity("who", world)?.unwrap_or(EntityId::NOBODY);
    let round = p.str("round")?;
    let burst = match (p.value("burst"), round) {
        (Some(_), Some(_)) => {
            return Err(bad(
                "`burst` and `round` are both given; give one: a burst of your own, or the \
                 round whose burst goes off",
            ));
        }
        (Some(value), None) => {
            let burst: Burst = serde_json::from_value(value.clone())
                .map_err(|e| bad(format!("`burst` is not a burst: {e}")))?;
            burst.validate("burst").map_err(|e| bad(e.to_string()))?;
            known_effects(world, &burst)?;
            Some(burst)
        }
        (None, Some(id)) => {
            let ammo = world.ammo(id).ok_or_else(|| {
                bad(format!(
                    "`round` names no ammunition of the catalog: `{id}` (the \
                     `ammo.json` of the project and its packs)"
                ))
            })?;
            let burst = ammo.burst.as_deref().cloned().ok_or_else(|| {
                bad(format!(
                    "`round` names `{id}`, which has no `burst` on its card"
                ))
            })?;
            Some(burst)
        }
        (None, None) => None,
    };
    let point = match (at, entity) {
        (Some(point), None) => point,
        (None, Some(id)) => {
            // A thing in a slot is where the one that holds it is.
            let holder = world.holder_of(id);
            let e = world
                .entity(holder)
                .ok_or_else(|| failed(format!("there is no entity {id}")))?;
            sim.middle_of(e)
        }
        _ => {
            return Err(bad(
                "give `at` (a world point) or `entity` (what it goes off at), one of the two",
            ));
        }
    };
    match (burst, entity) {
        (Some(burst), at) => {
            sim.set_off_burst(SetOff {
                point,
                burst: Arc::new(burst),
                round: round.map(str::to_owned),
                who,
                at,
            })
            .map_err(failed)?;
        }
        (None, Some(id)) if fuzed(world, id) => sim.end_fuze(id, who).map_err(failed)?,
        _ => {
            return Err(bad(
                "give `burst` (what goes off) or `round` (the ammunition whose burst it is); \
                 only an `entity` that is an item with a `fuze` has one of its own",
            ));
        }
    }
    let mut answer = json!({
        "at": point,
        "who": who.somebody(),
        "waiting": waiting(sim),
    });
    if let (Some(id), Some(object)) = (entity, answer.as_object_mut()) {
        object.insert("entity".into(), json!(id.0));
    }
    session.bump_view();
    Ok(answer)
}

fn fuzed(world: &World, id: EntityId) -> bool {
    world
        .entity(id)
        .and_then(gamecraft_world::Entity::item)
        .is_some_and(|item| item.fuze.is_some())
}

/// How many bursts go off from the next tick on: those that wait and the fuzes that end in it.
fn waiting(sim: &Sim) -> usize {
    let ending = sim
        .lit_fuzes()
        .iter()
        .filter(|fuze| fuze.left_s <= gamecraft_sim::DT)
        .count();
    sim.bursts_waiting().saturating_add(ending)
}

/// What `sim.state` says of bursts; `None` for a world in which nothing ever went off, whose
/// answer stays as it was.
pub(crate) fn bursts_json(sim: &Sim) -> Option<Value> {
    sim.has_bursts().then(|| {
        json!({
            "fuzes": sim.lit_fuzes(),
            "waiting": sim.bursts_waiting(),
            "dropped": sim.bursts_dropped(),
            "live_fragments": sim.live_fragments(),
        })
    })
}
