//! World-wide settings: `world.set`, `terrain.set`, `terrain.clear`, `environment.set`.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use gamecraft_world::{Environment, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: world_set_spec,
        handler: Handler::World(world_set),
    },
    Registration {
        spec: terrain_set_spec,
        handler: Handler::World(terrain_set),
    },
    Registration {
        spec: terrain_clear_spec,
        handler: Handler::World(terrain_clear),
    },
    Registration {
        spec: environment_set_spec,
        handler: Handler::World(environment_set),
    },
];

fn world_set_spec() -> CommandSpec {
    spec(
        "world.set",
        "World Settings",
        "Renames the world or changes its seed; only the fields given change. Generators derive \
         their random streams from the seed.",
        vec![
            param(
                "name",
                T::String,
                "The world's name, at most 200 characters.",
            ),
            param("seed", T::Integer, "The world seed, 0 to 2^64 - 1."),
        ],
        "null",
        json!({"name": "Green valley", "seed": 42}),
    )
}

fn world_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    if let Some(name) = p.str("name")? {
        edit.world.name = name.to_string();
    }
    if let Some(seed) = p.u64("seed")? {
        edit.world.seed = seed;
    }
    probe(|w| w.name = edit.world.name.clone())?;
    Ok(Value::Null)
}

/// Validates the part of a world that `set` writes, on an otherwise empty world (cheap: no
/// entities), and refuses a problem as bad parameters.
fn probe(set: impl FnOnce(&mut World)) -> Result<(), CommandError> {
    let mut w = World::new("", 0);
    set(&mut w);
    w.validate().map_err(|e| bad(e.to_string()))
}

const NOISE_ONLY: [&str; 5] = ["seed", "relief_m", "feature_m", "octaves", "roughness"];
const FLAT_ONLY: [&str; 1] = ["height_m"];
const GRID_ONLY: [&str; 3] = ["cols", "rows", "heights"];
/// A heightmap's parameters; `cols` and `rows` it shares with the grid. Its samples are handed
/// over by the host, never parameters.
const HEIGHTMAP_ONLY: [&str; 3] = ["cols", "rows", "content"];

fn terrain_set_spec() -> CommandSpec {
    spec(
        "terrain.set",
        "Set Terrain",
        "Replaces the terrain with a square centred on the origin: flat, rolling land from \
         seeded noise, real ground as a control grid of cols x rows height nodes reduced from \
         elevation data, or real ground at full resolution as a heightmap (its samples are too \
         many for the command: the host hands them over, as terrain.import does; until then \
         the ground cannot be built and commands that need it say so). Its painted layers, \
         paint rules and sculpt edits (in world coordinates) stay; terrain.clear drops them. \
         Entities are not moved (entity.snap_to_ground puts them on the new ground). \
         Parameters of the other kind are refused.",
        vec![
            param("kind", T::String, "Where the heights come from.")
                .allowed(&["flat", "noise", "grid", "heightmap"])
                .default(json!("noise")),
            param(
                "size_m",
                T::Number,
                "Side of the square, 8 to 16384; a whole multiple of cell_m.",
            )
            .unit("m")
            .default(json!(256)),
            param(
                "cell_m",
                T::Number,
                "Distance between height samples, 0.25 to 64; at most 2049 samples per side.",
            )
            .unit("m")
            .default(json!(2)),
            param("height_m", T::Number, "flat: the height of the ground.")
                .unit("m")
                .default(json!(0)),
            param(
                "seed",
                T::Integer,
                "noise: the seed of the noise; the world's seed when left out.",
            ),
            param(
                "relief_m",
                T::Number,
                "noise: peak-to-trough height, 0 to 5000.",
            )
            .unit("m")
            .default(json!(40)),
            param(
                "feature_m",
                T::Number,
                "noise: size of the largest hills, 1 to 100000.",
            )
            .unit("m")
            .default(json!(200)),
            param("octaves", T::Integer, "noise: layers of detail, 1 to 10.").default(json!(5)),
            param(
                "roughness",
                T::Number,
                "noise: amplitude ratio between layers, 0 (smooth) to 1 (rough).",
            )
            .default(json!(0.5)),
            param(
                "cols",
                T::Integer,
                "grid: nodes along x, 2 to 513; the grid spans the whole square.",
            ),
            param(
                "rows",
                T::Integer,
                "grid: nodes along z, 2 to 513; heightmap: samples along \
             z, 2 to 2049.",
            ),
            param(
                "content",
                T::String,
                "heightmap: the hash of its samples, sixteen lowercase hexadecimal digits, as \
                 terrain.import writes it.",
            ),
            param(
                "heights",
                T::Array,
                "grid: every node's height in metres, row-major (index row * cols + col), \
                 exactly cols * rows finite numbers.",
            )
            .unit("m"),
            param(
                "material",
                T::String,
                "What the ground is made of where a projectile meets it: the name of a \
                 material of the world's `materials` (design/ballistics.md). The ground stops \
                 every round, and bounces one off at a grazing angle when the material says so. \
                 Left out: what it was; null: none.",
            ),
        ],
        "{cols, rows, min_height_m, max_height_m, material}",
        json!({"kind": "noise", "size_m": 128, "cell_m": 2, "relief_m": 20, "seed": 3}),
    )
}

