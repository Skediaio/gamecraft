//! Ground that can be moved (`docs/design/soil.md`): `soil.take`, `soil.put`, `soil.settle`,
//! `soil.define`, `soil.forget`, `soil.inspect` and `query.soil`.
//!
//! The document keeps a soil layer: per height sample of the terrain, how deep the firm
//! ground was cut and how high loose soil lies on it (`gamecraft_world::soil`). A take changes
//! the layer and reports what it took, soil by soil; with `into` the volume goes into the
//! `load` of an entity. A put sets a volume down over a shape, out of an entity's `load` with
//! `from`; with `soil` it creates ground. Every take and every put settles the loose soil
//! (`gamecraft_sim::soil`: it flows until no two neighbours stand further apart than the
//! soil's angle of repose allows) before the ground is rebuilt in the tiles the change
//! touches. All of them work on a running world (a trench while the game is played).

use crate::drivetrain_params::block;
use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::settle_soil;
use gamecraft_world::soil::{Amount, Footprint, Put, Soil, SoilEntry, SoilLayer, SoilSample, Take};
use gamecraft_world::{
    Component, Effect, EntityId, HeightField, SoftGround, SoftGroundEntry, SoilLoad, World,
    WorldError,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: take_spec,
        handler: Handler::World(take),
    },
    Registration {
        spec: put_spec,
        handler: Handler::World(put),
    },
    Registration {
        spec: settle_spec,
        handler: Handler::World(settle_cmd),
    },
    Registration {
        spec: define_spec,
        handler: Handler::World(define),
    },
    Registration {
        spec: forget_spec,
        handler: Handler::World(forget),
    },
    Registration {
        spec: inspect_spec,
        handler: Handler::Query(inspect),
    },
    Registration {
        spec: query_spec,
        handler: Handler::Query(query),
    },
];

/// Most tiles listed by name in a result; the count is always given.
const MAX_LISTED_TILES: usize = 64;

/// How a soil's `soft` block is written.
const SOFT_NOTATION: &str =
    "{n?, k_c_pa?, k_phi_pa?, cohesion_pa?, friction_angle_deg?, slip_sinkage_m?, recovery_mps?}";

/// What a soil's `soft` block says (`soil.define`, `docs/design/soil.md`).
const SOFT_PARAM_DOC: &str = "How soft the soil is where it lies loose, as a heap or as tipped \
    spoil: the constants a wheel's sinkage reads on soft ground, with the names and units of \
    a surface's `soft` (design/vehicle-dynamics.md, Step 4). n 0.05 to 3 (near 1 for sand, \
    0.1 to 0.5 for wet clay); k_c_pa 0 to 1e12 and k_phi_pa 1 to 1e12, the cohesive and the \
    frictional part of the modulus; cohesion_pa 0 to 200000; friction_angle_deg 0 to 80; \
    slip_sinkage_m 0 to 0.5, how much deeper a spinning wheel digs per unit of slip; \
    recovery_mps 0 to 0.01, how fast its rut springs back. A field left out is the engine's \
    soil's own (earth's for a soil the engine does not know). Where the soil lies 0.3 m or \
    deeper under a wheel, this is the ground the wheel finds (design/soil.md).";

/// What a soil's `packed_volume_share` says (`soil.define`, `docs/design/soil.md`).
const SHARE_PARAM_DOC: &str = "The share of its volume this soil keeps where a wheel \
    compacted it: above 0.5 and at most 1 (1: it does not settle under a wheel). The rest of \
    what a rut goes through is the settlement, so a compacted track lies lower and is denser \
    in the same proportion, and the next pass finds a bed as thick as the kept share of the \
    rut (design/soil.md, Compaction by wheels). Left out: the engine's soil's own, 0.8 for \
    every soil the engine knows.";

