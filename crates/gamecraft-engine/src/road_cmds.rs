//! Roads: `road.add` and `road.set`.
//!
//! A road is an entity with a `road` component: a centre line with a width that lies on the
//! terrain (`gamecraft_world::road`). These commands take the centre line in world `[x, z]`
//! and keep it in the entity's frame, and they choose the road's tier where it overlaps other
//! roads, so junctions never show two coplanar surfaces. A road is removed with
//! `entity.remove` (or its component with `entity.remove_component`); `entity.add` and
//! `entity.set_component` take a road component as given, tier included. Its `material`
//! (images of the pack's assets, in tiles, with a tint), its `wear` and its `ruts` are objects
//! the world checks, field by field. Its `markings` name kinds of road marking by id
//! (`marking.list`): the paint is derived on the road, never stored (`docs/decisions.md`,
//! 2026-12-06).

use crate::entity_cmds::{layer_of, layer_param};
use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, kind_of, nearest, param, spec};
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_world::limits::{
    MAX_COORDINATE_M, ROAD_MARKINGS_MAX, ROAD_POINT_GAP_MIN_M, ROAD_POINTS_MAX, ROAD_POINTS_MIN,
    ROAD_TIER_MAX,
};
use gamecraft_world::{
    Component, Entity, EntityDraft, EntityId, Road, RoadEnds, RoadFlatten, RoadMarking,
    RoadMaterial, RoadRuts, RoadWear, World, free_road_tier, retier_roads,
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

const ENDS: [&str; 2] = ["round", "flat"];

const MATERIAL_DOC: &str = "Images of the pack's assets on the surface, in tiles with a tint: \
 {base?: asset path of a colour image (PNG or JPEG), normal?: path of a normal map, repeat_m?: \
 [along, across] metres one tile covers (default [4, the road's width]), tint?: [r, g, b] \
 linear 0 to 1 (default [1, 1, 1])}. `base` or `normal` is required; asset.import adds an \
 image to the pack. Without it the road is its flat `color`.";

const WEAR_DOC: &str = "Wear along the wheel tracks: {strength: 0 to 1 (how dark and smooth \
 the tracks get), scale_m: the size of its patches, 0.05 to 1000}. Two bands a quarter of the \
 width from each edge, nothing at the edges; the same on every run.";

const RUTS_DOC: &str = "Ruts along the wheel tracks: {depth_m: how deep the surface is sunk on  the tracks' centres, 0.001 to 0.5, width_m: the width of each track, 0.02 to 100 (at most  half the road's width: a wider one fills it)}. Two tracks a quarter of the width from each  edge, as the wear's: the surface sinks to the depth at the centre of each and rises to its  edges, and is darker the deeper they are; rays meet the sunk surface, and the road's  markings follow it. The look only: nothing sinks into a rut. `null` (road.set) removes them.";

const FLATTEN_DOC: &str = "Level the ground under the road: {shoulder_m: metres beyond each \
 edge over which the ground blends back to the terrain, 0 to 1000, max_cut_m?: the most the \
 ground may be raised or lowered, metres, 0 to 1000 (left out: no limit), profile?: \"follow\" \
 (default: the ground under the centre line, smoothed along the road) or \"balanced\" (the mean \
 ground over balance_window_m? = 100 centred at each station, cut and fill balancing over it, \
 brought under max_grade? = 8 percent; both 0 < grade <= 100 and 8 <= window <= 10000 are read \
 only with it), wall?: {above_m: 0.25 to 1000, the height difference between the bed and the \
 ground beside it above which the shoulder is a wall, color?: linear RGB of the wall, \
 material?: as a road's, images on it}, shoulder_layer?: the name of a terrain layer the ground \
 beside the road is painted with, fully out to half the shoulder}. Across the road the ground \
 takes the profile's height; where two such roads meet the one with the higher tier wins, and \
 where three or more meet one level patch is blended into each of them (query.road_junctions). \
 The terrain, the simulation and the road's surface all stand on the levelled ground; the \
 walls are solid. `null` (road.set) lays the road on the terrain as it is again.";

const MARKINGS_DOC: &str = "Road markings, [{kind, offset_m?, from_m?, to_m?}, ...], at most 16: \
 `kind` names a kind of `marking.list` (the engine's `centre`, `centre-dashed`, `lane-dashed`, \
 `edge-left` and `edge-right`, or one of a pack's `markings.json`), in the order they are \
 drawn. `offset_m` moves the line across the road from where the kind measures it (metres \
 from the centre line, or from the left or right edge as the kind says); `from_m` and `to_m` \
 are where along the road it runs, metres from the first point (the whole road when left \
 out). The paint is derived on the road: on its surface (in its ruts too), a lift above it, \
 and it stops where a road of a higher tier lies on top. [] (road.set) removes them.";

fn points_param(doc: &str) -> crate::spec::ParamSpec {
    param("points", T::Array, doc).unit("m")
}

/// The parameters both commands share, after `points`.
fn shape_params(defaults: bool) -> Vec<crate::spec::ParamSpec> {
    let with = |p: crate::spec::ParamSpec, v: Value| if defaults { p.default(v) } else { p };
    vec![
        with(
            param("width_m", T::Number, "Width, 0.1 to 200.").unit("m"),
            json!(6),
        ),
        with(
            param(
                "widths_m",
                T::Array,
                "A width per point (each 0.1 to 200) replacing `width_m`, changing linearly \
                 along each segment; [] uses `width_m` everywhere.",
            )
            .unit("m"),
            json!([]),
        ),
        with(
            param(
                "color",
                T::Color,
                "Surface colour, linear RGB 0 to 1; asphalt by default.",
            ),
            json!([0.05, 0.05, 0.055]),
        ),
        with(
            param(
                "lift_m",
                T::Number,
                "How high the surface lies above the ground, 0.005 to 1.",
            )
            .unit("m"),
            json!(0.03),
        ),
        with(
            param(
                "ends",
                T::String,
                "How the road ends at its first and last point.",
            )
            .allowed(&ENDS),
            json!("round"),
        ),
        param("material", T::Object, MATERIAL_DOC),
        param("wear", T::Object, WEAR_DOC),
        param("markings", T::Array, MARKINGS_DOC),
        param("flatten", T::Object, FLATTEN_DOC),
        param("ruts", T::Object, RUTS_DOC),
    ]
}

fn tier_param(add: bool) -> crate::spec::ParamSpec {
    let doc = if add {
        "Which road is on top where roads overlap, 0 to 7 (each tier 0.01 m higher), or \
         \"auto\": the lowest tier no road it overlaps uses."
    } else {
        "0 to 7, or \"auto\": the lowest tier no road it overlaps uses. Left out, the tier \
         stays."
    };
    let p = param("tier", T::Any, doc);
    if add { p.default(json!("auto")) } else { p }
}

fn retier_param() -> crate::spec::ParamSpec {
    param(
        "retier_all",
        T::Boolean,
        "After the change, gives every road of the world its tier again: in id order, the \
         lowest tier no earlier road it overlaps uses (for a world whose roads were written as \
         data). Explicit tiers are replaced.",
    )
    .default(json!(false))
}

fn add_spec() -> CommandSpec {
    let mut params = vec![
        param(
            "name",
            T::String,
            "Its name, at most 200 characters; need not be unique.",
        )
        .default(json!("")),
        points_param(&format!(
            "The centre line, [[x, z], ...] in world metres, {ROAD_POINTS_MIN} to \
             {ROAD_POINTS_MAX} points, consecutive points at least {ROAD_POINT_GAP_MIN_M} m \
             apart. Heights follow the terrain."
        ))
        .required(),
    ];
    params.extend(shape_params(true));
    params.push(tier_param(true));
    params.push(layer_param("The layer it belongs to."));
    params.push(retier_param());
    spec(
        "road.add",
        "Add Road",
        "Adds a road: an entity at the first point of its centre line with a `road` component. \
         The engine drapes its surface on the terrain (clipped to the terrain's triangles, \
         `lift_m` above them, so it follows the ground exactly), draws it, and rays and lines \
         of sight hit it with the road's id. Where it overlaps other roads it takes a tier none \
         of them uses, so a junction never shows two surfaces at the same height. With \
         `flatten` the ground under it is levelled first (the terrain follows the road, so a \
         road across a slope is no ledge). Characters walk on the terrain beneath it. Its \
         `markings` name kinds of road marking by id; `marking.list` shows the kinds there are.",
        params,
        "{id, tier, length_m, position}",
        json!({
            "name": "High Street",
            "points": [[-30, 20], [0, 18], [24, 36]],
            "width_m": 7,
            "markings": [{"kind": "centre-dashed"}, {"kind": "edge-left"}, {"kind": "edge-right"}]
        }),
    )
}

fn set_spec() -> CommandSpec {
    let mut params = vec![
        param(
            "id",
            T::Entity,
            "The entity: its id as a number, or its name as a string (any case). One without a \
             road gets one (then `points` is required).",
        )
        .required(),
        points_param(&format!(
            "A new centre line, [[x, z], ...] in world metres, {ROAD_POINTS_MIN} to \
             {ROAD_POINTS_MAX} points; kept in the entity's frame, so the entity stays where it \
             is."
        )),
    ];
    params.extend(shape_params(false));
    params.push(tier_param(false));
    params.push(retier_param());
    spec(
        "road.set",
        "Edit Road",
        "Changes the road of an entity, or gives one to an entity without: only the fields \
         given change (`widths_m: []` goes back to one width; `material: null`, `wear: null`, \
         `flatten: null` and `ruts: null` remove them; a `material` or `flatten` replaces the \
         whole of the old one). A road that gets new points or widths keeps its tier unless \
         `tier` says otherwise. The ground is rebuilt where a flattening road changed. \
         `markings` replaces the whole list ([] removes them); `entity.get` shows them.",
        params,
        "{id, tier, length_m, changed_tiers (with retier_all)}",
        json!({"id": "Crate", "points": [[-6, 4], [12, 4]], "width_m": 4, "lift_m": 0.05,
               "ruts": {"depth_m": 0.04, "width_m": 0.5},
               "markings": [{"kind": "centre"}, {"kind": "centre", "offset_m": 1}]}),
    )
}

/// `v` as a `T` (an object of fields); an error names the field: serde's own sentence for an
/// unknown field, else the first field that alone breaks an object that is otherwise valid
/// (`valid`: a value of every field), else serde's sentence (a missing field names itself).
pub(crate) fn parse_object<T: serde::de::DeserializeOwned>(
    v: &Value,
    name: &str,
    valid: &[(&str, Value)],
) -> Result<T, CommandError> {
    serde_json::from_value(v.clone()).map_err(|e| {
        let why = e.to_string();
        let Some(object) = v.as_object() else {
            return bad(format!("`{name}` must be an object, got {}", kind_of(v)));
        };
        if why.starts_with("unknown field") {
            return bad(format!("`{name}`: {why}"));
        }
        for (key, value) in object {
            let mut probe: serde_json::Map<String, Value> = valid
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect();
            probe.insert(key.clone(), value.clone());
            if let Err(e) = serde_json::from_value::<T>(Value::Object(probe)) {
                return bad(format!("`{name}`: field `{key}`: {e}"));
            }
        }
        bad(format!("`{name}`: {why}"))
    })
}

/// `material` as the component takes it: `None` when left out, `Some(None)` for `null`
/// (`road.set` removes it). The world checks what it names.
fn material(p: Params<'_>) -> Result<Option<Option<RoadMaterial>>, CommandError> {
    if p.is_null("material") {
        return Ok(Some(None));
    }
    let Some(v) = p.value("material") else {
        return Ok(None);
    };
    let valid = [
        ("base", json!("roads/a.png")),
        ("normal", json!("roads/a_n.png")),
        ("repeat_m", json!([4.0, 4.0])),
        ("tint", json!([1.0, 1.0, 1.0])),
    ];
    parse_object(v, "material", &valid).map(|m| Some(Some(m)))
}

/// `wear` as the component takes it: as [`material`].
fn wear(p: Params<'_>) -> Result<Option<Option<RoadWear>>, CommandError> {
    if p.is_null("wear") {
        return Ok(Some(None));
    }
    let Some(v) = p.value("wear") else {
        return Ok(None);
    };
    let valid = [("strength", json!(0.3)), ("scale_m", json!(2.0))];
    parse_object(v, "wear", &valid).map(|w| Some(Some(w)))
}

/// `ruts` as the component takes it: as [`material`]. The world checks its ranges.
fn ruts(p: Params<'_>) -> Result<Option<Option<RoadRuts>>, CommandError> {
    if p.is_null("ruts") {
        return Ok(Some(None));
    }
    let Some(v) = p.value("ruts") else {
        return Ok(None);
    };
    let valid = [("depth_m", json!(0.05)), ("width_m", json!(0.6))];
    parse_object(v, "ruts", &valid).map(|r| Some(Some(r)))
}

/// `markings` as the component takes it: `None` when left out, `Some([])` for `null`. Each
/// `kind` must be one the world knows (a pack's, else the engine's own) and the error names the
/// entry and the nearest kind; the numbers are checked with the road.
fn markings(p: Params<'_>, world: &World) -> Result<Option<Vec<RoadMarking>>, CommandError> {
    if p.is_null("markings") {
        return Ok(Some(Vec::new()));
    }
    let Some(v) = p.value("markings") else {
        return Ok(None);
    };
    let Some(items) = v.as_array() else {
        return Err(bad(format!(
            "`markings` must be an array of {{kind, offset_m?, from_m?, to_m?}}, got {}",
            kind_of(v)
        )));
    };
    if items.len() > ROAD_MARKINGS_MAX {
        return Err(bad(format!(
            "`markings` has {} entries; a road carries at most {ROAD_MARKINGS_MAX}",
            items.len()
        )));
    }
    let known: Vec<String> = world.marking_kinds().map(|k| k.id.clone()).collect();
    let valid = [
        ("kind", json!("centre")),
        ("offset_m", json!(0.5)),
        ("from_m", json!(2.0)),
        ("to_m", json!(8.0)),
    ];
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if !item.is_object() {
            return Err(bad(format!(
                "`markings[{i}]` must be an object {{kind, offset_m?, from_m?, to_m?}}, got {}",
                kind_of(item)
            )));
        }
        let Some(kind) = item.get("kind").and_then(Value::as_str) else {
            return Err(bad(format!(
                "`markings[{i}].kind` is required: the id of a kind of road marking (marking.list \
                 shows them)"
            )));
        };
        if world.marking_kind(kind).is_none() {
            let hint = nearest(kind, known.iter().map(String::as_str))
                .map(|n| format!("; the nearest is {n:?}"))
                .unwrap_or_default();
            return Err(bad(format!(
                "`markings[{i}].kind` is {kind:?}: no marking kind has that id{hint} (the kinds \
                 are {}; a pack's markings.json adds one)",
                known.join(", ")
            )));
        }
        let name = format!("markings[{i}]");
        out.push(parse_object(item, &name, &valid)?);
    }
    Ok(Some(out))
}

