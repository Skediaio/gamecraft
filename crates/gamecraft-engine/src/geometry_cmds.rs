//! Spatial queries: `query.ground_height`, `query.ground`, `query.raycast` and
//! `query.line_of_sight`.
//!
//! A ray hits the terrain (the triangle surface of [`gamecraft_world::HeightField`]) and the
//! `shape` component of every entity, solid or not: a box turned as its entity is (by its
//! yaw, and by its pitch and roll when it is tilted), a sphere or a capped cylinder, sized by
//! `size * scale` and standing on the entity's position. With `plants: true` a plant is hit too, as an upright cylinder
//! ([`plant_cylinder`]): its trunk where its species has one, else the cylinder around the whole
//! plant. Characters are not hit yet. A ray that starts inside a shape hits it at distance 0.
//! The ray maths is [`gamecraft_sim::ray`], the very code the simulation uses for projectiles
//! and perception (which never hit plants: a line of sight says beside `clear` how much the
//! leaves along it leave visible, [`gamecraft_sim::vegetation`], as a character's sight counts
//! it).
//!
//! `query.ground` is `query.ground_height` for many points at once, for the generator of a
//! large map that needs the ground under a thousand piers: one call, however many points.
//! Both also say whether a point is under water (a `water` component) and how deep: the
//! surface there is water, else ground.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_math::{Portable, rad_to_deg};
use gamecraft_sim::ray::{self, Found, PlantCylinder, along, normalize};
use gamecraft_sim::vegetation;
use gamecraft_world::debug_draw::Geometry;
use gamecraft_world::{Entity, WaterArea, depth_at, surface_at, water_areas};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: ground_height_spec,
        handler: Handler::Query(ground_height),
    },
    Registration {
        spec: ground_spec,
        handler: Handler::Query(ground),
    },
    Registration {
        spec: raycast_spec,
        handler: Handler::Query(raycast),
    },
    Registration {
        spec: line_of_sight_spec,
        handler: Handler::Query(line_of_sight),
    },
];

/// Shortest `max_m` of a ray, metres.
const RAY_MIN_M: f64 = 0.01;
/// Longest `max_m` of a ray, metres.
const RAY_MAX_M: f64 = 100_000.0;
/// `max_m` when left out, metres.
const RAY_DEFAULT_M: f64 = 1000.0;
/// Most points one `query.ground` takes: thousands at once, never a list to exhaust memory.
pub const MAX_GROUND_POINTS: usize = 65_536;
/// Largest absolute value of a coordinate of a point of `query.ground`, metres.
const MAX_POINT_COORDINATE_M: f64 = 1e6;

const NOT_HIT: &str = "Characters are not hit yet.";
/// What the answer says of a plant hit as the cylinder around its whole size.
const BOUNDING_CYLINDER: &str = "bounding cylinder";

fn ground_height_spec() -> CommandSpec {
    spec(
        "query.ground_height",
        "Ground Height",
        "The terrain's height, surface normal and slope at a point of the ground plane of the \
         current world, and whether the point is under water (a `water` component: the surface \
         there is \"water\" and `water_depth_m` how deep the ground is under it, else the \
         surface is \"ground\" and both are null). Terrain only (shapes are not ground); null \
         outside the terrain or without one.",
        vec![
            param("x", T::Number, "East-west coordinate.")
                .required()
                .unit("m"),
            param("z", T::Number, "North-south coordinate (north is -z).")
                .required()
                .unit("m"),
        ],
        "{x, z, height_m: number | null, normal: [x, y, z] | null, slope_deg: number | null, \
         surface: \"ground\" | \"water\" | null, water_level_m: number | null, water_depth_m: \
         number | null}",
        json!({"x": 8, "z": -10}),
    )
    .query()
}

/// The ground at `x`, `z` of `field`, with the water of `areas` over it: the answer of
/// `query.ground_height` for one point (nulls without ground).
fn ground_point(
    field: Option<&gamecraft_world::HeightField>,
    areas: &[WaterArea],
    x: f64,
    z: f64,
) -> Value {
    let height = field.and_then(|f| f.height_at(x, z));
    let normal = field.and_then(|f| f.normal_at(x, z));
    let slope = normal.map(|[nx, ny, nz]| rad_to_deg((nx * nx + nz * nz).sqrt().patan2(ny)));
    // Under water when a water area covers the point and its surface is above the ground.
    let wet = height.and_then(|h| depth_at(areas, x, z, h));
    let level = wet.and_then(|_| surface_at(areas, x, z)).map(|a| a.level);
    json!({
        "x": x,
        "z": z,
        "height_m": height,
        "normal": normal,
        "slope_deg": slope,
        "surface": height.map_or(Value::Null, |_| if wet.is_some() { json!("water") } else { json!("ground") }),
        "water_level_m": level,
        "water_depth_m": wet,
    })
}