fn take_spec() -> CommandSpec {
    spec(
        "soil.take",
        "Take Soil",
        "Takes soil out of the ground under a shape: a disc of radius_m round `at`, or a box \
         of box_m [x, z] turned by rotation_deg. Exactly one of `volume_m3` and `depth_m` says \
         how much: a depth is the same over the shape where `falloff` is 0 (a bucket's flat \
         bottom), and a volume's depth follows from it over the samples of the shape. Each \
         sample gives the loose soil lying on it first (a heap taken back), then is cut into \
         the firm ground, never deeper than 50 m. The answer says what was taken, soil by \
         soil, and what it weighed; with `into` the volume goes into the `load` of that \
         entity (made where there is none; the load keeps the mass of a mix). The soil of the \
         firm ground is that of the painted layer covering most at each sample (soil.define's \
         `layer`). The loose soil settles to its angle of repose (soil.settle) and the ground \
         is rebuilt in the tiles the change touches. Refused, naming the parameter, where the \
         ground cannot give what is asked. One undo step; works on a running world.",
        vec![
            param(
                "at",
                T::Point2,
                "The centre of the shape, on the ground plane.",
            )
            .required()
            .unit("m"),
            param(
                "radius_m",
                T::Number,
                "The radius of the disc, 0.1 to 1e6 m; a sample on the edge is in the shape.",
            )
            .unit("m"),
            param(
                "box_m",
                T::Point2,
                "The sides of a box `[x, z]` instead of `radius_m`, 0.2 to 2e6 m.",
            )
            .unit("m"),
            param(
                "rotation_deg",
                T::Number,
                "box_m: the turn of the box about `at`, counter-clockwise seen from above.",
            )
            .unit("deg")
            .default(json!(0)),
            param(
                "falloff",
                T::Number,
                "How much of the radius (of the half sides of a box) eases the edge: 0 (the \
                 default) is the full depth up to the edge; 0.5 is flat to half way, then \
                 easing to nothing.",
            )
            .default(json!(0)),
            param(
                "volume_m3",
                T::Number,
                "How much to take, cubic metres; the depth follows over the shape.",
            )
            .unit("m3"),
            param("depth_m", T::Number, "How deep to take at `at`, metres.").unit("m"),
            param(
                "into",
                T::Entity,
                "An entity whose `load` the soil goes into (a bucket, a wagon); left out, the \
                 soil leaves the world.",
            ),
        ],
        "{volume_m3, mass_kg, soil, taken: [{soil, volume_m3}], samples, load, tiles_rebuilt, \
         tiles_total, tiles, min_height_m, max_height_m, settling}",
        json!({"at": [8, -10], "radius_m": 4, "depth_m": 0.5}),
    )
}

fn put_spec() -> CommandSpec {
    spec(
        "soil.put",
        "Put Soil",
        "Sets `volume_m3` of loose soil down on the ground under a shape: a disc of spread_m \
         round `at` (1 m: a heap poured at a point), or a box of box_m turned by rotation_deg, \
         spread evenly over the samples of the shape. The soil comes out of the `load` of the \
         entity `from` (which must hold it; the load is removed when it holds nothing), or, \
         with `soil`, out of nothing: ground a world starts with. The heap settles to its \
         angle of repose (soil.settle): poured at a point it becomes a cone, spread over a \
         disc it keeps its top and gains sides at the angle. Refused, naming `volume_m3`, \
         where a heap would stand over 100 m deep at a sample: spread it wider. One undo step; \
         works on a running world.",
        vec![
            param(
                "at",
                T::Point2,
                "The centre of the shape, on the ground plane.",
            )
            .required()
            .unit("m"),
            param(
                "volume_m3",
                T::Number,
                "How much to set down, above 0 and at most 1e6.",
            )
            .required()
            .unit("m3"),
            param(
                "from",
                T::Entity,
                "The entity whose `load` the soil comes out of; the load's soil is set down.",
            ),
            param(
                "soil",
                T::String,
                "The soil to set down, by name (without `from`): one of the engine's or one \
                 soil.define added.",
            ),
            param(
                "spread_m",
                T::Number,
                "The radius of the disc the volume is spread over, 0.1 to 1e6 m.",
            )
            .unit("m")
            .default(json!(1)),
            param(
                "box_m",
                T::Point2,
                "The sides of a box `[x, z]` instead of `spread_m`, 0.2 to 2e6 m.",
            )
            .unit("m"),
            param(
                "rotation_deg",
                T::Number,
                "box_m: the turn of the box about `at`, counter-clockwise seen from above.",
            )
            .unit("deg")
            .default(json!(0)),
            param(
                "falloff",
                T::Number,
                "How much of the radius (of the half sides) eases the edge, 0 to 1; the \
                 default 0 is even over the whole shape.",
            )
            .default(json!(0)),
        ],
        "{volume_m3, mass_kg, soil, apex_m, samples, load, tiles_rebuilt, tiles_total, tiles, \
         min_height_m, max_height_m, settling}",
        json!({"at": [8, -10], "volume_m3": 20, "soil": "sand"}),
    )
}

fn settle_spec() -> CommandSpec {
    spec(
        "soil.settle",
        "Settle Soil",
        "Lets the loose soil of the world flow until it rests: a sample gives to a neighbour \
         that stands further than the distance between them times the tangent of its soil's \
         angle of repose, half of what exceeds, until no pair does (soil.take and soil.put \
         already settle after they change the ground; this goes on where a settle ran out of \
         its budget, or settles a heap a file brought). Over the whole layer, or over the disc \
         of radius_m round `at`. The ground is rebuilt in the tiles that changed. One undo \
         step; works on a running world.",
        vec![
            param(
                "at",
                T::Point2,
                "With `radius_m`: settle only the loose soil within that disc.",
            )
            .unit("m"),
            param(
                "radius_m",
                T::Number,
                "With `at`: the radius of the disc to settle, 0.1 to 1e6 m.",
            )
            .unit("m"),
        ],
        "{passes, moves, visits, at_rest, moved_m3, samples, tiles_rebuilt, tiles_total, \
         tiles, min_height_m, max_height_m}",
        json!({"at": [8, -10], "radius_m": 12}),
    )
}