/// The `heights` parameter: an array of finite numbers. The count against `cols` x `rows` is
/// checked by the world's validation, which names the parameter.
fn grid_heights(p: &Params<'_>) -> Result<Vec<f64>, CommandError> {
    let Some(v) = p.value("heights") else {
        return Err(bad("`heights` is required for kind \"grid\""));
    };
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`heights` must be an array of numbers, got {}",
            kind_of(v)
        ))
    })?;
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            item.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                bad(format!(
                    "`heights` must be an array of finite numbers; heights[{i}] is {}",
                    kind_of(item)
                ))
            })
        })
        .collect()
}

fn terrain_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let kind = p.str("kind")?.unwrap_or("noise");
    // Every kind names its own parameters; the parameters of the other kinds are refused.
    const KINDS: [(&str, &[&str]); 4] = [
        ("flat", &FLAT_ONLY),
        ("noise", &NOISE_ONLY),
        ("grid", &GRID_ONLY),
        ("heightmap", &HEIGHTMAP_ONLY),
    ];
    if !KINDS.iter().any(|(k, _)| *k == kind) {
        return Err(bad(format!(
            "`kind` must be one of flat, noise, grid, heightmap, not {kind:?}"
        )));
    }
    let own = KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or(&[][..], |(_, own)| *own);
    for (other, foreign) in KINDS {
        if other == kind {
            continue;
        }
        // A parameter two kinds share (`cols`, `rows`) is no foreigner.
        if let Some(name) = foreign.iter().find(|n| p.has(n) && !own.contains(n)) {
            return Err(bad(format!(
                "`{name}` belongs to kind \"{other}\", not to kind \"{kind}\"; leave it out or \
                 set kind \"{other}\""
            )));
        }
    }
    let source = match kind {
        "flat" => TerrainSource::Flat {
            height_m: p.f64("height_m")?.unwrap_or(0.0),
        },
        "heightmap" => {
            // The samples are handed over by the host after this (the host's terrain.import
            // does both); the field is built then.
            let (cols, rows, content) = match (
                p.u32("cols")?,
                p.u32("rows")?,
                p.str("content")?.map(str::to_string),
            ) {
                (Some(cols), Some(rows), Some(content)) => (cols, rows, content),
                _ => {
                    return Err(bad(
                        "kind \"heightmap\" needs `cols`, `rows` and `content` (the hash of \
                         its samples, as terrain.import writes it)",
                    ));
                }
            };
            let kept = edit.world.terrain.take().unwrap_or_default();
            let terrain = Terrain {
                size_m: p.f64("size_m")?.unwrap_or(kept.size_m),
                cell_m: p.f64("cell_m")?.unwrap_or(kept.cell_m),
                source: TerrainSource::Heightmap {
                    cols,
                    rows,
                    content,
                    tiles: gamecraft_world::Heightmap::new(),
                },
                layers: kept.layers,
                paint_rules: kept.paint_rules,
                edits: kept.edits,
                material: kept.material,
            };
            terrain.validate().map_err(|e| bad(e.to_string()))?;
            edit.world.terrain = Some(terrain);
            return Ok(json!({"cols": cols, "rows": rows, "samples": "handed over by the host"}));
        }
        "grid" => TerrainSource::Grid {
            cols: p
                .u32("cols")?
                .ok_or_else(|| bad("`cols` is required for kind \"grid\""))?,
            rows: p
                .u32("rows")?
                .ok_or_else(|| bad("`rows` is required for kind \"grid\""))?,
            heights: grid_heights(&p)?.into(),
        },
        _ => TerrainSource::Noise {
            seed: p.u64("seed")?.unwrap_or(edit.world.seed),
            relief_m: p.f64("relief_m")?.unwrap_or(40.0),
            feature_m: p.f64("feature_m")?.unwrap_or(200.0),
            octaves: p.u32("octaves")?.unwrap_or(5),
            roughness: p.f64("roughness")?.unwrap_or(0.5),
        },
    };
    // The layers, rules and edits are in world coordinates: they stay, and so does what the
    // ground is made of unless the command names another material or clears it.
    let kept = edit.world.terrain.take().unwrap_or_default();
    let material = if p.is_null("material") {
        None
    } else {
        p.str("material")?.map(str::to_owned).or(kept.material)
    };
    let terrain = Terrain {
        size_m: p.f64("size_m")?.unwrap_or(256.0),
        cell_m: p.f64("cell_m")?.unwrap_or(2.0),
        source,
        layers: kept.layers,
        paint_rules: kept.paint_rules,
        edits: kept.edits,
        material: material.clone(),
    };
    terrain.validate().map_err(|e| bad(e.to_string()))?;
    edit.world.terrain = Some(terrain);
    // Built here for the answer, roads that flatten it included; the session takes it over.
    let ground = edit
        .world
        .build_ground()
        .map_err(failed)?
        .ok_or_else(|| failed("the world has no terrain after terrain.set (a bug)"))?;
    let (lo, hi) = ground.field.height_range();
    let mut result = serde_json::Map::new();
    result.insert("cols".into(), json!(ground.field.cols()));
    result.insert("rows".into(), json!(ground.field.rows()));
    result.insert("min_height_m".into(), json!(f64::from(lo)));
    result.insert("max_height_m".into(), json!(f64::from(hi)));
    if let Some(material) = material {
        result.insert("material".into(), json!(material));
    }
    let result = Value::Object(result);
    edit.built = Some(ground);
    Ok(result)
}

