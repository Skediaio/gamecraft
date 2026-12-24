//! Spatial queries: `query.ground_height`, `query.ground`, `query.raycast` and
//! `query.line_of_sight`.
//!
//! A ray hits the terrain (the triangle surface of [`gamecraft_world::HeightField`]) and the
//! `shape` component of every entity, solid or not: a box turned as its entity is (by its
//! yaw, and by its pitch and roll when it is tilted), a sphere or a capped cylinder, sized by
//! `size * scale` and standing on the entity's position. With `plants: true` a plant is hit too, as an upright cylinder
//! ([`plant_cylinder`]): its trunk where its species has one, else the cylinder around the whole
//! plant. While a simulation runs, a rigid body is hit through the physics, at the pose of
//! the tick (`kind: "body"`), and a character as its capsule (`kind: "character"`). With
//! `layers`, only what is on those collision layers is hit (`physics.set`,
//! [`gamecraft_world::Collision`]). A ray that starts inside a shape hits it at distance 0.
//! The ray maths is [`gamecraft_sim::ray`], the very code the simulation uses for projectiles
//! and perception (which never hit plants: a line of sight says beside `clear` how much the
//! leaves along it leave visible, [`gamecraft_sim::vegetation`], as a character's sight counts
//! it).
//!
//! `query.ground` is `query.ground_height` for many points at once, for the generator of a
//! large map that needs the ground under a thousand piers: one call, however many points.
//! Both also say whether a point is under water (a `water` component: an area or a river) and
//! how deep: the surface there is water, else ground. A river's level and flow at the point
//! are those of the nearest piece of its course, read where every reader of water reads them
//! ([`surface_at`]).

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_math::{Portable, rad_to_deg};
use gamecraft_sim::physics::Groups;
use gamecraft_sim::ray::{self, Found, PlantCylinder, along, normalize};
use gamecraft_sim::vegetation;
use gamecraft_world::debug_draw::Geometry;
use gamecraft_world::{
    Entity, EntityId, LayerTable, MAX_COLLIDES_WITH, WaterArea, depth_at, surface_at, water_areas,
};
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

const NOT_HIT: &str = "While a simulation runs, rigid bodies are hit at the pose of the tick and \
characters as their capsules; while none runs, characters are not hit.";
/// What the answer says of a plant hit as the cylinder around its whole size.
const BOUNDING_CYLINDER: &str = "bounding cylinder";

/// The collision layers a query asks for: the layers of the current world by bit, and the
/// groups of its `layers` parameter (`everywhere`: every layer, when left out). An error for
/// a list that is empty or too long, or that names a layer the world does not have (the
/// sentence says which there are).
pub(crate) fn layers_of(
    session: &Session,
    p: &Params<'_>,
) -> Result<(LayerTable, Groups), CommandError> {
    let layers: LayerTable = match session.live() {
        Some(sim) => sim.layers().clone(),
        None => LayerTable::of(session.current_world()),
    };
    let Some(value) = p.value("layers") else {
        return Ok((layers, Groups::EVERYWHERE));
    };
    let Some(list) = value.as_array() else {
        return Err(bad(format!(
            "`layers` must be a list of layer names such as [\"props\", \"fx\"]; got {}",
            crate::spec::kind_of(value)
        )));
    };
    if list.len() > MAX_COLLIDES_WITH {
        return Err(bad(format!(
            "`layers` holds {} names; give at most {MAX_COLLIDES_WITH}",
            list.len()
        )));
    }
    let mut names: Vec<String> = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let Some(name) = item.as_str() else {
            return Err(bad(format!(
                "`layers[{i}]` must be a layer name such as \"props\"; got {}",
                crate::spec::kind_of(item)
            )));
        };
        names.push(name.to_owned());
    }
    let groups =
        gamecraft_sim::query_groups(&layers, Some(&names)).map_err(|e| bad(e.to_string()))?;
    Ok((layers, groups))
}

/// Whether `entity` is on a layer the query `layers` asks for, read of its `collision`
/// component: a query meets a collider that is on a layer it names, whatever the collider
/// lets through.
fn asked(layers: &(LayerTable, Groups), entity: &Entity) -> bool {
    let on = layers.0.masks(entity.collision()).on;
    gamecraft_sim::on_layers(layers.1, Groups { on, with: u32::MAX })
}