const FALLS_PARAM_DOC: &str = "How the soil looks as it falls from a tool, as the file format \
     writes an effect: a `preset` and any field of the emitter over it (design/effects.md, \
     Falling soil); {\"preset\": \"none\"} for nothing. Left out, clods in the colour of the \
     ground it is. Its rate, its speed, its way and how long a clod lives follow from how much \
     falls and how far, unless they are given here.";
const DUST_PARAM_DOC: &str = "The dust it raises where it lands, the same way: {\"preset\": \
     \"none\"} for a soil that raises none (wet clay, snow). Left out, a low cloud a shade \
     lighter than the soil.";

fn define_spec() -> CommandSpec {
    spec(
        "soil.define",
        "Define Soil",
        "Defines a soil of the world's `soils` table, replacing what the world said of that \
         name: what it changes of the engine's soil (density, angle of repose, resistance to \
         cutting, the terrain layer it wears, how soft it is loose, how much of its volume it \
         keeps where a wheel packed it), or all three numbers for a soil the engine does not \
         know (engine's: earth, topsoil, sand, gravel, clay, snow). `layer` is the name of a \
         terrain layer: where that layer covers most, the firm ground is this soil (what \
         soil.take digs up there), and a heap of it is painted with it; `null` names none. \
         `soft` says how soft the soil is where it lies loose, the ground a wheel finds on a \
         heap of it (design/soil.md); `packed_volume_share` how much of its volume it keeps \
         where a wheel packed it; left out, the engine's own. A soil a sample or a load names \
         must stay known. The ground is rebuilt where a layer a soil wears changes what the \
         moved ground is painted with. One undo step; works on a running world.",
        vec![
            param(
                "name",
                T::String,
                "The soil's name: 1 to 64 ASCII letters, digits, `-` and `_`.",
            )
            .required(),
            param(
                "density_kg_m3",
                T::Number,
                "Bulk density, 20 to 5000 kg/m3: what a load of it weighs.",
            )
            .unit("kg/m3"),
            param(
                "repose_deg",
                T::Number,
                "Angle of repose, 1 to 90 degrees (90: it stands as dumped).",
            )
            .unit("deg"),
            param(
                "cut_resistance_mpa",
                T::Number,
                "Resistance to cutting, 0 to 200 MPa; data for the tools of a later step.",
            )
            .unit("MPa"),
            param(
                "layer",
                T::String,
                "The terrain layer this soil wears (one of terrain.layers), or null.",
            ),
            param("soft", T::Object, SOFT_PARAM_DOC),
            param("packed_volume_share", T::Number, SHARE_PARAM_DOC),
            param("falls", T::Object, FALLS_PARAM_DOC),
            param("dust", T::Object, DUST_PARAM_DOC),
        ],
        "{name, soil: {density_kg_m3, repose_deg, cut_resistance_mpa, layer, \
         packed_volume_share, falls?, dust?}, soils, tiles_rebuilt, tiles_total, tiles, min_height_m, \
         max_height_m}",
        json!({"name": "ballast", "density_kg_m3": 1800, "repose_deg": 30, "cut_resistance_mpa": 6}),
    )
}

fn forget_spec() -> CommandSpec {
    spec(
        "soil.forget",
        "Forget Soil",
        "Removes a soil of the world's `soils` table: an engine's soil is what the engine says \
         of it again, a soil the world added is no longer known (refused while a sample of the \
         soil layer or a load still names it: move that ground first). The ground is rebuilt \
         where a layer a soil wore changes what the moved ground is painted with. One undo \
         step; works on a running world.",
        vec![param("name", T::String, "The soil's name.").required()],
        "{name, forgotten: true, tiles_rebuilt, tiles_total, tiles, min_height_m, \
         max_height_m}",
        json!({"name": "ballast"}),
    )
}

fn inspect_spec() -> CommandSpec {
    spec(
        "soil.inspect",
        "Inspect Soil",
        "The soil layer of the world: how many samples are moved, the volume cut out of the \
         firm ground, the volume of loose soil lying on it and the part of that the wheels \
         compacted, the tiles over them, and the soils the world knows with their numbers \
         (the engine's with the world's entries over them), each with the share of its volume \
         it keeps where a wheel packed it (`packed_volume_share`). With `soft` true every soil \
         also says how soft it is loose, the ground a wheel finds on a heap of it \
         (design/soil.md).",
        vec![
            param(
                "soft",
                T::Boolean,
                "Also say, of every soil, how soft it is loose: `soft` with the numbers a \
             surface's `soft` block has.",
            )
            .default(json!(false)),
        ],
        "{samples, cut_m3, fill_m3, packed_m3, tiles: [[x, z]], soils: {name: {density_kg_m3, \
         repose_deg, cut_resistance_mpa, layer, packed_volume_share, soft?, falls?, dust?}}}",
        json!({}),
    )
    .query()
}