/// `flatten` as the component takes it: as [`material`]. The world checks its ranges.
fn flatten(p: Params<'_>) -> Result<Option<Option<RoadFlatten>>, CommandError> {
    if p.is_null("flatten") {
        return Ok(Some(None));
    }
    let Some(v) = p.value("flatten") else {
        return Ok(None);
    };
    let valid = [
        ("shoulder_m", json!(4.0)),
        ("max_cut_m", json!(2.0)),
        ("profile", json!("balanced")),
        ("max_grade", json!(8.0)),
        ("balance_window_m", json!(100.0)),
        ("wall", json!({"above_m": 2.0})),
        ("shoulder_layer", json!("dirt")),
    ];
    parse_object(v, "flatten", &valid).map(|f| Some(Some(f)))
}

/// The centre line of `points` in world `[x, z]`: the count, every number and the gaps
/// checked, the error naming the point.
fn world_points(p: Params<'_>) -> Result<Option<Vec<[f64; 2]>>, CommandError> {
    let Some(v) = p.value("points") else {
        return Ok(None);
    };
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`points` must be [[x, z], ...], got {}",
            kind_of(v)
        ))
    })?;
    if !(ROAD_POINTS_MIN..=ROAD_POINTS_MAX).contains(&items.len()) {
        return Err(bad(format!(
            "`points` has {} points; a road has {ROAD_POINTS_MIN} to {ROAD_POINTS_MAX} (split a \
             longer one into several roads)",
            items.len()
        )));
    }
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(items.len());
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
                "`points[{i}]` must be [x, z] in metres within ±{MAX_COORDINATE_M}, got {}",
                crate::spec::excerpt(&item.to_string())
            )));
        };
        if let Some(&[px, pz]) = out.last() {
            let gap = ((x - px) * (x - px) + (z - pz) * (z - pz)).sqrt();
            if gap.is_nan() || gap < ROAD_POINT_GAP_MIN_M {
                return Err(bad(format!(
                    "`points[{i}]` [{x}, {z}] is {gap} m from `points[{}]`; consecutive points \
                     must be at least {ROAD_POINT_GAP_MIN_M} m apart (leave out the repeated \
                     point)",
                    i - 1
                )));
            }
        }
        out.push([x, z]);
    }
    Ok(Some(out))
}

