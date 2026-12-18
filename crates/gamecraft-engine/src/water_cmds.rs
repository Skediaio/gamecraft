//! Water: `water.add` and `water.set`.
//!
//! Water is an entity with a `water` component (`gamecraft_world::water`): a flat surface at
//! one level over an outline of the ground plane, or everywhere (the sea). These commands take
//! the level as a world height and the outline in world `[x, z]`, and keep both in the
//! entity's frame, as `road.add` and `road.set` do for a road. A character whose feet are
//! under the surface wades (`gamecraft_sim::water`), and water with a `flow` carries what is
//! in it. Rays pass through water; a projectile flies through it, slowed
//! (`gamecraft_sim::ballistics`), and a line of sight is shortened by the metres of its way
//! under the surface, each water by its `visibility_m` (`gamecraft_world::under_water`,
//! `docs/design/water.md`, *Sight under water*). Water is removed with
//! `entity.remove` (or its component with `entity.remove_component`); `entity.add` and
//! `entity.set_component` take a water component as given, `level_m` above the entity's
//! position, `outline` in its frame and `flow` on the world's axes, or `river` in its frame
//! (a strip along a course whose surface falls and whose water runs along it:
//! `gamecraft_world::river`, `docs/design/water.md`, *Rivers*). An area's entity stands at the
//! centre of its outline and a river's at its source, on the surface. A river may cut its bed
//! into the ground (`river.bed`: `gamecraft_world::bed`): the ground under its water is lowered
//! to a profile across its width, and every reader of the ground sees it.

use crate::entity_cmds::{layer_of, layer_param};
use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_world::limits::{
    MAX_COORDINATE_M, RIVER_POINTS_MAX, WATER_FLOW_MAX_MPS, WATER_POINTS_MAX,
    WATER_VISIBILITY_DEFAULT_M, WATER_VISIBILITY_MAX_M, WATER_VISIBILITY_MIN_M,
};
use gamecraft_world::{
    Component, Entity, EntityDraft, EntityId, River, RiverBed, Water, water_areas,
};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
];

/// What the wading rule says, for the summaries.
const WADING: &str = "A character whose feet are under the surface wades: slower by the depth, \
     its full speed up to 0.5 m and 0.4 of it from 1.5 m; deeper water is refused (not stepped \
     into). Rays pass through water.";

/// What water does to a line of sight, for the summaries.
const SIGHT: &str = "A line of sight under the surface is shorter: each metre of its way under \
     the water takes 1 / visibility_m of the range from it, from either side of the surface, \
     and nothing is seen through visibility_m metres of it.";

/// What a flow does, for the summaries.
const FLOW: &str = "Water with a `flow` carries what is in it: a swimming character at the \
     whole flow, a wading one by a share that grows with the depth (half in 1.5 m), a loose \
     rigid body by drag towards it. A river that runs carries the same way: its flow turns \
     with its course, and `query.ground_height` says it at a point.";

/// What a river is, for the summaries.
const RIVER: &str = "A river is a strip of water along a course, from its source to its mouth: \
     water within half the width of the course, its surface following a height per point (it \
     never rises from one point to the next) and its water running along the course, at \
     `speed_mps` in mid-stream and a quarter of it at the banks. It has one width, or with \
     `widths_m` a width per point: it widens and narrows between them and keeps its discharge, \
     so it runs faster where it is narrower, by the ratio of the widths. A water is an area or \
     a river, never both.";

/// What a bed does, for the summaries.
const BED: &str = "With a `bed` the river cuts its bed into the ground: the ground under its \
     water is lowered to a profile across its width, `depth_m` deep over the centre line and \
     coming up to the water's edge at the bank, and the ground beside it blends back to the \
     terrain over `blend_m`. Never raised: ground already below the bed stays. Nothing is \
     stored: the bed follows from the river and the terrain, after any road that flattens the \
     ground. Every reader of the ground sees it: `query.ground_height`, a character (it wades \
     where the water is shallow and swims where it is deeper than 1.5 m, with `agent {swim: \
     true}`), a vehicle's wheels, `nav.path` and the picture.";