fn query_spec() -> CommandSpec {
    spec(
        "query.soil",
        "Soil at a Point",
        "The ground a tool moved at a point of the ground plane of the current world: the \
         height of the ground there, the firm ground under it (before the soil layer), how \
         deep it was cut, how high loose soil lies on it and which soil that is (null where the \
         ground is firm), how much of it the wheels compacted (`packed_m`: the compacted part's \
         thickness; `covered_m`: loose soil tipped over it since; `compacted_m`: how deep the \
         ruts went in all, a rut not yet written in the document included, over the share of \
         its volume the loose soil's soil keeps, and `unwritten_m`: how deep those reach), and \
         the soil of the firm ground there with its angle of repose and density. Nulls outside \
         the terrain or without one.",
        vec![
            param("x", T::Number, "East-west coordinate.")
                .required()
                .unit("m"),
            param("z", T::Number, "North-south coordinate (north is -z).")
                .required()
                .unit("m"),
        ],
        "{x, z, height_m, firm_m, cut_m, fill_m, soil, ground_soil, repose_deg, density_kg_m3, \
         packed_m, covered_m, compacted_m, unwritten_m}",
        json!({"x": 8, "z": -10}),
    )
    .query()
}

/// The world's refusal as a command's.
fn refused(e: WorldError) -> CommandError {
    bad(e.to_string())
}

/// The shape a command works on: a disc of `radius_field` round `at`, or a box of `box_m`.
/// `default_radius` is the disc's radius when neither is given (`None`: one of them must be).
fn footprint(
    p: &Params<'_>,
    radius_field: &str,
    default_radius: Option<f64>,
) -> Result<Footprint, CommandError> {
    let at = p.point2("at")?.ok_or_else(|| bad("missing `at` [x, z]"))?;
    let falloff = p.f64("falloff")?.unwrap_or(0.0);
    match (p.has(radius_field), p.has("box_m")) {
        (true, true) => Err(bad(format!("give `{radius_field}` or `box_m`, not both"))),
        (true, false) => Ok(Footprint::Disc {
            center: at,
            radius_m: p.f64(radius_field)?.unwrap_or(1.0),
            falloff,
        }),
        (false, true) => Ok(Footprint::Box {
            center: at,
            size_m: p
                .point2("box_m")?
                .ok_or_else(|| bad("missing `box_m` [x, z]"))?,
            rotation_deg: p.f64("rotation_deg")?.unwrap_or(0.0),
            falloff,
        }),
        (false, false) => match default_radius {
            Some(radius_m) => Ok(Footprint::Disc {
                center: at,
                radius_m,
                falloff,
            }),
            None => Err(bad(format!(
                "missing `{radius_field}` or `box_m`: the shape to work on"
            ))),
        },
    }
}

/// The soils the world knows, owned: what a settle reads while it holds the layer.
fn soil_table(world: &World) -> BTreeMap<String, Soil> {
    let mut soils: BTreeMap<String, Soil> = Soil::NAMES
        .into_iter()
        .map(|name| (name.to_owned(), Soil::named(name).unwrap_or(Soil::EARTH)))
        .collect();
    for name in world.soils.keys() {
        if let Some(soil) = world.soil(name) {
            soils.insert(name.clone(), soil);
        }
    }
    soils
}

/// Settles the loose soil of the world over the ground before the layer, all of it or over
/// `region` (see [`gamecraft_sim::settle_soil`]); `None` when there was no layer to settle,
/// or no ground to settle it over.
fn settle(
    edit: &mut Edit<'_>,
    region: Option<([f64; 2], f64)>,
) -> Result<Option<gamecraft_sim::Settled>, CommandError> {
    if edit.world.soil.as_ref().is_none_or(SoilLayer::is_empty) {
        return Ok(None);
    }
    let soils = soil_table(&edit.world);
    // The layer is taken out of the world for the settle: the ground it settles over is the
    // one the session keeps, next to the world in the edit.
    let Some(mut layer) = edit.world.soil.take() else {
        return Ok(None);
    };
    let (world, firm) = edit.world_and_firm();
    let settled = match firm {
        Some(firm) => settle_soil(
            &mut layer,
            firm,
            |name| soils.get(name).copied().unwrap_or(Soil::EARTH),
            region,
        ),
        None => Ok(gamecraft_sim::Settled {
            passes: 0,
            moves: 0,
            visits: 0,
            at_rest: true,
            moved_m3: 0.0,
        }),
    };
    world.soil = (!layer.is_empty()).then_some(layer);
    settled.map(Some).map_err(refused)
}

