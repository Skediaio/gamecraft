//! World-wide settings: `world.set`, `terrain.set`, `terrain.clear`, `environment.set`.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use gamecraft_world::{Date, Environment, MoonPosition, Terrain, TerrainSource, World};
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

/// Validates the part of a world that a setting writes, on an otherwise empty world (cheap:
/// no entities), and refuses a problem as bad parameters.
pub(crate) fn probe(set: impl FnOnce(&mut World)) -> Result<(), CommandError> {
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
        "Sets the time, the date and the place on Earth, the weather, how wet the ground is \
         and the exposure of the picture; only the fields given change. The date, the time, \
         the latitude and the longitude give the sun, the moon and the stars; a world with a \
         date has a clock that runs while it plays (design/clock.md: `clock.set` moves it \
         while playing). The rain is followed by the wetness of the ground over time, which \
         a tyre's grip reads (design/vehicle-dynamics.md, Step 2).",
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
            param(
                "rain",
                T::Number,
                "Rain intensity, 0 to 1. While the world plays a change of it is followed by \
                 the wetness of the ground over time (`wetness`), so the road stays slippery \
                 for a while after a shower; given before the first tick, it is the weather \
                 the world starts in and the ground is as wet as it rains. Works on a running \
                 world too.",
            ),
            param(
                "wetness",
                T::Number,
                "How wet the ground is, 0 (dry) to 1 (soaked): what a tyre's grip reads, so a \
                 road stays slippery after a shower (the same 0.7 of its grip under full \
                 rain). While the world plays the ground wets and dries towards `rain` at \
                 `wetting_rate_per_s` and `drying_rate_per_s`; a change of `rain` alone is \
                 followed over that time (before the first tick it is the weather the world \
                 starts in: soaked or dry at once), and `wetness` soaks or dries it at once. \
                 null (the \
                 default, written only when set) is as wet as it rains: how every world \
                 loaded before the ground could dry, and what a run leaves once the rain has \
                 been steady. Out of range is refused naming `environment.wetness`. The \
                 picture does not follow it yet: puddles come with the rain. Works on a \
                 running world too: a game master soaks or dries the ground at once.",
            ),
            param(
                "wetting_rate_per_s",
                T::Number,
                "How much wetter the ground gets each second while it rains harder than the \
                 ground is wet: above 0 and at most 1. The default, 1/60, soaks it in a \
                 minute. null is the default. Out of range is refused naming \
                 `environment.wetting_rate_per_s`. Works on a running world too.",
            ),
            param(
                "drying_rate_per_s",
                T::Number,
                "How much drier the ground gets each second once the rain is lighter than the \
                 ground is wet: above 0 and at most 1. The default, 1/600, dries it in ten \
                 minutes, so a road stays slippery for a while after a shower. null is the \
                 default. Out of range is refused naming `environment.drying_rate_per_s`. \
                 Works on a running world too.",
            ),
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
            param(
                "date",
                T::String,
                "The Gregorian date, YYYY-MM-DD (0001-01-01 to 9999-12-31). With one the world \
                 has a clock that runs while it plays: the date rolls over at midnight, and the \
                 sun, the moon and the stars are those of that night at this place. null clears \
                 it: the time then stands still while the world plays, as before the clock \
                 existed, unless time_scale is not 1. The date says the day of the year, and \
                 day_of_year is then what the date gives.",
            ),
            param(
                "longitude_deg",
                T::Number,
                "Longitude, -180 (west) to 180 (east) of Greenwich: where the map is on Earth.",
            )
            .unit("deg"),
            param(
                "utc_offset_h",
                T::Number,
                "The time zone time_of_day_h is given in, hours ahead of UTC: -12 to 14 (3 for \
                 Iraq, 1 for Belgium in winter and 2 in summer).",
            )
            .unit("h"),
            param(
                "time_scale",
                T::Number,
                "Game seconds per real second while the world plays: 1 (the default) is real \
                 time, 60 makes a minute pass in a second, 0 freezes the clock. With a date the \
                 clock runs; without one it runs only when this is not 1, and then the time of \
                 day moves but no date rolls over.",
            ),
            param(
                "dark_night",
                T::Boolean,
                "Whether the night is dark: with the sun down nothing lights the ground but \
                 the moon and the world's lamps, a moonless night is black, and the exposure \
                 follows the moon. null (the default, written only when set) follows the clock: \
                 on where the world's clock runs, off in a world without one.",
            ),
            param(
                "ground_albedo",
                T::Array,
                "The albedo of the ground that bounces sun and sky light up into the shade: \
                 [r, g, b], linear reflectance, each 0 to 1 (warm sand is about \
                 [0.45, 0.36, 0.25]). Without it shadows get only blue sky light and a \
                 grey bounce; with it they turn the colour of the ground. null (the default, \
                 written only when set) leaves the renderer's choice: the endless ground's \
                 colour, else a 0.2 grey. Works on a running world too.",
            ),
            param(
                "turbidity",
                T::Number,
                "The haze of the air, Preetham's turbidity, 1.7 to 10: 2 very clear, 2.5 a \
                 clear day, 4 to 6 hazy or dusty, 8 to 10 heavy dust. A higher value gives a \
                 paler, less saturated sky and sky light; the sun's own light does not follow \
                 it. null (the default, written only when set) is a clear day, 2.5. Picture \
                 only, outside the state hash. Works on a running world too.",
            ),
            param(
                "leaf_fraction",
                T::Number,
                "The share of its leaves a plant that drops them carries, 0 (bare: winter, or \
                 cut back) to 1 (in full leaf); a species that keeps its leaves (species.list, \
                 evergreen) is not thinned by it. A line of sight through a crown out of leaf \
                 loses little: its branches keep a tenth of the leaves' density at 0, a tenth \
                 more of the rest for every tenth of leaves, all of it at 1; a plant's own \
                 leaf_density_per_m is thinned the same way. What a character sees follows it \
                 at once, on a running world too (design/ballistics.md, Cover in vegetation). \
                 null (the default, written only when set) is full leaf, the world as it always \
                 was. The picture does not follow it yet: plants are drawn in full leaf.",
            ),
            param(
                "ambient_occlusion",
                T::Boolean,
                "Whether the sky's light is darkened where a surface meets another (ambient \
                 occlusion): the ground where it meets a wall, a car or a gate, a wall where it \
                 meets the ground. null (the default, written only when set) lets the quality \
                 decide: none at low, on above it. true draws it at every quality, false at \
                 none, for a flat look. The renderer's own radius (0.6 m) and strength apply. \
                 Pictures only: no tick writes it. Works on a running world too.",
            ),
        ],
        &format!(
            "{{environment: {{time_of_day_h, day_of_year, latitude_deg, date, longitude_deg, \
             utc_offset_h, time_scale, dark_night, ground_albedo, turbidity, leaf_fraction, \
             ambient_occlusion, wind_direction_deg, wind_speed_mps, \
             cloud_cover, mist, rain, wetness, wetting_rate_per_s, drying_rate_per_s, \
             temperature_c, sea_level_m, exposure}}, sun: \
             {{azimuth_deg, elevation_deg}}, moon: {MOON_DOC}, sidereal_deg}}"
        ),
        json!({"time_of_day_h": 18.5, "cloud_cover": 0.6, "rain": 0.2, "exposure": 0.5, "dark_night": true}),
    )
}