/// The `river` parameter of both commands, as the specs document it.
const RIVER_DOC: &str = "{points: [[x, z], ...] the course in world metres, 2 to 256 points \
 from the source to the mouth (consecutive points at least 0.01 m apart), levels_m: [y, ...] \
 the height of the surface above `level_m` at each point of the course, one per point and \
 each at most the one before it (a river falls or stays level: a level per point, since a \
 valley's fall is not the same everywhere: a pool, a rapids, a weir), width_m? = 6 (0.1 to \
 500), speed_mps? = 0 (0 to 20): how fast the water runs in mid-stream, still water when 0, \
 widths_m? = []: [w or null, ...] the width at each point of the course for a river that \
 widens and narrows, one per point (0.1 to 500 each, null: `width_m` there; []: one width all \
 along), in a straight line between two points; the discharge is kept, so where the river is \
 w wide its water runs at speed_mps * width_m / w in mid-stream (half as wide, twice as fast), \
 which may not pass 20 m/s, bed? = null: null or {depth_m: 0 to 1000 metres, the depth of the \
 water over the centre line, bank_slope? = 2 (0.1 to 100: metres out for every metre the bank \
 rises), blend_m? = 2 (0 to 1000: how far beyond the bank the ground comes back to the \
 terrain)}: with a bed the river cuts it into the ground, after any road that flattens it}. \
 Water within half the width of the course; its level and flow there follow the nearest piece \
 of the course. Give this and not `outline`: a water is an area or a river, never both.";

fn level_param(default: bool) -> crate::spec::ParamSpec {
    let p = param(
        "level_m",
        T::Number,
        "The height of the surface in the world, metres (within ±1000000).",
    )
    .unit("m");
    if default { p.default(json!(0)) } else { p }
}

fn outline_param(required: bool) -> crate::spec::ParamSpec {
    let p = param(
        "outline",
        T::Array,
        &format!(
            "[[x, z], ...] the outline of the area in world metres, 3 to {WATER_POINTS_MAX} \
             points (consecutive points at least 0.01 m apart); [] (the default): water \
             everywhere, the sea out to the horizon."
        ),
    )
    .unit("m");
    if required { p.required() } else { p }
}

/// The `visibility_m` parameter of both commands: how far the eye reaches through the water.
fn visibility_param() -> crate::spec::ParamSpec {
    param(
        "visibility_m",
        T::Number,
        &format!(
            "How far the eye reaches through this water, metres, {WATER_VISIBILITY_MIN_M} to \
             {WATER_VISIBILITY_MAX_M}: {WATER_VISIBILITY_DEFAULT_M} is a clear pond; a murky \
             river says less. {SIGHT}"
        ),
    )
    .unit("m")
}

/// The `river` parameter of both commands: a river's course, levels, width and speed
/// ([`RIVER_DOC`]). `water.add` needs `points` and `levels_m`; `water.set` takes the fields
/// it names and leaves the rest as they are.
fn river_param(partial: bool) -> crate::spec::ParamSpec {
    let doc = if partial {
        format!(
            "{RIVER_DOC} With any of its fields: only those change. Left out altogether: the \
             water keeps what it is."
        )
    } else {
        RIVER_DOC.to_string()
    };
    param("river", T::Object, &doc)
}

/// The `flow` parameter of both commands: given, or left out (`water.add`: still water;
/// `water.set`: the water keeps its flow).
fn flow_param() -> crate::spec::ParamSpec {
    param(
        "flow",
        T::Array,
        &format!(
            "[x, z] how the water moves over the ground: its velocity in metres per second on \
             the world's axes, each within ±{WATER_FLOW_MAX_MPS}. It carries what is in it: a \
             swimming character at the whole flow, a wading one by a share that grows with the \
             depth, a loose rigid body by drag towards it. Left out of `water.add`: [0, 0], \
             still water, which carries nothing."
        ),
    )
    .unit("m/s")
}