/// What a settle did, as a result says it; null when nothing was settled.
fn settling_json(settled: Option<gamecraft_sim::Settled>) -> Value {
    match settled {
        Some(s) => json!({
            "passes": s.passes,
            "moves": s.moves,
            "visits": s.visits,
            "at_rest": s.at_rest,
            "moved_m3": s.moved_m3,
        }),
        None => Value::Null,
    }
}

/// The bulk density of a soil the world knows (`earth`'s for one it does not).
fn density_of(world: &World, soil: &str) -> f64 {
    world
        .soil(soil)
        .map_or(Soil::EARTH.density_kg_m3, |s| s.density_kg_m3)
}

/// A load as a result says it: the entity, the volume, the soil and what it weighs; `null`
/// where the entity carries nothing.
fn load_json(world: &World, id: EntityId) -> Value {
    match world.entity(id).and_then(|e| e.load()) {
        Some(load) => json!({
            "entity": id,
            "volume_m3": load.volume_m3,
            "soil": load.soil,
            "mass_kg": load.weighs_kg(density_of(world, &load.soil)),
        }),
        None => Value::Null,
    }
}

/// The mass a load keeps in its file: what it weighs when that is not its soil's density
/// times its volume (a mix), else left out.
fn kept_mass_kg(mass_kg: f64, soil: &str, volume_m3: f64, world: &World) -> Option<f64> {
    let implicit = density_of(world, soil) * volume_m3;
    ((mass_kg - implicit).abs() > 1e-9 * implicit.abs().max(1.0)).then_some(mass_kg)
}

/// Puts what a take took into the `load` of `id`: the load there, grown, or a new one. The
/// load takes the soil the most of it is, by volume, and keeps the mass of what it weighs
/// (a mix is not the density of its main soil times its volume).
fn fill_load(world: &mut World, id: EntityId, taken: &Take) -> Result<SoilLoad, CommandError> {
    let Some(entity) = world.entity(id) else {
        return Err(bad(format!("`into` names no entity the world has: {id}")));
    };
    let (old_volume, old_soil, old_mass) = match entity.load() {
        Some(load) => (
            load.volume_m3,
            load.soil.clone(),
            load.weighs_kg(density_of(world, &load.soil)),
        ),
        None => (0.0, taken.soil.clone(), 0.0),
    };
    let volume_m3 = old_volume + taken.volume_m3;
    let soil = if taken.volume_m3 > old_volume {
        taken.soil.clone()
    } else {
        old_soil
    };
    let mass_kg = kept_mass_kg(old_mass + taken.mass_kg, &soil, volume_m3, world);
    let load = SoilLoad {
        volume_m3,
        soil,
        mass_kg,
    };
    match world
        .entity_mut(id)
        .and_then(gamecraft_world::Entity::load_mut)
    {
        Some(slot) => *slot = load.clone(),
        None => {
            if let Some(entity) = world.entity_mut(id)
                && !entity
                    .components
                    .iter()
                    .any(|c| matches!(c, Component::Load(_)))
            {
                entity.components.push(Component::Load(load.clone()));
            }
        }
    }
    Ok(load)
}

/// Takes `volume_m3` out of the `load` of `id`, which must hold it; the load goes when it
/// holds nothing. The load as it is left, `None` when it went.
fn drain_load(
    world: &mut World,
    id: EntityId,
    volume_m3: f64,
) -> Result<Option<SoilLoad>, CommandError> {
    let Some(entity) = world.entity_mut(id) else {
        return Err(bad(format!("`from` names no entity the world has: {id}")));
    };
    let Some(load) = entity.load() else {
        return Err(failed(format!(
            "`from` names an entity without a load: {id} carries no soil"
        )));
    };
    let (holds, soil, mass_kg) = (load.volume_m3, load.soil.clone(), load.mass_kg);
    if holds + 1e-9 * holds.max(1.0) < volume_m3 {
        return Err(bad(format!(
            "`volume_m3` is {volume_m3}; the load of `from` holds {holds} m3 of {soil}"
        )));
    }
    let left = holds - volume_m3;
    let kept = (left > 1e-9 * holds.max(1.0)).then(|| SoilLoad {
        volume_m3: left,
        soil,
        mass_kg: mass_kg.map(|m| m * left / holds),
    });
    match (entity.load_mut(), &kept) {
        (Some(slot), Some(kept)) => *slot = kept.clone(),
        _ => entity
            .components
            .retain(|c| !matches!(c, Component::Load(_))),
    }
    Ok(kept)
}