fn ground_height(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let x = p.f64("x")?.ok_or_else(|| bad("missing `x`"))?;
    let z = p.f64("z")?.ok_or_else(|| bad("missing `z`"))?;
    let areas = water_areas(session.current_world());
    Ok(ground_point(session.current_heights(), &areas, x, z))
}

fn ground_spec() -> CommandSpec {
    spec(
        "query.ground",
        "Ground at Points",
        "The terrain's height, surface normal and slope at many points of the ground plane \
         of the current world, in one call, and for each whether it is under water: \
         query.ground_height for a list of points, for the generator of a large map (where a \
         pier ends, where a building must not stand). Terrain only (shapes are not ground); \
         null, point by point, outside the terrain or without one.",
        vec![
            param(
                "points",
                T::Array,
                &format!(
                    "[[x, z], ...] on the ground plane, 1 to {MAX_GROUND_POINTS} of them, each a \
                 coordinate within ±{MAX_POINT_COORDINATE_M} m; answered in order."
                ),
            )
            .required()
            .unit("m"),
        ],
        "{points: [{x, z, height_m: number | null, normal: [x, y, z] | null, slope_deg: \
         number | null, surface: \"ground\" | \"water\" | null, water_level_m: number | null, \
         water_depth_m: number | null}, ...]}: one per point given, in order",
        json!({"points": [[8, -10], [12, -4], [500, 500]]}),
    )
    .query()
}

fn ground(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let list = p
        .value("points")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("`points` must be a list of points: [[x, z], ...]"))?;
    if list.is_empty() || list.len() > MAX_GROUND_POINTS {
        return Err(bad(format!(
            "`points` holds {} points; give 1 to {MAX_GROUND_POINTS}",
            list.len()
        )));
    }
    let field = session.current_heights();
    let areas = water_areas(session.current_world());
    let mut points = Vec::with_capacity(list.len());
    for (i, v) in list.iter().enumerate() {
        let wrong = |what: &str| {
            bad(format!(
                "`points[{i}]` must be [x, z], two numbers of metres within ±{MAX_POINT_COORDINATE_M}; \
                 got {what}"
            ))
        };
        let Some(pair) = v.as_array().filter(|pair| pair.len() == 2) else {
            return Err(wrong(&crate::spec::kind_of(v)));
        };
        let mut xz = [0.0; 2];
        for (slot, item) in xz.iter_mut().zip(pair) {
            *slot = item
                .as_f64()
                .filter(|n| n.is_finite() && n.abs() <= MAX_POINT_COORDINATE_M)
                .ok_or_else(|| wrong(&crate::spec::kind_of(item)))?;
        }
        points.push(ground_point(field, &areas, xz[0], xz[1]));
    }
    Ok(json!({ "points": points }))
}

/// The upright cylinder a plant entity is hit as with `plants: true`: its trunk where its
/// species has one ([`crate::plants::trunk`]), else the cylinder around the whole plant (as
/// wide as its mature width and as tall as its mature height); the plant's growth and the
/// entity's scale applied as the renderer sizes it. `None` for an entity without a plant, or
/// for a species the library does not know: not hit.
fn plant_cylinder(e: &Entity) -> Option<PlantCylinder> {
    let plant = e.plant()?;
    let size = plant.growth * e.scale.middle();
    let (radius, height) = match crate::plants::trunk(&plant.species) {
        Some(trunk) => (trunk.radius_m, trunk.height_m),
        None => {
            let species = crate::plants::species_info(&plant.species)?;
            (species.mature_width_m / 2.0, species.mature_height_m)
        }
    };
    let (radius, height) = (radius * size, height * size);
    (radius.is_finite() && height.is_finite() && radius > 0.0 && height > 0.0)
        .then_some((radius, height))
}