fn ground_height_spec() -> CommandSpec {
    spec(
        "query.ground_height",
        "Ground Height",
        "The terrain's height, surface normal and slope at a point of the ground plane of the \
         current world, and whether the point is under water (a `water` component, an area or \
         a river: the surface there is \"water\", `water_depth_m` how deep the ground is under \
         it and `water_flow_mps` how that water moves there (of a river: along its course, \
         fastest in mid-stream), else the surface is \"ground\" and all three are null). A rut \
         the wheels of the run left in soft \
         ground (`design/vehicle-dynamics.md`, *Step 4*) is taken off the height, and \
         `rut_depth_m` says how deep: 0 where none is. `runoff_depth_m` is how deep water \
         stands on the ground there and `runoff_wetness` how soaked the ground under it is, \
         of the water that runs over the terrain (`design/run-water.md`; 0 and 0 where none \
         does). `material` is what the ground is made \
         of there: the name of the terrain layer's `made_of` where one is painted, else the \
         terrain's `material`; null where neither names one. Terrain only (shapes are not \
         ground); null outside the terrain or without one.",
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
         number | null, water_flow_mps: [x, z] | null, rut_depth_m: number | null, \
         runoff_depth_m: number | null, runoff_wetness: number | null, material: string | null}",
        json!({"x": 8, "z": -10}),
    )
    .query()
}

/// The ground at `x`, `z` of `field`, with the water of `areas` over it and a rut `rut_m`
/// deep taken off it: the answer of `query.ground_height` for one point (nulls without
/// ground).
fn ground_point(
    world: &gamecraft_world::World,
    field: Option<&gamecraft_world::HeightField>,
    areas: &[WaterArea],
    x: f64,
    z: f64,
    rut_m: f64,
    runoff: (f64, f64),
) -> Value {
    let height = field.and_then(|f| f.height_at(x, z)).map(|h| h - rut_m);
    let normal = field.and_then(|f| f.normal_at(x, z));
    let slope = normal.map(|[nx, ny, nz]| rad_to_deg((nx * nx + nz * nz).sqrt().patan2(ny)));
    // Under water when a water area covers the point and its surface is above the ground.
    let wet = height.and_then(|h| depth_at(areas, x, z, h));
    let surface = wet.and_then(|_| surface_at(areas, x, z));
    // The height of the surface there (of a river: at the point of its course) and how the
    // water there moves, [x, z] metres per second: [0, 0] where it is still.
    let level = surface.map(|s| s.level);
    let flow = surface.map(|s| s.flow);
    json!({
        "x": x,
        "z": z,
        "height_m": height,
        "normal": normal,
        "slope_deg": slope,
        "surface": height.map_or(Value::Null, |_| if wet.is_some() { json!("water") } else { json!("ground") }),
        "water_level_m": level,
        "water_depth_m": wet,
        "water_flow_mps": flow,
        "rut_depth_m": height.map(|_| rut_m),
        // The water on the ground there (`design/run-water.md`): how deep it stands and how
        // soaked the ground under it is.
        "runoff_depth_m": height.map(|_| runoff.0),
        "runoff_wetness": height.map(|_| runoff.1),
        // What the ground is made of there: the painted layer's material, else the terrain's.
        "material": height.map_or(Value::Null, |_| {
            field.and_then(|f| world.ground_material_at(f, x, z))
                .map_or(Value::Null, |m| json!(m))
        }),
    })
}

fn ground_height(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let x = p.f64("x")?.ok_or_else(|| bad("missing `x`"))?;
    let z = p.f64("z")?.ok_or_else(|| bad("missing `z`"))?;
    let areas = water_areas(session.current_world());
    let rut = session.current_rut_depth(x, z);
    Ok(ground_point(
        session.current_world(),
        session.current_heights(),
        &areas,
        x,
        z,
        rut,
        session.current_runoff(x, z),
    ))
}

fn ground_spec() -> CommandSpec {
    spec(
        "query.ground",
        "Ground at Points",
        "The terrain's height, surface normal and slope at many points of the ground plane \
         of the current world, in one call, and for each whether it is under water, a rut \
         taken off the height as `query.ground_height` does: \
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
         water_depth_m: number | null, water_flow_mps: [x, z] | null, rut_depth_m: number | \
         null, runoff_depth_m: number | null, runoff_wetness: number | null}, ...]}: one per \
         point \
         given, in order",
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
        points.push(ground_point(
            session.current_world(),
            field,
            &areas,
            xz[0],
            xz[1],
            session.current_rut_depth(xz[0], xz[1]),
            session.current_runoff(xz[0], xz[1]),
        ));
    }
    Ok(json!({ "points": points }))
}