/// Rebuilds the ground of the edited world from the ground before the command, for the
/// session to take over, and says what was rebuilt (as `terrain.sculpt` does); nothing
/// without a terrain.
fn rebuild(edit: &mut Edit<'_>) -> Result<Map<String, Value>, CommandError> {
    let rebuilt = match edit.ground_before() {
        Some(before) => edit.world.rebuild_ground(edit.before, before),
        None => edit.world.build_ground(),
    }
    .map_err(failed)?;
    edit.built = rebuilt.clone();
    let Some(rebuilt) = rebuilt else {
        return Ok(Map::new());
    };
    let (lo, hi) = rebuilt.field.height_range();
    let mut out = Map::new();
    out.insert("tiles_rebuilt".into(), json!(rebuilt.tiles.len()));
    out.insert("tiles_total".into(), json!(rebuilt.tiles_total));
    let listed: Vec<[usize; 2]> = rebuilt
        .tiles
        .iter()
        .take(MAX_LISTED_TILES)
        .copied()
        .collect();
    out.insert("tiles".into(), json!(listed));
    out.insert("min_height_m".into(), json!(f64::from(lo)));
    out.insert("max_height_m".into(), json!(f64::from(hi)));
    Ok(out)
}

fn take(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let footprint = footprint(&p, "radius_m", None)?;
    let amount = match (p.f64("volume_m3")?, p.f64("depth_m")?) {
        (Some(_), Some(_)) => Err(bad("give `volume_m3` or `depth_m`, not both")),
        (Some(v), None) => Ok(Amount::Volume(v)),
        (None, Some(d)) => Ok(Amount::Depth(d)),
        (None, None) => Err(bad("missing `volume_m3` or `depth_m`: how much to take")),
    }?;
    let into = p.entity("into", &edit.world)?;
    let (world, firm) = edit.world_and_firm();
    let taken = world.soil_take(&footprint, amount, firm).map_err(refused)?;
    if let Some(id) = into {
        fill_load(&mut edit.world, id, &taken)?;
    }
    let settled = settle(edit, None)?;
    let mut result = rebuild(edit)?;
    result.insert("volume_m3".into(), json!(taken.volume_m3));
    result.insert("mass_kg".into(), json!(taken.mass_kg));
    result.insert("soil".into(), json!(taken.soil));
    result.insert(
        "taken".into(),
        Value::Array(
            taken
                .by_soil
                .iter()
                .map(|(soil, volume_m3)| json!({"soil": soil, "volume_m3": volume_m3}))
                .collect(),
        ),
    );
    result.insert("samples".into(), json!(taken.samples));
    result.insert(
        "load".into(),
        match into {
            Some(id) => load_json(&edit.world, id),
            None => Value::Null,
        },
    );
    result.insert("settling".into(), settling_json(settled));
    Ok(Value::Object(result))
}

fn put(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let footprint = footprint(&p, "spread_m", Some(1.0))?;
    let volume_m3 = p
        .f64("volume_m3")?
        .ok_or_else(|| bad("missing `volume_m3`: how much to set down"))?;
    let from = p.entity("from", &edit.world)?;
    let soil = match (from, p.str("soil")?) {
        (Some(_), Some(_)) => {
            return Err(bad(
                "give `from` or `soil`, not both: the soil comes out of a load, or it is \
                 named",
            ));
        }
        (Some(id), None) => match edit.world.entity(id).and_then(|e| e.load()) {
            Some(load) => load.soil.clone(),
            None => {
                return Err(failed(format!(
                    "`from` names an entity without a load: {id} carries no soil"
                )));
            }
        },
        (None, Some(soil)) => soil.to_owned(),
        (None, None) => {
            return Err(bad(
                "missing `from` or `soil`: where the soil comes from, or which soil it is",
            ));
        }
    };
    // The load must hold it before anything changes.
    if let Some(id) = from {
        let holds = edit
            .world
            .entity(id)
            .and_then(|e| e.load())
            .map_or(0.0, |l| l.volume_m3);
        if holds + 1e-9 * holds.max(1.0) < volume_m3 {
            return Err(bad(format!(
                "`volume_m3` is {volume_m3}; the load of `from` holds {holds} m3"
            )));
        }
    }
    let put: Put = edit
        .world
        .soil_put(&footprint, volume_m3, &soil)
        .map_err(refused)?;
    if let Some(id) = from {
        drain_load(&mut edit.world, id, put.volume_m3)?;
    }
    let settled = settle(edit, None)?;
    let mut result = rebuild(edit)?;
    result.insert("volume_m3".into(), json!(put.volume_m3));
    result.insert("mass_kg".into(), json!(put.mass_kg));
    result.insert("soil".into(), json!(soil));
    result.insert("apex_m".into(), json!(put.apex_m));
    result.insert("samples".into(), json!(put.samples));
    result.insert(
        "load".into(),
        match from {
            Some(id) => load_json(&edit.world, id),
            None => Value::Null,
        },
    );
    result.insert("settling".into(), settling_json(settled));
    Ok(Value::Object(result))
}