/// `widths_m` as numbers (ranges are checked with the road).
fn widths(p: Params<'_>) -> Result<Option<Vec<f64>>, CommandError> {
    let Some(v) = p.value("widths_m") else {
        return Ok(None);
    };
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`widths_m` must be an array of numbers, got {}",
            kind_of(v)
        ))
    })?;
    if items.len() > ROAD_POINTS_MAX {
        return Err(bad(format!(
            "`widths_m` has {} widths; give one per point, at most {ROAD_POINTS_MAX}",
            items.len()
        )));
    }
    items
        .iter()
        .enumerate()
        .map(|(i, w)| {
            w.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                bad(format!(
                    "`widths_m[{i}]` must be a number of metres, got {}",
                    kind_of(w)
                ))
            })
        })
        .collect::<Result<Vec<f64>, _>>()
        .map(Some)
}

/// `color` as linear RGB.
fn color(p: Params<'_>) -> Result<Option<[f32; 3]>, CommandError> {
    let Some(v) = p.value("color") else {
        return Ok(None);
    };
    let rgb = v.as_array().and_then(|a| match a.as_slice() {
        [r, g, b] => Some([r.as_f64()?, g.as_f64()?, b.as_f64()?]),
        _ => None,
    });
    match rgb.filter(|c| c.iter().all(|x| (0.0..=1.0).contains(x))) {
        Some(c) => Ok(Some(c.map(|x| x as f32))),
        None => Err(bad(format!(
            "`color` must be [r, g, b], each 0 to 1 (linear), got {}",
            crate::spec::excerpt(&v.to_string())
        ))),
    }
}