/// The upright cylinder a plant entity is hit as with `plants: true`: its trunk where its
/// species has one ([`crate::plants::trunk`]), else the cylinder around the whole plant (as
/// wide as its mature width and as tall as its mature height); the plant's growth and the
/// entity's scale applied as the renderer sizes it. `None` for an entity without a plant, for
/// a felled one (what stands is its stump, a `shape` the ray meets as any solid) or for a
/// species the library does not know: not hit.
fn plant_cylinder(e: &Entity) -> Option<PlantCylinder> {
    let plant = e.standing_plant()?;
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
/// With `plants`, a plant is hit as [`plant_cylinder`] says. The ray is cast in the world as
/// its queries read it ([`Session::with_query_world`]): while nothing plays, a door that
/// stands open is met where its panel stands, as a running world meets it. The entities
/// `skip` names are passed through.
fn cast_skipping(
    session: &Session,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    plants: bool,
    skip: &dyn Fn(EntityId) -> bool,
) -> Option<Found> {
    session.with_query_world(|world, index| {
        let heights = session.current_heights();
        if plants {
            // No plant is skipped: a plant has no collision layers beyond the default.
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
            ray::cast_in(world, heights, Some(index), origin, dir, max_m, |id| {
                skip(id)
            })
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
            // The mount whose collider was met, when the ray met one of the model's
            // attachments and not the entity's own shape.
            if let Some(path) = &found.attachment {
                v.insert("attachment".into(), json!(path));
            }
            // Whether it blocks: a solid shape or a model's collider (a body is one while it
            // is a body).
            v.insert(
                "solid".into(),
                json!(entity.is_some_and(|e| gamecraft_sim::is_solid(session.current_world(), e))),
            );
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
            "Casts a ray in the current world and reports the nearest hit: the terrain, the \
             shape of an entity (solid or not; a box turned by the entity's rotation, a sphere, \
             a capped cylinder, or the walls, roof and floor of an upright prism, sized by size \
             and outline times scale; a ray that leaves a prism's courtyard meets the far wall \
             of the hole it is in; `solid` says whether it blocks), a \
             rigid body at the pose of the tick (kind body, through the physics, while a \
             simulation runs) or a character's capsule (kind character, while a simulation \
             runs). A door that stands open (door.open) is met where its panel stands, in a \
             document as in a running world. With plants: true a plant is hit too, as an upright \
             cylinder standing on its \
             position: its trunk where the species has one (a tree's or a conifer's stem up to \
             its crown base, a palm's up to its crown), else the cylinder around the whole \
             plant; both sized by the plant's growth and the entity's scale, and the answer's \
             plant says which it was. With leaves: true the answer also lists the leaves along \
             the way: every crown the ray passes through up to its hit (or max_m), in id \
             order, with where it enters, the length inside it, the leaf density it was taken \
             at (the plant's own or its species', thinned when it is out of leaf: \
             environment.set, leaf_fraction) and the visibility left after each; visibility \
             is what is left at the end, the number query.line_of_sight gives over the same \
             way (design/ballistics.md, Cover in vegetation). With layers, only what is on \
             those collision layers is hit (physics.set names them; an entity is on a layer by \
             its collision component, else on default). The collider an attachment of an \
             entity's model declares (attachment.add, collider) is hit as part of the entity, \
             and the answer names the attachment (attachment, its path). A ray that starts \
             inside a shape hits it at distance 0. {NOT_HIT}"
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
            param(
                "leaves",
                T::Boolean,
                "List the leaves along the way too (query.line_of_sight's visibility, crown \
                 by crown): each crown the ray passes through up to its hit or max_m, with \
                 where it enters and how long it is inside, the leaf density it was taken at \
                 and the visibility left after it. A ray that starts inside a crown enters it \
                 at 0 and does not count its first metre in it.",
            )
            .default(json!(false)),
            param(
                "layers",
                T::Array,
                "The collision layers to look at, by name: only what is on one of them is hit. \
                 Left out: every layer.",
            ),
        ],
        "{hit: false} or {hit: true, kind: \"terrain\" | \"entity\" | \"body\" | \"character\", \
         entity (id, for anything but the terrain), name, solid (whether it blocks: an \
         entity's or a body's shape does, a character does not), plant (for a plant): {species, \
         cylinder: \"trunk\" | \"bounding cylinder\"}, attachment (when the ray met the \
         collider of one of the entity's attachments, attachment.add collider): [socket, ...], \
         point: [x, y, z], normal: [x, y, z], distance_m}; with leaves: true also \
         leaves: [{entity, name, species, enter_m, length_m, leaf_density_per_m, visibility}] \
         (in id order) and visibility (0 to 1, what is left at the end)}",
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

/// What a ray met first: something of the document ([`Found`]) or a body or a character the
/// physics holds ([`gamecraft_sim::QueryHit`]).
enum Nearest {
    Document(Found),
    Moving(gamecraft_sim::QueryHit),
}

impl Nearest {
    fn distance_m(&self) -> f64 {
        match self {
            Nearest::Document(found) => found.hit.distance_m,
            Nearest::Moving(hit) => hit.at,
        }
    }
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
    let leaves = p.bool("leaves")?.unwrap_or(false);
    let debug = p.bool("debug")?.unwrap_or(false);
    let layers = layers_of(session, &p)?;
    if debug {
        crate::debug_cmds::check_point(origin, "origin")?;
    }
    // The document's hits: the terrain, the roads and the shapes. What is not on the layers
    // asked for is passed through, and so is a rigid body while a simulation runs: the
    // physics answers for it, at the pose of the tick.
    let skip = |id: EntityId| {
        session.current_world().entity(id).is_some_and(|entity| {
            !asked(&layers, entity) || session.live().is_some_and(|sim| sim.is_body(id))
        })
    };
    let document = cast_skipping(session, origin, dir, max_m, plants, &skip);
    let moving = session
        .live()
        .and_then(|sim| sim.raycast_moving(origin, dir, max_m, layers.1));
    let nearest = match (document, moving) {
        (Some(found), Some(hit)) => {
            if hit.at <= found.hit.distance_m + 1.0e-9 {
                Some(Nearest::Moving(hit))
            } else {
                Some(Nearest::Document(found))
            }
        }
        (Some(found), None) => Some(Nearest::Document(found)),
        (None, Some(hit)) => Some(Nearest::Moving(hit)),
        (None, None) => None,
    };
    if debug {
        let reach = crate::debug_cmds::check_point(
            along(
                origin,
                dir,
                nearest.as_ref().map_or(max_m, Nearest::distance_m),
            ),
            "origin and max_m",
        )?;
        let ray = Geometry::Line {
            from: origin,
            to: reach,
        };
        let hit = nearest.as_ref().map(|_| Geometry::Sphere {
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
    // The leaves along the way up to the hit, when asked: each crown with the visibility left
    // after it, and what is left at the end, as query.line_of_sight counts the same way.
    let extra = if leaves {
        let table = session.plant_species();
        let reach = nearest.as_ref().map_or(max_m, Nearest::distance_m);
        let (crowns, visibility) = session.with_query_world(|world, index| {
            (
                vegetation::leaves_along(world, Some(index), &table, origin, dir, reach),
                vegetation::visibility_along(world, Some(index), &table, origin, dir, reach),
            )
        });
        let world = session.current_world();
        let mut depth_so_far = 0.0;
        let list: Vec<Value> = crowns
            .iter()
            .map(|leaf| {
                let entity = world.entity(leaf.entity);
                let name = entity.map_or("", |e| e.name.as_str()).to_owned();
                let species = entity
                    .and_then(Entity::plant)
                    .map_or("", |p| p.species.as_str())
                    .to_owned();
                depth_so_far += leaf.depth;
                json!({
                    "entity": leaf.entity.0,
                    "name": name,
                    "species": species,
                    "enter_m": leaf.enter_m,
                    "length_m": leaf.length_m,
                    "leaf_density_per_m": leaf.density_per_m,
                    "visibility": (-depth_so_far).pexp(),
                })
            })
            .collect();
        let mut extra = Map::new();
        extra.insert("leaves".into(), Value::Array(list));
        extra.insert("visibility".into(), json!(visibility));
        extra
    } else {
        Map::new()
    };
    let Some(nearest) = nearest else {
        let mut v = Map::new();
        v.insert("hit".into(), json!(false));
        v.extend(extra);
        return Ok(Value::Object(v));
    };
    let mut v = Map::new();
    v.insert("hit".into(), json!(true));
    match &nearest {
        Nearest::Document(found) => v.extend(describe(session, found, origin, dir)),
        Nearest::Moving(hit) => {
            // The physics' own hit: a body at the pose of the tick, or a character's capsule.
            let entity = hit
                .met
                .entity()
                .and_then(|id| session.current_world().entity(id));
            v.insert("kind".into(), json!(hit.met.name()));
            v.insert(
                "entity".into(),
                json!(hit.met.entity().map_or(0, |id| id.0)),
            );
            v.insert("name".into(), json!(entity.map_or("", |e| e.name.as_str())));
            if let Some(path) = &hit.attachment {
                v.insert("attachment".into(), json!(path));
            }
            // A body blocks like a solid; a character does not (walkers pass each other).
            v.insert(
                "solid".into(),
                json!(!matches!(hit.met, gamecraft_sim::Met::Character(_))),
            );
            v.insert("point".into(), json!(hit.point));
            v.insert("normal".into(), json!(hit.normal));
            v.insert("distance_m".into(), json!(hit.at));
            if hit.inside {
                v.insert("inside".into(), json!(true));
            }
        }
    }
    v.extend(extra);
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
             what the leaves of the plants along the line and the water under its surface \
             leave of it, 0 to 1, as a character's sight counts them (design/ballistics.md, \
             Perception; design/water.md, Sight under water): 1 with none, \
             exp(-sum of a plant's leaf density times the length inside its crown), the \
             plant's own density where it has one (the plant component's leaf_density_per_m), \
             thinned when its crown is out of leaf (environment.set, leaf_fraction); a line \
             that starts inside a crown does not count its first metre in it, so a character \
             in a bush sees out. Water counts the same way: under_water_m is how many metres \
             of the line lie under the surface of a water, from either side of the surface, \
             and each of them takes 1 / visibility_m of the range from the line (the water \
             component's visibility_m, 10 by default: a clear pond); water names each water \
             the line is under, with its metres and its visibility. Nothing is seen through \
             visibility_m metres of a water. What a character sees is its range times this, \
             farther for a moving target. {NOT_HIT}"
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
        "{clear: bool, distance_m (from `from` to `to`), visibility (0 to 1: the leaves and \
         the water), under_water_m, water: [{entity, name, length_m, visibility_m}] (each \
         water the line is under, in the order of the way), blocked_by (when not clear): \
         {kind, entity, name (for an entity), plant (for a plant), point, distance_m}}",
        json!({"from": [0, 3, 0], "to": [8, 3, -10]}),
    )
    .query()
}

fn line_of_sight(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let from = p.point3("from")?.ok_or_else(|| bad("missing `from`"))?;
    let to = p.point3("to")?.ok_or_else(|| bad("missing `to`"))?;
    let plants = p.bool("plants")?.unwrap_or(false);
    // What the leaves and the water leave of the line, as a character's sight counts them:
    // whether it asks for plants to block or not.
    // Asked in the world as its queries read it ([`Session::with_query_world`]): while
    // nothing plays, a door that stands open is met where its panel stands.
    let (sight, visibility, under, stretches) = session.with_query_world(|world, index| {
        let heights = session.current_heights();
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
        let leaves = vegetation::visibility(world, Some(index), &session.plant_species(), from, to);
        let (under, stretches) = gamecraft_world::under_water_through(
            &gamecraft_world::water_areas(world),
            from,
            to,
            heights,
        );
        (
            sight,
            leaves * gamecraft_world::sight_share(under.murk),
            under,
            stretches,
        )
    });
    let sight = sight.ok_or_else(|| {
        bad(format!(
            "`from` {from:?} and `to` {to:?} are too far apart to measure"
        ))
    })?;
    let water: Vec<Value> = stretches
        .iter()
        .map(|stretch| {
            json!({
                "entity": stretch.entity.0,
                "name": session
                    .current_world()
                    .entity(stretch.entity)
                    .map_or_else(String::new, |e| e.name.clone()),
                "length_m": stretch.length_m,
                "visibility_m": stretch.visibility_m,
            })
        })
        .collect();
    let mut out = Map::new();
    out.insert("clear".into(), json!(sight.blocked_by.is_none()));
    out.insert("distance_m".into(), json!(sight.distance_m));
    out.insert("visibility".into(), json!(visibility));
    out.insert("under_water_m".into(), json!(under.length_m));
    out.insert("water".into(), Value::Array(water));
    if let Some(found) = sight.blocked_by {
        let mut b = describe(session, &found, from, sight.direction);
        b.remove("normal");
        out.insert("blocked_by".into(), Value::Object(b));
    }
    Ok(Value::Object(out))
}
