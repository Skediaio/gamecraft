//! Plates that wear while playing (`docs/design/ballistics.md`, *Plates wear*):
//! `plate.set_wear` and `plate.replace`, the game master's commands on a plate a character
//! wears, which act on the running world between two ticks (recorded in the journal; the
//! document is untouched, as a limb's wound is), and the JSON of a plate's wear that
//! `entity.get` and `sim.state` show while any plate took something.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::Sim;
use gamecraft_world::EntityId;
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: set_wear_spec,
        handler: Handler::Play(set_wear),
    },
    Registration {
        spec: replace_spec,
        handler: Handler::Play(replace),
    },
];

/// The notation of a plate's state in the answers (`PLATE_DOC`).
pub(crate) const PLATE_DOC: &str = "{index, zone, material, thickness_m, wear, uniform, hits, \
    absorbed_j, failed, spots: [{along, right, front, lost_m}]}";

/// The `zone` and `plate` parameters the two commands share.
fn zone_param() -> crate::spec::ParamSpec {
    param(
        "zone",
        T::String,
        "The zone of the body the plate covers, as its hit zones name it (`thorax`).",
    )
    .required()
}

fn plate_param() -> crate::spec::ParamSpec {
    param(
        "plate",
        T::Integer,
        "Which plate over that zone: 0 for the first the `plates` component lists over it, 1 \
         for the next.",
    )
    .default(json!(0))
}

fn running(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

/// The plate `p` names on the entity `p` names, in the running simulation.
fn named(p: &Params<'_>, sim: &Sim) -> Result<(EntityId, String, usize), CommandError> {
    let id = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let zone = p
        .str("zone")?
        .ok_or_else(|| bad("missing `zone` (the zone of the body the plate covers)"))?
        .to_owned();
    let nth = usize::try_from(p.u64("plate")?.unwrap_or(0))
        .map_err(|_| bad("`plate` is too large; it is the place of a plate, 0 for the first"))?;
    Ok((id, zone, nth))
}

/// The plate as it is now, by the simulation's own account (fresh when nothing was done to
/// it); the simulation refused what is not there before this is asked.
fn plate_of(sim: &Sim, id: EntityId, zone: &str, nth: usize) -> Result<Value, CommandError> {
    match sim.worn_plate(id, zone, nth) {
        Some(plate) => Ok(json!(plate)),
        None => Err(failed(format!(
            "the plate over `{zone}` is gone; list what `{}` wears with entity.get",
            sim.world().entity(id).map_or("", |e| e.name.as_str())
        ))),
    }
}

/// Every plate of the character `id` that took something, as the answers list them; `None`
/// while none did, so an answer without plate wear is what it was.
pub(crate) fn plates_json(sim: &Sim, id: EntityId) -> Option<Value> {
    let worn = sim.worn_plates(id);
    (!worn.is_empty()).then(|| json!(worn))
}

/// Puts `plates` into the character's fields while any of its plates took something.
pub(crate) fn put_plates(fields: &mut Map<String, Value>, sim: &Sim, id: EntityId) {
    if let Some(plates) = plates_json(sim, id) {
        fields.insert("plates".to_owned(), plates);
    }
}

fn set_wear_spec() -> CommandSpec {
    spec(
        "plate.set_wear",
        "Set Plate Wear",
        "A game master damages or repairs a plate a character wears, between two ticks: \
         `wear` is the share of its thickness the plate has lost everywhere, 0 (fresh) to 1 \
         (nothing left anywhere). What rounds did to it is forgotten with it: its hits, the \
         energy it took and where they landed go. From the next tick a round meets what is \
         left: one that finds nothing left goes on into the zone under the plate. Only a plate \
         whose material declares `wear` can be set (`design/ballistics.md`, *Plates wear*); the \
         document is untouched, and `sim.stop` writes none of it. Refused for an entity \
         without plates, a zone no plate covers, a `plate` beyond those over the zone, a share \
         outside 0 to 1, and a plate whose material does not wear; nothing changes then.",
        vec![
            param("entity", T::Entity, "The character: its id or name.").required(),
            zone_param(),
            plate_param(),
            param(
                "wear",
                T::Number,
                "The share of the plate's thickness that is lost everywhere: 0 for a fresh \
                 plate, 0.5 for one that has half its thickness left, 1 for one that protects \
                 no more anywhere.",
            )
            .unit("share, 0 to 1")
            .required(),
        ],
        &format!("{{entity, plate: {PLATE_DOC}}}"),
        json!({"entity": "Scout", "zone": "thorax", "wear": 0.5}),
    )
    .play()
}

fn set_wear(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, zone, nth, wear) = {
        let sim = running(session)?;
        let (id, zone, nth) = named(&p, sim)?;
        let wear = p.f64("wear")?.ok_or_else(|| {
            bad("missing `wear` (the share of the plate's thickness lost, 0 to 1)")
        })?;
        (id, zone, nth, wear)
    };
    running(session)?
        .set_plate_wear(id, &zone, nth, wear)
        .map_err(bad)?;
    session.bump_view();
    let sim = running(session)?;
    Ok(json!({
        "entity": id.0,
        "plate": plate_of(sim, id, &zone, nth)?,
    }))
}

fn replace_spec() -> CommandSpec {
    spec(
        "plate.replace",
        "Replace Plate",
        "A game master puts a fresh plate where a worn one was, between two ticks: nothing is \
         kept of what the old one took, and from the next tick a round meets its whole \
         thickness. Only a plate whose material declares `wear` can be replaced thus (one of \
         another material stops every round the same way anyway). Replacing a plate that is \
         fresh already changes nothing. Refused for an entity without plates, a zone no plate \
         covers, a `plate` beyond those over the zone, and a plate whose material does not \
         wear; nothing changes then.",
        vec![
            param("entity", T::Entity, "The character: its id or name.").required(),
            zone_param(),
            plate_param(),
        ],
        &format!("{{entity, plate: {PLATE_DOC}}} (the fresh plate)"),
        json!({"entity": "Scout", "zone": "thorax"}),
    )
    .play()
}

fn replace(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, zone, nth) = {
        let sim = running(session)?;
        named(&p, sim)?
    };
    running(session)?
        .replace_plate(id, &zone, nth)
        .map_err(bad)?;
    session.bump_view();
    let sim = running(session)?;
    Ok(json!({
        "entity": id.0,
        "plate": plate_of(sim, id, &zone, nth)?,
    }))
}