/// The nearest hit within `max_m` of a ray with a unit `dir` in the current world, through
/// its spatial index: only the entities the ray's ground projection crosses are looked at.
/// With `plants`, a plant is hit as [`plant_cylinder`] says.
fn cast(
    session: &Session,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    plants: bool,
) -> Option<Found> {
    session.with_index(|index| {
        let (world, heights) = (session.current_world(), session.current_heights());
        if plants {
            ray::cast_counted_with_plants(
                world,
                heights,
                Some(index),
                origin,
                dir,
                max_m,
                &plant_cylinder,
            )
            .0
        } else {
            ray::cast_in(world, heights, Some(index), origin, dir, max_m, |_| false)
        }
    })
}

/// `{kind, entity?, name?, point, normal, distance_m}` of a hit.
fn describe(
    session: &Session,
    found: &Found,
    origin: [f64; 3],
    dir: [f64; 3],
) -> Map<String, Value> {
    let mut v = Map::new();
    match found.entity {
        Some(id) => {
            let entity = session.current_world().entity(id);
            let name = entity.map_or("", |e| e.name.as_str());
            v.insert("kind".into(), json!("entity"));
            v.insert("entity".into(), json!(id.0));
            v.insert("name".into(), json!(name));
            // A plant hit says its species and the cylinder it was hit as.
            if let Some(plant) = entity.and_then(Entity::plant) {
                v.insert(
                    "plant".into(),
                    json!({
                        "species": plant.species,
                        "cylinder": if crate::plants::trunk(&plant.species).is_some() {
                            "trunk"
                        } else {
                            BOUNDING_CYLINDER
                        },
                    }),
                );
            }
        }
        None => {
            v.insert("kind".into(), json!("terrain"));
        }
    }
    v.insert(
        "point".into(),
        json!(along(origin, dir, found.hit.distance_m)),
    );
    v.insert("normal".into(), json!(found.hit.normal));
    v.insert("distance_m".into(), json!(found.hit.distance_m));
    v
}

fn raycast_spec() -> CommandSpec {
    spec(
        "query.raycast",
        "Raycast",
        &format!(
            "Casts a ray in the current world and reports the nearest hit: the terrain or the \
             shape of an entity (solid or not; a box turned by the entity's rotation, a sphere \
             or a capped cylinder, sized by size times scale). With plants: true a plant is hit \
             too, as an upright cylinder standing on its position: its trunk where the species \
             has one (a tree's or a conifer's stem up to its crown base, a palm's up to its \
             crown), else the cylinder around the whole plant; both sized by the plant's growth \
             and the entity's scale, and the answer's plant says which it was. A ray that \
             starts inside a shape hits it at distance 0. {NOT_HIT}"
        ),
        vec![
            param(
                "debug",
                T::Boolean,
                "Draw the ray and its hit in the query.raycast group.",
            )
            .default(json!(false)),
            param("origin", T::Point3, "Where the ray starts.")
                .required()
                .unit("m"),
            param(
                "direction",
                T::Point3,
                "Which way it goes; any length but zero.",
            )
            .required(),
            param("max_m", T::Number, "How far it reaches, 0.01 to 100000.")
                .unit("m")
                .default(json!(1000)),
            param(
                "plants",
                T::Boolean,
                "Hit plants too: as their trunk where the species has one, else as the \
                 cylinder around the whole plant (cover and lines of sight want it; a ray that \
                 must pass through leaves leaves it out).",
            )
            .default(json!(false)),
        ],
        "{hit: false} or {hit: true, kind: \"terrain\" | \"entity\", entity (id, for an \
         entity), name (for an entity), plant (for a plant): {species, cylinder: \"trunk\" | \
         \"bounding cylinder\"}, point: [x, y, z], normal: [x, y, z], distance_m}",
        json!({"origin": [0, 30, 0], "direction": [0, -1, 0.2]}),
    )
    .query()
}

/// The unit direction from a parameter; an error naming it for a zero or unusable one.
fn direction(p: Params<'_>, name: &str) -> Result<[f64; 3], CommandError> {
    let d = p
        .point3(name)?
        .ok_or_else(|| bad(format!("missing `{name}`")))?;
    normalize(d).ok_or_else(|| {
        bad(format!(
            "`{name}` is {d:?}, which has no direction; give a vector of non-zero length, \
             such as [0, -1, 0] for straight down"
        ))
    })
}