fn settle_cmd(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let region = match (p.point2("at")?, p.f64("radius_m")?) {
        (Some(at), Some(radius_m)) => Some((at, radius_m)),
        (None, None) => None,
        (Some(_), None) => return Err(bad("`at` goes with `radius_m`: the disc to settle")),
        (None, Some(_)) => return Err(bad("`radius_m` goes with `at`: the disc to settle")),
    };
    if edit.world.terrain.is_none() {
        return Err(failed(
            "the world has no terrain: there is no ground to settle (add one with terrain.set)",
        ));
    }
    let settled = settle(edit, region)?;
    let mut result = rebuild(edit)?;
    let s = settled.unwrap_or(gamecraft_sim::Settled {
        passes: 0,
        moves: 0,
        visits: 0,
        at_rest: true,
        moved_m3: 0.0,
    });
    result.insert("passes".into(), json!(s.passes));
    result.insert("moves".into(), json!(s.moves));
    result.insert("visits".into(), json!(s.visits));
    result.insert("at_rest".into(), json!(s.at_rest));
    result.insert("moved_m3".into(), json!(s.moved_m3));
    result.insert(
        "samples".into(),
        json!(edit.world.soil.as_ref().map_or(0, SoilLayer::len)),
    );
    Ok(Value::Object(result))
}

/// The loose softness of a ground as a result says it: every number, as a surface's `soft`
/// block names them.
fn soft_json(ground: SoftGround) -> Value {
    json!({
        "n": ground.n,
        "k_c_pa": ground.k_c_pa,
        "k_phi_pa": ground.k_phi_pa,
        "cohesion_pa": ground.cohesion_pa,
        "friction_angle_deg": ground.friction_angle_deg,
        "slip_sinkage_m": ground.slip_sinkage_m,
        "recovery_mps": ground.recovery_mps,
    })
}

/// The soils the world knows, resolved, by name: the engine's with the world's entries over
/// them, then the world's own, each with the share of its volume it keeps where a wheel
/// packed it; with `soft`, each also says how soft it is loose.
fn soils_json(world: &World, soft: bool) -> Value {
    let mut out = Map::new();
    for name in Soil::NAMES
        .into_iter()
        .chain(world.soils.keys().map(String::as_str))
    {
        if out.contains_key(name) {
            continue;
        }
        let soil = world.soil(name).unwrap_or(Soil::EARTH);
        let mut entry = json!({
            "density_kg_m3": soil.density_kg_m3,
            "repose_deg": soil.repose_deg,
            "cut_resistance_mpa": soil.cut_resistance_mpa,
            "packed_volume_share": soil.packed_volume_share,
        });
        if let Some(fields) = entry.as_object_mut() {
            if let Some(layer) = world.soil_wearing(name) {
                fields.insert("layer".to_owned(), json!(layer));
            }
            if soft {
                fields.insert("soft".to_owned(), soft_json(soil.soft));
            }
            // How it falls, only where the world says it.
            let own = world.soils.get(name);
            for (field, effect) in [
                ("falls", own.and_then(|e| e.falls.as_ref())),
                ("dust", own.and_then(|e| e.dust.as_ref())),
            ] {
                if let Some(effect) = effect {
                    fields.insert(field.to_owned(), json!(effect));
                }
            }
        }
        out.insert(name.to_owned(), entry);
    }
    Value::Object(out)
}

/// The effect a parameter gives, as the file format writes it; its ranges and its preset are
/// checked with the document.
fn effect_of(p: &Params<'_>, field: &str) -> Result<Option<Effect>, CommandError> {
    p.value(field)
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|e| bad(format!("`{field}` is not an effect: {e}")))
        })
        .transpose()
}

fn define(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p
        .str("name")?
        .ok_or_else(|| bad("missing `name`: the soil to define"))?
        .to_owned();
    let soft = match p.value("soft") {
        Some(value) => block(value, "soft", SOFT_NOTATION)?,
        None => SoftGroundEntry::default(),
    };
    let entry = SoilEntry {
        density_kg_m3: p.f64("density_kg_m3")?,
        repose_deg: p.f64("repose_deg")?,
        cut_resistance_mpa: p.f64("cut_resistance_mpa")?,
        layer: p.str("layer")?.map(str::to_owned),
        soft,
        packed_volume_share: p.f64("packed_volume_share")?,
        falls: effect_of(&p, "falls")?,
        dust: effect_of(&p, "dust")?,
    };
    edit.world.soils.insert(name.clone(), entry);
    let mut result = rebuild(edit)?;
    result.insert("name".into(), json!(name));
    result.insert(
        "soil".into(),
        soils_json(&edit.world, false)
            .get(&name)
            .cloned()
            .unwrap_or(Value::Null),
    );
    result.insert("soils".into(), soils_json(&edit.world, false));
    Ok(Value::Object(result))
}

fn forget(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p
        .str("name")?
        .ok_or_else(|| bad("missing `name`: the soil to forget"))?
        .to_owned();
    if edit.world.soils.remove(&name).is_none() {
        return Err(failed(format!(
            "`name` is \"{name}\"; the world's soils table does not have it (soil.inspect \
             lists them; an engine's soil is what the engine says of it)"
        )));
    }
    let mut result = rebuild(edit)?;
    result.insert("name".into(), json!(name));
    result.insert("forgotten".into(), json!(true));
    Ok(Value::Object(result))
}