fn terrain_clear_spec() -> CommandSpec {
    spec(
        "terrain.clear",
        "Clear Terrain",
        "Removes the terrain with its layers, paint rules and edits: the world has no ground. \
         Entities stay where they are.",
        vec![],
        "null",
        json!({}),
    )
}

fn terrain_clear(edit: &mut Edit<'_>, _p: Params<'_>) -> Result<Value, CommandError> {
    edit.world.terrain = None;
    Ok(Value::Null)
}

fn environment_set_spec() -> CommandSpec {
    spec(
        "environment.set",
        "Set Environment",
        "Sets the time, the place on Earth, the weather and the exposure of the picture; only \
         the fields given change. The date, time and latitude give the sun.",
        vec![
            param(
                "time_of_day_h",
                T::Number,
                "Local solar time, at least 0 and below 24; 12 is the sun's highest point.",
            )
            .unit("h"),
            param("day_of_year", T::Integer, "Day of the year, 1 to 366."),
            param(
                "latitude_deg",
                T::Number,
                "Latitude, -90 (south pole) to 90 (north pole).",
            )
            .unit("deg"),
            param(
                "wind_direction_deg",
                T::Number,
                "Compass direction the wind comes from, clockwise from north (90: from the east).",
            )
            .unit("deg"),
            param("wind_speed_mps", T::Number, "Wind speed, 0 to 100.").unit("m/s"),
            param(
                "cloud_cover",
                T::Number,
                "Fraction of the sky covered by cloud, 0 to 1.",
            ),
            param("mist", T::Number, "Mist density, 0 to 1."),
            param("rain", T::Number, "Rain intensity, 0 to 1."),
            param(
                "temperature_c",
                T::Number,
                "Air temperature at world y = 0, -90 to 60; with sea_level_m it sets the air \
                 density projectiles fly through.",
            )
            .unit("degC"),
            param(
                "sea_level_m",
                T::Number,
                "Height of world y = 0 above sea level, -500 to 11000.",
            )
            .unit("m"),
            param(
                "exposure",
                T::Number,
                "Exposure compensation of the window and of every picture, in stops on top of \
                 the automatic exposure (which follows the sun: day, dusk and night stay \
                 readable), -8 to 8: +1 is one stop brighter, -1 one stop darker, so what is \
                 dark in the sun stays dark. 0: the automatic exposure alone. A picture may take \
                 an exposure of its own (view.render).",
            )
            .unit("EV"),
        ],
        "{environment: {time_of_day_h, day_of_year, latitude_deg, wind_direction_deg, \
         wind_speed_mps, cloud_cover, mist, rain, temperature_c, sea_level_m, exposure}, sun: \
         {azimuth_deg, elevation_deg}}",
        json!({"time_of_day_h": 18.5, "cloud_cover": 0.6, "rain": 0.2, "exposure": 0.5}),
    )
}

/// The environment as JSON, every field shown (a file leaves out the defaults that are not
/// written: the air's and the exposure's).
pub(crate) fn environment_json(env: &Environment) -> Result<Value, CommandError> {
    let mut v = serde_json::to_value(env).map_err(failed)?;
    if let Value::Object(m) = &mut v {
        m.insert("temperature_c".into(), json!(env.temperature_c));
        m.insert("sea_level_m".into(), json!(env.sea_level_m));
        m.insert("exposure".into(), json!(env.exposure));
    }
    Ok(v)
}

fn environment_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let mut env: Environment = edit.world.environment.clone();
    let fields: [(&str, &mut f64); 10] = [
        ("time_of_day_h", &mut env.time_of_day_h),
        ("latitude_deg", &mut env.latitude_deg),
        ("wind_direction_deg", &mut env.wind_direction_deg),
        ("wind_speed_mps", &mut env.wind_speed_mps),
        ("cloud_cover", &mut env.cloud_cover),
        ("mist", &mut env.mist),
        ("rain", &mut env.rain),
        ("temperature_c", &mut env.temperature_c),
        ("sea_level_m", &mut env.sea_level_m),
        ("exposure", &mut env.exposure),
    ];
    for (name, slot) in fields {
        if let Some(v) = p.f64(name)? {
            *slot = v;
        }
    }
    if let Some(day) = p.u32("day_of_year")? {
        env.day_of_year = day;
    }
    probe(|w| w.environment = env.clone())?;
    let sun = env.sun();
    let environment = environment_json(&env)?;
    edit.world.environment = env;
    Ok(json!({
        "environment": environment,
        "sun": {"azimuth_deg": sun.azimuth_deg, "elevation_deg": sun.elevation_deg},
    }))
}