/// The moon as the answers list it, in the words of the command list.
pub(crate) const MOON_DOC: &str = "{azimuth_deg, elevation_deg, direction, above_horizon, illuminated, waxing, \
     phase_angle_deg}";

/// The moon of `env` as JSON: where it stands, whether it is up, how much of the disc is lit
/// and whether that part grows, and the sun-moon-earth angle (`environment.set`, `clock.set`,
/// `world.inspect`).
pub(crate) fn moon_json(env: &Environment) -> Value {
    let m: MoonPosition = env.moon();
    json!({
        "azimuth_deg": m.azimuth_deg,
        "elevation_deg": m.elevation_deg,
        "direction": m.direction,
        "above_horizon": m.above_horizon,
        "illuminated": m.illuminated,
        "waxing": m.waxing,
        "phase_angle_deg": m.phase_angle_deg,
    })
}

/// The sky of `env` as `environment.set` and `clock.set` answer it: the sun, the moon and the
/// sidereal time that follow from the date, the time and the place.
pub(crate) fn sky_json(env: &Environment) -> Value {
    let sun = env.sun();
    json!({
        "sun": {"azimuth_deg": sun.azimuth_deg, "elevation_deg": sun.elevation_deg},
        "moon": moon_json(env),
        "sidereal_deg": env.sidereal_rotation(),
    })
}

/// The clock of `env` as `clock.set` and `sim.state` list it: the date (null without one), the
/// time of day and the rate it runs at while the world plays.
pub(crate) fn clock_json(env: &Environment) -> Value {
    json!({
        "date": env.date.map(|d| Value::String(d.to_text())).unwrap_or(Value::Null),
        "time_of_day_h": env.time_of_day_h,
        "time_scale": env.time_scale,
    })
}