fn add_spec() -> CommandSpec {
    spec(
        "water.add",
        "Add Water",
        &format!(
            "Adds water: an entity with a `water` component. An area: its surface is `level_m` \
             high over `outline` (everywhere when the outline is empty: the sea), and the entity \
             stands at the outline's centre, on the surface. Or a river (`river`): {RIVER} {BED} The \
             entity stands at the source, the first point, and `level_m` is the height of the \
             surface there. {WADING} The renderer draws every water: the sea, each area as a \
             pond and each river as a strip along its course. {FLOW} `query.ground` says where \
             it is water, how deep and how it flows. {SIGHT} Left out, `visibility_m` is \
             {WATER_VISIBILITY_DEFAULT_M}."
        ),
        vec![
            param(
                "name",
                T::String,
                "Its name, at most 200 characters; need not be unique.",
            )
            .default(json!("")),
            level_param(true),
            outline_param(false),
            flow_param(),
            visibility_param().default(json!(WATER_VISIBILITY_DEFAULT_M)),
            river_param(false),
            layer_param("The layer it belongs to."),
        ],
        "{id, level_m (the surface's height in the world: of a river, at its source), area_m2 \
         (null for water everywhere), length_m and fall_m (a river's: its course over the \
         ground, and how far its surface falls from source to mouth; null for an area), \
         flow_mps: [x, z] (the water's flow; of a river, in mid-stream at its source; [0, 0] \
         when it is still), visibility_m, position}",
        json!({"name": "Pond", "level_m": 0.4, "outline": [[8, -6], [18, -6], [18, 2], [8, 2]]}),
    )
}

fn set_spec() -> CommandSpec {
    spec(
        "water.set",
        "Edit Water",
        &format!(
            "Changes the water of an entity, or gives water to an entity without: only the fields \
             given change. An area (then give `outline`: [] for water everywhere at the entity's \
             height) or a river (then give `river` with `points` and `levels_m`). `level_m` \
             moves the surface (and the entity's height: of a river, all of it, from its \
             source); `outline` and `river.points` are kept in the entity's frame, so the entity \
             stays where it is; `flow` is on the world's axes. Of a river, `river` changes the \
             fields it names: its course, its levels, its width, its speed, its widths per \
             point, its bed (`river.bed: null` takes the bed away). `visibility_m` \
             changes how far the eye reaches through the water. {RIVER} {BED} Giving `outline` to a \
             river, or `river` to an area, replaces it: what it had as the other is forgotten. \
             {WADING} {FLOW} {SIGHT}"
        ),
        vec![
            param(
                "id",
                T::Entity,
                "The entity: its id as a number, or its name as a string (any case).",
            )
            .required(),
            level_param(false),
            outline_param(false),
            flow_param(),
            visibility_param(),
            river_param(true),
        ],
        "{id, level_m, area_m2, length_m, fall_m, flow_mps: [x, z], visibility_m, position}",
        json!({"id": "Crate", "outline": [[-6, -12], [14, -12], [14, 6], [-6, 6]]}),
    )
}

/// `level_m` as a world height: finite and within the coordinate limit.
fn level(p: Params<'_>) -> Result<Option<f64>, CommandError> {
    match p.f64("level_m")? {
        None => Ok(None),
        Some(v) if v.is_finite() && v.abs() <= MAX_COORDINATE_M => Ok(Some(v)),
        Some(v) => Err(bad(format!(
            "`level_m` is {v}; it must be a height in metres within ±{MAX_COORDINATE_M}"
        ))),
    }
}

/// `name` as a list of world `[x, z]` points: `min` to `max` finite points within the
/// coordinate limit, each `[x, z]`. (The gaps between points the component checks.)
fn world_points(
    name: &str,
    v: &Value,
    min: usize,
    max: usize,
    advice: &str,
) -> Result<Vec<[f64; 2]>, CommandError> {
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`{name}` must be [[x, z], ...], got {}",
            kind_of(v)
        ))
    })?;
    if !(min..=max).contains(&items.len()) {
        return Err(bad(format!(
            "`{name}` has {} points; give {min} to {max}{advice}",
            items.len()
        )));
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let xz = item.as_array().and_then(|a| match a.as_slice() {
            [x, z] => Some([x.as_f64()?, z.as_f64()?]),
            _ => None,
        });
        let Some([x, z]) = xz.filter(|q| {
            q.iter()
                .all(|c| c.is_finite() && c.abs() <= MAX_COORDINATE_M)
        }) else {
            return Err(bad(format!(
                "`{name}[{i}]` must be [x, z] in metres within ±{MAX_COORDINATE_M}, got {}",
                crate::spec::excerpt(&item.to_string())
            )));
        };
        out.push([x, z]);
    }
    Ok(out)
}