/// What `tier` asks for: a tier, `Some(None)` for "auto", `None` when left out.
fn tier(p: Params<'_>) -> Result<Option<Option<u32>>, CommandError> {
    let Some(v) = p.value("tier") else {
        return Ok(None);
    };
    if v.as_str() == Some("auto") {
        return Ok(Some(None));
    }
    match v.as_u64().and_then(|t| u32::try_from(t).ok()) {
        Some(t) if t <= ROAD_TIER_MAX => Ok(Some(Some(t))),
        _ => Err(bad(format!(
            "`tier` must be a whole number from 0 to {ROAD_TIER_MAX} or \"auto\", got {}",
            crate::spec::excerpt(&v.to_string())
        ))),
    }
}

fn ends(p: Params<'_>) -> Result<Option<RoadEnds>, CommandError> {
    let Some(name) = p.str("ends")? else {
        return Ok(None);
    };
    RoadEnds::ALL
        .into_iter()
        .find(|e| e.name() == name)
        .map(Some)
        .ok_or_else(|| bad(format!("`ends` is {name:?}; use \"round\" or \"flat\"")))
}

/// Changes `road` by the shape parameters given; `points` are already in the entity's frame.
/// `world` knows the kinds of marking `markings` may name.
fn apply(
    road: &mut Road,
    p: Params<'_>,
    points: Option<Vec<[f64; 2]>>,
    world: &World,
) -> Result<(), CommandError> {
    if let Some(points) = points {
        road.points = points;
    }
    if let Some(w) = p.f64("width_m")? {
        road.width_m = w;
    }
    if let Some(w) = widths(p)? {
        road.widths_m = w;
    }
    if let Some(c) = color(p)? {
        road.color = c;
    }
    if let Some(l) = p.f64("lift_m")? {
        road.lift_m = l;
    }
    if let Some(e) = ends(p)? {
        road.ends = e;
    }
    if let Some(m) = material(p)? {
        road.material = m;
    }
    if let Some(w) = wear(p)? {
        road.wear = w;
    }
    if let Some(m) = markings(p, world)? {
        road.markings = m;
    }
    if let Some(f) = flatten(p)? {
        road.flatten = f;
    }
    if let Some(r) = ruts(p)? {
        road.ruts = r;
    }
    Ok(())
}