/// The environment as JSON, every field shown (a file leaves out the defaults that are not
/// written: the air's, the exposure's, the clock's, the dark night's, the haze's and the
/// season's), the day of the year
/// as the date gives it when there is one, the dark night as the world says it (null:
/// the clock's rule), and the ground's wetness as it stands: what the world says, else as
/// wet as it rains, at the rates in force (the engine's where the world says none).
pub(crate) fn environment_json(env: &Environment) -> Result<Value, CommandError> {
    let mut v = serde_json::to_value(env).map_err(failed)?;
    if let Value::Object(m) = &mut v {
        m.insert("temperature_c".into(), json!(env.temperature_c));
        m.insert("sea_level_m".into(), json!(env.sea_level_m));
        m.insert("exposure".into(), json!(env.exposure));
        m.insert("day_of_year".into(), json!(env.day_of_year()));
        m.insert(
            "date".into(),
            env.date
                .map(|d| Value::String(d.to_text()))
                .unwrap_or(Value::Null),
        );
        m.insert("longitude_deg".into(), json!(env.longitude_deg));
        m.insert("utc_offset_h".into(), json!(env.utc_offset_h));
        m.insert("time_scale".into(), json!(env.time_scale));
        m.insert(
            "dark_night".into(),
            env.dark_night.map(Value::from).unwrap_or(Value::Null),
        );
        m.insert("ground_albedo".into(), json!(env.ground_albedo));
        m.insert("turbidity".into(), json!(env.turbidity));
        m.insert("leaf_fraction".into(), json!(env.leaf_fraction));
        m.insert("ambient_occlusion".into(), json!(env.ambient_occlusion));
        m.insert("wetness".into(), json!(env.ground_wetness()));
        m.insert("wetting_rate_per_s".into(), json!(env.wetting_rate()));
        m.insert("drying_rate_per_s".into(), json!(env.drying_rate()));
    }
    Ok(v)
}

/// The `date` parameter of `environment.set` and `clock.set`: a date, `None` when left out, an
/// error naming the parameter when it is not a date.
pub(crate) fn date_param(p: &Params<'_>) -> Result<Option<Option<Date>>, CommandError> {
    if p.is_null("date") {
        return Ok(Some(None));
    }
    match p.str("date")? {
        None => Ok(None),
        Some(text) => Date::parse(text)
            .map(|date| Some(Some(date)))
            .map_err(|why| bad(format!("`date`: {why}"))),
    }
}

fn environment_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let mut env: Environment = edit.world.environment.clone();
    let before: Environment = env.clone();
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
    if let Some(date) = date_param(&p)? {
        env.date = date;
    }
    if let Some(v) = p.f64("longitude_deg")? {
        env.longitude_deg = v;
    }
    if let Some(v) = p.f64("utc_offset_h")? {
        env.utc_offset_h = v;
    }
    if let Some(v) = p.f64("time_scale")? {
        env.time_scale = v;
    }
    // null takes the world's word back: the clock decides whether the night is dark.
    if p.is_null("dark_night") {
        env.dark_night = None;
    } else if let Some(v) = p.bool("dark_night")? {
        env.dark_night = Some(v);
    }
    // null takes the world's word back: the renderer picks the bounce.
    if p.is_null("ground_albedo") {
        env.ground_albedo = None;
    } else if let Some(v) = p.rgb("ground_albedo")? {
        env.ground_albedo = Some(v);
    }
    // null takes the world's word back: a clear day.
    if p.is_null("turbidity") {
        env.turbidity = None;
    } else if let Some(v) = p.f64("turbidity")? {
        env.turbidity = Some(v);
    }
    // null takes the world's word back: in full leaf.
    if p.is_null("leaf_fraction") {
        env.leaf_fraction = None;
    } else if let Some(v) = p.f64("leaf_fraction")? {
        env.leaf_fraction = Some(v);
    }
    // null takes the quality's word back: none at low, on above it.
    if p.is_null("ambient_occlusion") {
        env.ambient_occlusion = None;
    } else if let Some(v) = p.bool("ambient_occlusion")? {
        env.ambient_occlusion = Some(v);
    }
    // null: as wet as it rains (the ground's wetness); the engine's rates (the two rates).
    if p.is_null("wetness") {
        env.wetness = None;
    } else if let Some(v) = p.f64("wetness")? {
        env.wetness = Some(v);
    }
    if p.is_null("wetting_rate_per_s") {
        env.wetting_rate_per_s = None;
    } else if let Some(v) = p.f64("wetting_rate_per_s")? {
        env.wetting_rate_per_s = Some(v);
    }
    if p.is_null("drying_rate_per_s") {
        env.drying_rate_per_s = None;
    } else if let Some(v) = p.f64("drying_rate_per_s")? {
        env.drying_rate_per_s = Some(v);
    }
    // While the world plays, the ground follows a rain that moves over time: the road stays
    // wet for a while after a shower. Nothing said of the ground: it keeps the wetness it
    // has (the simulation keeps it too: `gamecraft-sim`'s `wetness`). `wetness` null: the
    // new rain's own value at once, said as that value, which the take-over leaves unsaid.
    // Before the first tick, and on a document, a change of the rain is the weather the
    // world starts in: the ground is as wet as it rains.
    if edit.tick().is_some_and(|t| t > 0) && env.rain != before.rain {
        if p.has("wetness") {
            if env.wetness.is_none() {
                env.wetness = Some(env.rain);
            }
        } else if env.wetness.is_none() {
            env.wetness = Some(before.ground_wetness());
        }
    }
    // The date says the day of the year.
    if let Some(date) = env.date {
        env.day_of_year = date.day_of_year();
    }
    probe(|w| w.environment = env.clone())?;
    let environment = environment_json(&env)?;
    let Value::Object(mut sky) = sky_json(&env) else {
        return Err(failed("the sky is not an object (a bug)"));
    };
    edit.world.environment = env;
    sky.insert("environment".into(), environment);
    Ok(Value::Object(sky))
}