/// `outline` as world `[x, z]` points: empty (water everywhere), or 3 to
/// [`WATER_POINTS_MAX`] finite points within the coordinate limit.
fn world_outline(p: Params<'_>) -> Result<Option<Vec<[f64; 2]>>, CommandError> {
    let Some(v) = p.value("outline") else {
        return Ok(None);
    };
    if v.as_array().is_some_and(Vec::is_empty) {
        return Ok(Some(Vec::new()));
    }
    world_points(
        "outline",
        v,
        3,
        WATER_POINTS_MAX,
        ", or [] for water everywhere",
    )
    .map(Some)
}

/// What the `river` parameter gives of a river: any of its six fields.
#[derive(Default)]
struct RiverArgs {
    points: Option<Vec<[f64; 2]>>,
    levels: Option<Vec<f64>>,
    width: Option<f64>,
    speed: Option<f64>,
    widths: Option<Vec<Option<f64>>>,
    /// The `bed` as given: `Some(None)` for `null` (no bed), `Some(Some(..))` for a bed with
    /// its `depth_m` and whatever else was named, `None` when left out.
    bed: Option<Option<RiverBedArgs>>,
}

/// What the `river.bed` parameter gives: the depth, and the slope and the blend when named.
/// (That each is within its range the component checks, and its error names the field.)
#[derive(Default)]
struct RiverBedArgs {
    depth_m: Option<f64>,
    bank_slope: Option<f64>,
    blend_m: Option<f64>,
}

/// `river.bed` as given: `null` (the river cuts no bed), or an object whose fields are
/// `depth_m`, `bank_slope` and `blend_m`, each a finite number; anything else is an error that
/// names it.
fn river_bed(v: &Value) -> Result<Option<RiverBedArgs>, CommandError> {
    if v.is_null() {
        return Ok(None);
    }
    let Value::Object(fields) = v else {
        return Err(bad(format!(
            "`river.bed` must be null (no bed) or an object {{depth_m, bank_slope?, blend_m?}}, \
             got {}",
            kind_of(v)
        )));
    };
    let mut args = RiverBedArgs::default();
    for (field, value) in fields {
        match field.as_str() {
            "depth_m" => args.depth_m = Some(river_number("bed.depth_m", value)?),
            "bank_slope" => args.bank_slope = Some(river_number("bed.bank_slope", value)?),
            "blend_m" => args.blend_m = Some(river_number("bed.blend_m", value)?),
            other => {
                return Err(bad(format!(
                    "`river.bed` has no field `{other}`; the fields are depth_m, bank_slope and \
                     blend_m"
                )));
            }
        }
    }
    if args.depth_m.is_none() {
        return Err(bad(
            "`river.bed` has no `depth_m`: give how deep the water is over the centre line of \
             the river, in metres (0 to 1000)",
        ));
    }
    Ok(Some(args))
}

/// The bed the `river.bed` parameter makes: none (`null`), the one the river had (`old`) when
/// `bed` is left out, or the bed given, whose fields named change the river's and whose fields
/// left out stay as they were (the defaults for a river that cut no bed yet).
fn bed_of(given: Option<Option<RiverBedArgs>>, old: Option<&RiverBed>) -> Option<RiverBed> {
    let args = match given {
        // `null`: the river cuts no bed from now on.
        Some(None) => return None,
        Some(Some(args)) => args,
        None => return old.cloned(),
    };
    // A bed is never made without its depth (`river_bed` refuses one): 0 is never read.
    let mut bed = old.cloned().unwrap_or_else(|| RiverBed::new(0.0));
    if let Some(depth) = args.depth_m {
        bed.depth_m = depth;
    }
    if let Some(slope) = args.bank_slope {
        bed = bed.with_bank_slope(slope);
    }
    if let Some(blend) = args.blend_m {
        bed = bed.with_blend_m(blend);
    }
    Some(bed)
}