/// World `[x, z]` points in the frame of `e`: the inverse of its position, yaw and scale.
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

/// Sets the tier of the road on `id` (`None`: the free one), checks the entity, and with
/// `retier_all` re-tiers every road. Returns the result object.
fn finish(
    edit: &mut Edit<'_>,
    id: EntityId,
    wanted: Option<Option<u32>>,
    retier_all: bool,
) -> Result<Value, CommandError> {
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    entity.validate().map_err(|e| bad(e.to_string()))?;
    if let Some(wanted) = wanted {
        let road = entity
            .road()
            .ok_or_else(|| failed(format!("entity {id} has no road")))?;
        let tier = match wanted {
            Some(t) => t,
            None => free_road_tier(&edit.world, entity, road),
        };
        if let Some(r) = edit.world.entity_mut(id).and_then(Entity::road_mut) {
            r.tier = tier;
        }
    }
    let changed = retier_all.then(|| retier_roads(&mut edit.world).changed);
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let road = entity
        .road()
        .ok_or_else(|| failed(format!("entity {id} has no road")))?;
    let mut out = json!({
        "id": id.0,
        "tier": road.tier,
        "length_m": road.length_m(entity),
        "position": entity.position,
    });
    if let (Some(n), Some(map)) = (changed, out.as_object_mut()) {
        map.insert("changed_tiers".into(), json!(n));
    }
    Ok(out)
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let points = world_points(p)?.ok_or_else(|| bad("missing `points`"))?;
    let Some(&[x0, z0]) = points.first() else {
        return Err(bad("missing `points`"));
    };
    let offsets: Vec<[f64; 2]> = points.iter().map(|&[x, z]| [x - x0, z - z0]).collect();
    let mut road = Road::new(Vec::new());
    apply(&mut road, p, Some(offsets), &edit.world)?;
    let wanted = tier(p)?.unwrap_or(None);
    road.tier = wanted.unwrap_or(0);
    let position = [x0, edit.ground_or_none(x0, z0).unwrap_or(0.0), z0];
    let id = edit
        .world
        .add_entity(EntityDraft {
            name: p.str("name")?.unwrap_or("").to_string(),
            position,
            components: vec![Component::Road(road)],
            layer: layer_of(p)?.flatten(),
            ..EntityDraft::default()
        })
        .map_err(|e| bad(e.to_string()))?;
    finish(
        edit,
        id,
        Some(wanted),
        p.bool("retier_all")?.unwrap_or(false),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("id", &edit.world)?;
    let points = world_points(p)?;
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let local = points.as_deref().map(|pts| into_frame(entity, pts));
    let mut road = match (entity.road(), &local) {
        (Some(r), _) => r.clone(),
        (None, Some(_)) => Road::new(Vec::new()),
        (None, None) => {
            return Err(bad(format!(
                "entity {id} has no road; give `points` to make it one"
            )));
        }
    };
    apply(&mut road, p, local, &edit.world)?;
    let wanted = tier(p)?;
    if let Some(Some(t)) = wanted {
        road.tier = t;
    }
    let e = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    e.set_component(Component::Road(road));
    finish(edit, id, wanted, p.bool("retier_all")?.unwrap_or(false))
}