fn inspect(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let soft = p.bool("soft")?.unwrap_or(false);
    let world = session.current_world();
    let (cut_m3, fill_m3, packed_m3) = world.soil_volumes().map_err(refused)?;
    let tiles = world.soil_tiles().map_err(refused)?;
    let mut out = Map::new();
    out.insert(
        "samples".into(),
        json!(world.soil.as_ref().map_or(0, SoilLayer::len)),
    );
    out.insert("cut_m3".into(), json!(cut_m3));
    out.insert("fill_m3".into(), json!(fill_m3));
    out.insert("packed_m3".into(), json!(packed_m3));
    out.insert(
        "tiles".into(),
        json!(tiles.iter().take(MAX_LISTED_TILES).collect::<Vec<_>>()),
    );
    out.insert("soils".into(), soils_json(world, soft));
    Ok(Value::Object(out))
}

fn query(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let x = p.f64("x")?.ok_or_else(|| bad("missing `x`"))?;
    let z = p.f64("z")?.ok_or_else(|| bad("missing `z`"))?;
    let world = session.current_world();
    let mut out = Map::new();
    out.insert("x".into(), json!(x));
    out.insert("z".into(), json!(z));
    let mut firm_height: Option<f64> = None;
    let mut cut = 0.0;
    let mut fill = 0.0;
    // What the wheels compacted of the loose soil at the sample: as the document has it, with
    // the ruts not written yet (`design/soil.md`, *Compaction by wheels*).
    let mut packed = SoilSample::new([0, 0], 0.0, 0.0, None);
    let mut unwritten = 0.0;
    let mut soil: Option<String> = None;
    let mut ground_soil: Option<String> = None;
    // The nearest height sample of the point, where there is one.
    let sample_at = |field: &HeightField| -> Option<[u32; 2]> {
        let [mx, mz] = field.min();
        let cell = field.cell_m();
        if cell <= 0.0 || !cell.is_finite() {
            return None;
        }
        let col = ((x - mx) / cell).round();
        let row = ((z - mz) / cell).round();
        if col < 0.0 || row < 0.0 || col >= field.cols() as f64 || row >= field.rows() as f64 {
            return None;
        }
        Some([col as u32, row as u32])
    };
    let height = session.current_ground().and_then(|ground| {
        let field = &ground.field;
        let firm = ground.firm.as_deref().unwrap_or(field);
        firm_height = firm.height_at(x, z);
        if let Some(at) = sample_at(field) {
            let sample = world.soil.as_ref().and_then(|s| s.get(at));
            cut = sample.map_or(0.0, |s| s.cut_m);
            fill = sample.map_or(0.0, |s| s.fill_m);
            if let Some(s) = sample {
                packed = s.clone();
                unwritten = session.live().map_or(0.0, |sim| sim.unwritten_at(at));
            }
            soil = sample
                .filter(|s| s.fill_m > 0.0)
                .and_then(|s| s.soil.clone());
            ground_soil = Some(
                world
                    .ground_soil(firm, at[0] as usize, at[1] as usize)
                    .to_owned(),
            );
        }
        field.height_at(x, z)
    });
    // The soil the point is asked of: the loose soil that lies there, else the firm ground's.
    let asked = soil.clone().or(ground_soil.clone());
    let numbers = asked.as_deref().and_then(|name| world.soil(name));
    // What the wheels packed is the loose soil's, over the share of its volume its soil keeps.
    let keeps = world.packed_volume_share(soil.as_deref().unwrap_or("earth"));
    out.insert("height_m".into(), json!(height));
    out.insert("firm_m".into(), json!(firm_height));
    out.insert("cut_m".into(), json!(cut));
    out.insert("fill_m".into(), json!(fill));
    // As if the ruts that are not written were: what a wheel that comes now finds.
    let as_if = packed.after_rut(unwritten, keeps);
    out.insert(
        "packed_m".into(),
        json!(if packed.packed_m.is_finite() {
            packed.packed_m
        } else {
            0.0
        }),
    );
    out.insert(
        "covered_m".into(),
        json!(if packed.covered_m.is_finite() {
            packed.covered_m
        } else {
            0.0
        }),
    );
    out.insert("compacted_m".into(), json!(as_if.packed_m / keeps));
    out.insert("unwritten_m".into(), json!(unwritten));
    out.insert("soil".into(), json!(soil));
    out.insert("ground_soil".into(), json!(ground_soil));
    out.insert(
        "repose_deg".into(),
        numbers.map_or(Value::Null, |s| json!(s.repose_deg)),
    );
    out.insert(
        "density_kg_m3".into(),
        numbers.map_or(Value::Null, |s| json!(s.density_kg_m3)),
    );
    Ok(Value::Object(out))
}