/// `river.widths_m` as a width or `null` per point: numbers and nulls. (That there is one per
/// point, each within the range, the component checks.)
fn river_widths(v: &Value) -> Result<Vec<Option<f64>>, CommandError> {
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`river.widths_m` must be [w or null, ...], one per point of the course (or [] for \
             a river of one width), got {}",
            kind_of(v)
        ))
    })?;
    if items.len() > RIVER_POINTS_MAX {
        return Err(bad(format!(
            "`river.widths_m` has {} widths; a course has at most {RIVER_POINTS_MAX} points, \
             and there is one width per point",
            items.len()
        )));
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if item.is_null() {
            out.push(None);
            continue;
        }
        let w = item.as_f64().filter(|w| w.is_finite()).ok_or_else(|| {
            bad(format!(
                "`river.widths_m[{i}]` must be a number of metres, or null for the river's \
                 `width_m`, got {}",
                kind_of(item)
            ))
        })?;
        out.push(Some(w));
    }
    Ok(out)
}

/// A number of the `river` parameter: `river.name`.
fn river_number(name: &str, v: &Value) -> Result<f64, CommandError> {
    v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| {
        bad(format!(
            "`river.{name}` must be a number, got {}",
            kind_of(v)
        ))
    })
}

/// `river.levels_m` as heights above `level_m`: finite numbers within the coordinate limit.
/// (That there is one per point the component checks.)
fn river_levels(v: &Value) -> Result<Vec<f64>, CommandError> {
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`river.levels_m` must be [y, ...], got {}",
            kind_of(v)
        ))
    })?;
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let y = item
            .as_f64()
            .filter(|y| y.is_finite() && y.abs() <= MAX_COORDINATE_M)
            .ok_or_else(|| {
                bad(format!(
                    "`river.levels_m[{i}]` must be a number within ±{MAX_COORDINATE_M}, got {}",
                    kind_of(item)
                ))
            })?;
        out.push(y);
    }
    Ok(out)
}

/// The `river` parameter: an object whose fields are `points`, `levels_m`, `width_m`,
/// `speed_mps`, `widths_m` and `bed`, each read and checked; anything else is an error that
/// names it. (The ranges, the gaps and the falling levels the component checks, and its errors
/// say so too.)
fn river_args(p: Params<'_>) -> Result<Option<RiverArgs>, CommandError> {
    let Some(v) = p.value("river") else {
        return Ok(None);
    };
    let Value::Object(fields) = v else {
        return Err(bad(format!(
            "`river` must be an object {{points, levels_m, width_m, speed_mps, widths_m, bed}}, \
             got {}",
            kind_of(v)
        )));
    };
    let mut args = RiverArgs::default();
    for (field, value) in fields {
        match field.as_str() {
            "points" => {
                args.points = Some(world_points(
                    "river.points",
                    value,
                    2,
                    RIVER_POINTS_MAX,
                    " points, from the source to the mouth",
                )?);
            }
            "levels_m" => args.levels = Some(river_levels(value)?),
            "width_m" => args.width = Some(river_number("width_m", value)?),
            "speed_mps" => args.speed = Some(river_number("speed_mps", value)?),
            "widths_m" => args.widths = Some(river_widths(value)?),
            "bed" => args.bed = Some(river_bed(value)?),
            other => {
                return Err(bad(format!(
                    "`river` has no field `{other}`; the fields are points, levels_m, width_m, \
                     speed_mps, widths_m and bed"
                )));
            }
        }
    }
    Ok(Some(args))
}