fn raycast(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let origin = p.point3("origin")?.ok_or_else(|| bad("missing `origin`"))?;
    let dir = direction(p, "direction")?;
    let max_m = p.f64("max_m")?.unwrap_or(RAY_DEFAULT_M);
    if !(RAY_MIN_M..=RAY_MAX_M).contains(&max_m) {
        return Err(bad(format!(
            "`max_m` is {max_m}; it must be from {RAY_MIN_M} to {RAY_MAX_M} metres"
        )));
    }
    let plants = p.bool("plants")?.unwrap_or(false);
    let debug = p.bool("debug")?.unwrap_or(false);
    if debug {
        crate::debug_cmds::check_point(origin, "origin")?;
    }
    let found = cast(session, origin, dir, max_m, plants);
    if debug {
        let reach = crate::debug_cmds::check_point(
            along(
                origin,
                dir,
                found.as_ref().map_or(max_m, |hit| hit.hit.distance_m),
            ),
            "origin and max_m",
        )?;
        let ray = Geometry::Line {
            from: origin,
            to: reach,
        };
        let hit = found.as_ref().map(|_| Geometry::Sphere {
            center: reach,
            radius: 0.12,
        });
        crate::debug_cmds::add_query_shapes(
            session,
            "query.raycast",
            [0.0, 0.85, 1.0, 1.0],
            std::iter::once(ray).chain(hit),
        )?;
    }
    let Some(found) = found else {
        return Ok(json!({"hit": false}));
    };
    let mut v = Map::new();
    v.insert("hit".into(), json!(true));
    v.extend(describe(session, &found, origin, dir));
    Ok(Value::Object(v))
}

fn line_of_sight_spec() -> CommandSpec {
    spec(
        "query.line_of_sight",
        "Line of Sight",
        &format!(
            "Whether the straight line between two points is clear: a ray from `from` to `to` \
             with the hit rules of query.raycast (the terrain and every shape, solid or not; \
             with plants: true the plants too, as query.raycast hits them). \
             A hit within 1 mm of `to` does not block, so a point on the ground or on a shape \
             can be seen. A `from` inside a shape is blocked at distance 0. `visibility` is \
             what the leaves of the plants along the line leave of it, 0 to 1, as a \
             character's sight counts them (design/ballistics.md, Perception): 1 with none, \
             exp(-sum of a plant's leaf density times the length inside its crown); a line \
             that starts inside a crown does not count its first metre in it, so a character \
             in a bush sees out. What a character sees is its range times this, farther for a \
             moving target. {NOT_HIT}"
        ),
        vec![
            param("from", T::Point3, "Where the line starts (an eye, say).")
                .required()
                .unit("m"),
            param("to", T::Point3, "Where it ends (the target).")
                .required()
                .unit("m"),
            param(
                "plants",
                T::Boolean,
                "Blocked by plants too, as query.raycast hits them with plants: true.",
            )
            .default(json!(false)),
        ],
        "{clear: bool, distance_m (from `from` to `to`), visibility (0 to 1), blocked_by (when \
         not clear): {kind, entity, name (for an entity), plant (for a plant), point, \
         distance_m}}",
        json!({"from": [0, 3, 0], "to": [8, 3, -10]}),
    )
    .query()
}

fn line_of_sight(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let from = p.point3("from")?.ok_or_else(|| bad("missing `from`"))?;
    let to = p.point3("to")?.ok_or_else(|| bad("missing `to`"))?;
    let plants = p.bool("plants")?.unwrap_or(false);
    // What the leaves leave of the line, as a character's sight counts it: whether it asks
    // for plants to block or not.
    let (sight, visibility) = session.with_index(|index| {
        let (world, heights) = (session.current_world(), session.current_heights());
        let sight = if plants {
            ray::line_of_sight_counted_with_plants(
                world,
                heights,
                Some(index),
                from,
                to,
                &plant_cylinder,
            )
            .0
        } else {
            ray::line_of_sight_in(world, heights, Some(index), from, to, |_| false)
        };
        (
            sight,
            vegetation::visibility(world, Some(index), &session.plant_species(), from, to),
        )
    });
    let sight = sight.ok_or_else(|| {
        bad(format!(
            "`from` {from:?} and `to` {to:?} are too far apart to measure"
        ))
    })?;
    let Some(found) = sight.blocked_by else {
        return Ok(json!({
            "clear": true,
            "distance_m": sight.distance_m,
            "visibility": visibility,
        }));
    };
    let mut b = describe(session, &found, from, sight.direction);
    b.remove("normal");
    Ok(json!({
        "clear": false,
        "distance_m": sight.distance_m,
        "visibility": visibility,
        "blocked_by": Value::Object(b),
    }))
}