/// `flow` as a velocity on the world's axes: two finite numbers within the limit. (A flow is
/// not turned or scaled with the entity, as the outline is: it says where the water goes.)
fn world_flow(p: Params<'_>) -> Result<Option<[f64; 2]>, CommandError> {
    let Some(v) = p.value("flow") else {
        return Ok(None);
    };
    let pair = v.as_array().and_then(|a| match a.as_slice() {
        [x, z] => Some([x.as_f64()?, z.as_f64()?]),
        _ => None,
    });
    let Some([x, z]) = pair.filter(|q| {
        q.iter()
            .all(|c| c.is_finite() && c.abs() <= WATER_FLOW_MAX_MPS)
    }) else {
        return Err(bad(format!(
            "`flow` must be [x, z] in metres per second within ±{WATER_FLOW_MAX_MPS}, got {}",
            kind_of(v)
        )));
    };
    Ok(Some([x, z]))
}

/// `visibility_m` as a distance the eye reaches through the water: a finite number within
/// the component's range.
fn visibility(p: Params<'_>) -> Result<Option<f64>, CommandError> {
    match p.f64("visibility_m")? {
        None => Ok(None),
        Some(v)
            if v.is_finite() && (WATER_VISIBILITY_MIN_M..=WATER_VISIBILITY_MAX_M).contains(&v) =>
        {
            Ok(Some(v))
        }
        Some(v) => Err(bad(format!(
            "`visibility_m` is {v}; it must be a distance in metres from \
             {WATER_VISIBILITY_MIN_M} to {WATER_VISIBILITY_MAX_M}"
        ))),
    }
}

/// World `[x, z]` points in the frame of `e`: the inverse of its position, yaw and scale, as
/// `road.set` keeps a centre line.
fn into_frame(e: &Entity, points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let (s, c) = deg_to_rad(e.rotation_y_deg).psin_cos();
    let [px, _, pz] = e.position;
    points
        .iter()
        .map(|&[x, z]| {
            let (dx, dz) = (x - px, z - pz);
            [(dx * c - dz * s) / e.scale.x, (dx * s + dz * c) / e.scale.z]
        })
        .collect()
}

/// The answer for the water of entity `id`.
fn answer(edit: &Edit<'_>, id: EntityId) -> Result<Value, CommandError> {
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let water = entity
        .water()
        .ok_or_else(|| failed(format!("entity {id} has no water")))?;
    let area = water_areas(&edit.world)
        .into_iter()
        .find(|a| a.entity == id);
    // An area: its level, its area over its outline (null for water everywhere), its flow, and
    // no length or fall. A river: the level at its source, the area of its strip, the length of
    // its course and its fall, and its flow in mid-stream at the source. A river whose course
    // does not lie within the world's coordinate limit has no surface: nulls, and no flow.
    let (level, area_m2, length_m, fall_m, flow) = match &water.river {
        None => {
            let level = water.surface_y(entity).ok_or_else(|| {
                failed(format!("the surface of entity {id} is not a usable height"))
            })?;
            (
                json!(level),
                area.as_ref()
                    .filter(|a| !a.is_everywhere())
                    .map(|a| json!(a.signed_area_m2().abs()))
                    .unwrap_or(Value::Null),
                Value::Null,
                Value::Null,
                water.flow,
            )
        }
        Some(_) => {
            // The level at the source, the area of the strip, the length and the fall of the
            // course, and the current in mid-stream there.
            let said = area.as_ref().and_then(|a| {
                let c = a.river.as_ref()?;
                let source = c.points.first().copied().unwrap_or([0.0; 3]);
                let mouth = c.points.last().copied().unwrap_or([0.0; 3]);
                let flow = c.place(source[0], source[2]).map_or([0.0; 2], |at| at.flow);
                Some((
                    a.level,
                    c.area_m2(),
                    c.length_m(),
                    (source[1] - mouth[1]).max(0.0),
                    flow,
                ))
            });
            match said {
                Some((level, area_m2, length_m, fall_m, flow)) => (
                    json!(level),
                    json!(area_m2),
                    json!(length_m),
                    json!(fall_m),
                    flow,
                ),
                None => (Value::Null, Value::Null, Value::Null, Value::Null, [0.0; 2]),
            }
        }
    };
    Ok(json!({
        "id": id.0,
        "level_m": level,
        "area_m2": area_m2,
        "length_m": length_m,
        "fall_m": fall_m,
        "flow_mps": flow,
        "visibility_m": area.as_ref().map_or(water.visibility_m, |a| a.visibility_m),
        "position": entity.position,
    }))
}

/// `water.add` with `river`: the entity stands at the source, on its surface, and the course
/// is kept from there. An outline or a flow beside a river is refused.
fn add_river(
    edit: &mut Edit<'_>,
    p: Params<'_>,
    args: RiverArgs,
    outline: Option<Vec<[f64; 2]>>,
    flow: Option<[f64; 2]>,
    visibility: Option<f64>,
    level: Option<f64>,
) -> Result<EntityId, CommandError> {
    if outline.is_some_and(|o| !o.is_empty()) {
        return Err(bad(
            "`outline` is the outline of an area and `river` a river: a water is one of the two; \
             leave `outline` out",
        ));
    }
    if flow.is_some() {
        return Err(bad(
            "`flow` is how the water of an area moves; a river's runs along its course: give \
             `river.speed_mps` and leave `flow` out",
        ));
    }
    let points = args.points.ok_or_else(|| {
        bad(
            "`river` has no `points`: give the course of the river, [[x, z], ...] in world \
             metres from its source to its mouth, 2 to 256 points",
        )
    })?;
    let levels = args.levels.ok_or_else(|| {
        bad(
            "`river` has no `levels_m`: give the height of the surface above `level_m` at each \
             point of the course, [y, ...], one per point",
        )
    })?;
    // The entity stands at the source, on its surface: the course is kept from there.
    let Some(&[sx, sz]) = points.first() else {
        return Err(bad(
            "`river.points` is empty; give 2 to 256 points, from the source to the mouth",
        ));
    };
    let points: Vec<[f64; 2]> = points.iter().map(|&[x, z]| [x - sx, z - sz]).collect();
    let mut river = River::new(points, levels);
    if let Some(width) = args.width {
        river = river.with_width(width);
    }
    if let Some(speed) = args.speed {
        river = river.with_speed(speed);
    }
    if let Some(widths) = args.widths {
        river = river.with_widths(widths);
    }
    if let Some(bed) = bed_of(args.bed, None) {
        river = river.with_bed(bed);
    }
    let water = Water::with_river(river)
        .with_visibility_m(visibility.unwrap_or(WATER_VISIBILITY_DEFAULT_M));
    edit.world
        .add_entity(EntityDraft {
            name: p.str("name")?.unwrap_or("").to_string(),
            position: [sx, level.unwrap_or(0.0), sz],
            components: vec![Component::Water(water)],
            layer: layer_of(p)?.flatten(),
            ..EntityDraft::default()
        })
        .map_err(|e| bad(e.to_string()))
}

/// The river the `river` parameter makes of the entity `e`: the one it has (`old`) with the
/// fields given in place of the old ones, or a new one, and then `points` and `levels_m` are
/// both needed. The course goes into the entity's frame, as an outline does.
fn river_of(e: &Entity, args: RiverArgs, old: Option<&River>) -> Result<River, CommandError> {
    let points = match (args.points, old) {
        (Some(points), _) => into_frame(e, &points),
        (None, Some(river)) => river.points.clone(),
        (None, None) => {
            return Err(bad(
                "`river` has no `points`: give the course of the river, [[x, z], ...] in world \
                 metres from its source to its mouth, 2 to 256 points",
            ));
        }
    };
    let levels = match (args.levels, old) {
        (Some(levels), _) => levels,
        (None, Some(river)) => river.levels_m.clone(),
        (None, None) => {
            return Err(bad(
                "`river` has no `levels_m`: give the height of the surface above the entity's \
                 height at each point of the course, [y, ...], one per point",
            ));
        }
    };
    let mut river = River::new(points, levels);
    // What it keeps of the river it was: its width, its speed, its widths per point and its
    // bed, where they are not given.
    if let Some(before) = old {
        river.width_m = before.width_m;
        river.speed_mps = before.speed_mps;
        river.widths_m = before.widths_m.clone();
        river.bed = before.bed.clone();
    }
    if let Some(width) = args.width {
        river = river.with_width(width);
    }
    if let Some(speed) = args.speed {
        river = river.with_speed(speed);
    }
    if let Some(widths) = args.widths {
        river = river.with_widths(widths);
    }
    river.bed = bed_of(args.bed, old.and_then(|r| r.bed.as_ref()));
    Ok(river)
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let level = level(p)?;
    let outline = world_outline(p)?;
    let flow = world_flow(p)?;
    let visibility = visibility(p)?;
    if let Some(args) = river_args(p)? {
        let id = add_river(edit, p, args, outline, flow, visibility, level)?;
        return answer(edit, id);
    }
    let level = level.unwrap_or(0.0);
    let outline = outline.unwrap_or_default();
    let flow = flow.unwrap_or([0.0; 2]);
    // The entity stands at the outline's centre, on the surface.
    let (mut cx, mut cz) = (0.0, 0.0);
    if !outline.is_empty() {
        for &[x, z] in &outline {
            cx += x;
            cz += z;
        }
        cx /= outline.len() as f64;
        cz /= outline.len() as f64;
    }
    let offsets: Vec<[f64; 2]> = outline.iter().map(|&[x, z]| [x - cx, z - cz]).collect();
    let id = edit
        .world
        .add_entity(EntityDraft {
            name: p.str("name")?.unwrap_or("").to_string(),
            position: [cx, level, cz],
            components: vec![Component::Water(
                Water::new(0.0, offsets)
                    .with_flow(flow)
                    .with_visibility_m(visibility.unwrap_or(WATER_VISIBILITY_DEFAULT_M)),
            )],
            layer: layer_of(p)?.flatten(),
            ..EntityDraft::default()
        })
        .map_err(|e| bad(e.to_string()))?;
    answer(edit, id)
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("id", &edit.world)?;
    let level = level(p)?;
    let outline = world_outline(p)?;
    let flow = world_flow(p)?;
    let visibility = visibility(p)?;
    let river = river_args(p)?;
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let old = entity.water();
    if river.is_some() && outline.is_some() {
        return Err(bad(
            "`outline` is the outline of an area and `river` a river: a water is one of the two",
        ));
    }
    let mut water = if let Some(args) = river {
        // The river it is, with the fields given, or a new one: what it had as an area is
        // forgotten.
        if flow.is_some() {
            return Err(bad(
                "`flow` is how the water of an area moves; a river's runs along its course: give \
                 `river.speed_mps`",
            ));
        }
        Water::with_river(river_of(entity, args, old.and_then(|w| w.river.as_ref()))?)
    } else {
        let local = outline.as_deref().map(|pts| into_frame(entity, pts));
        let mut water = match (old, &local) {
            (Some(w), _) => w.clone(),
            (None, Some(_)) => Water::default(),
            (None, None) => {
                return Err(bad(format!(
                    "entity {id} has no water; give `outline` to make it some ([] for water \
                     everywhere), or `river` for a river"
                )));
            }
        };
        if let Some(points) = local {
            // An area: the river it was is forgotten.
            water.outline = points;
            water.river = None;
        } else if water.river.is_some() && flow.is_some() {
            return Err(bad(format!(
                "entity {id} is a river, whose water runs along its course: give \
                 `river.speed_mps`, or `outline` to make it an area"
            )));
        }
        if let Some(flow) = flow {
            water.flow = flow;
        }
        water
    };
    // How far the eye reaches through it: said, or as it was (a water that becomes a river
    // keeps it too: it is the same water).
    if let Some(visibility) = visibility {
        water.visibility_m = visibility;
    } else if let Some(old) = old {
        water.visibility_m = old.visibility_m;
    }
    let e = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    if let Some(level) = level {
        e.position[1] = level;
    }
    e.set_component(Component::Water(water));
    answer(edit, id)
}
