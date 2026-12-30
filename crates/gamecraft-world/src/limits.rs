//! The named limits of a world document. [`crate::World::validate`] enforces all of them.

/// Smallest terrain side, metres.
pub const TERRAIN_SIZE_MIN_M: f64 = 8.0;
/// Largest terrain side, metres.
pub const TERRAIN_SIZE_MAX_M: f64 = 16384.0;
/// Smallest terrain cell, metres.
pub const TERRAIN_CELL_MIN_M: f64 = 0.25;
/// Largest terrain cell, metres.
pub const TERRAIN_CELL_MAX_M: f64 = 64.0;
/// Most height samples along one side of a terrain (2048 cells).
pub const TERRAIN_MAX_SAMPLES_PER_SIDE: usize = 2049;
/// Relative tolerance when checking that `size_m` is a whole multiple of `cell_m`.
pub const TERRAIN_MULTIPLE_TOLERANCE: f64 = 1e-9;
/// Cells along one side of a terrain tile (a tile holds 129 x 129 samples, sharing its border
/// samples with its neighbours).
pub const TERRAIN_TILE_CELLS: usize = 128;
/// Most edits of one terrain.
pub const MAX_TERRAIN_EDITS: usize = 1024;
/// Most painted layers of one terrain (the renderer's eight).
pub const MAX_TERRAIN_LAYERS: usize = 8;
/// Longest terrain layer name, in characters.
pub const MAX_TERRAIN_LAYER_NAME_CHARS: usize = 32;
/// Most paint rules of one terrain.
pub const MAX_PAINT_RULES: usize = 64;
/// Smallest radius (or ramp width) of a terrain edit, metres.
pub const SCULPT_RADIUS_MIN_M: f64 = 0.1;
/// Largest height a raise, lower or noise edit moves the ground, metres.
pub const SCULPT_STRENGTH_MAX_M: f64 = 1000.0;
/// Most passes of a smooth edit.
pub const SMOOTH_ITERATIONS_MAX: u32 = 8;
/// Most sample updates building a terrain's edits may take (the samples inside each edit's
/// square times a smooth's passes): about a second of work.
pub const TERRAIN_EDIT_WORK_MAX: u64 = 1 << 28;

/// Fewest nodes of a terrain source grid along one side.
pub const GRID_SIDE_MIN: u32 = 2;
/// Most nodes of a terrain source grid along one side.
pub const GRID_SIDE_MAX: u32 = 513;
/// Most samples of a terrain source grid (cols * rows).
pub const GRID_SAMPLES_MAX: usize = GRID_SIDE_MAX as usize * GRID_SIDE_MAX as usize;

/// Fewest noise octaves.
pub const NOISE_OCTAVES_MIN: u32 = 1;
/// Most noise octaves.
pub const NOISE_OCTAVES_MAX: u32 = 10;
/// Smallest noise roughness (the gain between octaves).
pub const NOISE_ROUGHNESS_MIN: f64 = 0.0;
/// Largest noise roughness.
pub const NOISE_ROUGHNESS_MAX: f64 = 1.0;
/// Smallest noise relief (peak to trough), metres.
pub const NOISE_RELIEF_MIN_M: f64 = 0.0;
/// Largest noise relief (peak to trough), metres.
pub const NOISE_RELIEF_MAX_M: f64 = 5000.0;
/// Smallest noise feature size, metres.
pub const NOISE_FEATURE_MIN_M: f64 = 1.0;
/// Largest noise feature size, metres.
pub const NOISE_FEATURE_MAX_M: f64 = 100_000.0;

/// Most prefabs in one world.
pub const MAX_PREFABS: usize = 1000;
/// Most children of one prefab.
pub const MAX_PREFAB_CHILDREN: usize = 64;
/// Most levels of prefabs placed inside prefabs (a prefab's child that is itself a prefab's
/// instance): an instance and the instances below it span at most this many prefabs.
pub const MAX_PREFAB_NESTING: usize = 8;
/// Most entities one instance of a prefab places, itself and everything below it included.
pub const MAX_INSTANCE_ENTITIES: usize = 4096;
/// Deepest chain of parents above an entity (a loop in a bad file is longer than any).
pub const MAX_HIERARCHY_DEPTH: usize = 16;
/// Most entities in one world.
pub const MAX_ENTITIES: usize = 1_000_000;
/// Longest name (of a world, an entity or a plant species), in characters.
pub const MAX_NAME_CHARS: usize = 200;
/// Most sides a world's `sides` section names among its pairs (`sides.rs`): the lookup of a
/// pair stays small, and so does the table (at most 2016 pairs).
pub const MAX_SIDES: usize = 64;
/// Largest absolute value of any coordinate (positions, flat terrain height), metres.
pub const MAX_COORDINATE_M: f64 = 1e6;
/// Smallest entity scale.
pub const SCALE_MIN: f64 = 0.001;
/// Largest entity scale.
pub const SCALE_MAX: f64 = 1000.0;
/// Smallest extent of a shape along an axis, metres.
pub const SHAPE_SIZE_MIN_M: f64 = 0.001;
/// Largest extent of a shape along an axis, metres.
pub const SHAPE_SIZE_MAX_M: f64 = 10_000.0;
/// Fewest points of a prism's outline or of one of its holes (`shape.outline`, `shape.holes`).
pub const PRISM_POINTS_MIN: usize = 3;
/// Most points of a prism's outline or of one of its holes.
pub const PRISM_POINTS_MAX: usize = 256;
/// Most points of a prism's outline and its holes together.
pub const PRISM_POINTS_TOTAL_MAX: usize = 512;
/// Most points of the outline of a prism that is a rigid body: the hull of its extrusion has
/// twice as many corners, at most `MAX_HULL_VERTICES` of them.
pub const PRISM_BODY_POINTS_MAX: usize = 128;
/// Most holes in the outline of one prism.
pub const PRISM_HOLES_MAX: usize = 16;
/// Shortest distance between two consecutive points of a prism's ring (the last and the
/// first included), metres (before the entity's scale): a repeated point has no edge.
pub const PRISM_POINT_GAP_MIN_M: f64 = 0.01;
/// Least area of a prism's outline or of one of its holes, square metres (before the entity's
/// scale).
pub const PRISM_AREA_MIN_M2: f64 = 0.01;

/// End of the day (exclusive), hours of local solar time.
pub const TIME_OF_DAY_MAX_H: f64 = 24.0;
/// First day of the year.
pub const DAY_OF_YEAR_MIN: u32 = 1;
/// Last day of the year (leap years included).
pub const DAY_OF_YEAR_MAX: u32 = 366;
/// Largest absolute latitude, degrees.
pub const LATITUDE_MAX_DEG: f64 = 90.0;
/// Largest absolute longitude, degrees (`environment.longitude_deg`), east positive.
pub const LONGITUDE_MAX_DEG: f64 = 180.0;
/// Hours behind UTC a time zone is at most (`environment.utc_offset_h`): the Baker Island zone.
pub const UTC_OFFSET_MIN_H: f64 = -12.0;
/// Hours ahead of UTC a time zone is at most (`environment.utc_offset_h`): the Line Islands zone.
pub const UTC_OFFSET_MAX_H: f64 = 14.0;
/// Fastest clock of a world (`environment.time_scale`), game seconds per real second: an hour
/// of game time in a second of play.
pub const TIME_SCALE_MAX: f64 = 3600.0;
/// First year of a date (`environment.date`), in the proleptic Gregorian calendar.
pub const DATE_YEAR_MIN: i32 = 1;
/// Last year of a date (`environment.date`).
pub const DATE_YEAR_MAX: i32 = 9999;
/// Strongest wind, metres per second.
pub const WIND_SPEED_MAX_MPS: f64 = 100.0;
/// Fastest wetting of the ground (`environment.wetting_rate_per_s`), wetness a second: the
/// whole range, dry to soaked, in one second.
pub const WETTING_RATE_MAX_PER_S: f64 = 1.0;
/// Fastest drying of the ground (`environment.drying_rate_per_s`), wetness a second: the
/// whole range, soaked to dry, in one second.
pub const DRYING_RATE_MAX_PER_S: f64 = 1.0;

/// Smallest walkable slope limit of a character, degrees.
pub const MAX_SLOPE_MIN_DEG: f64 = 1.0;
/// Largest walkable slope limit of a character, degrees.
pub const MAX_SLOPE_MAX_DEG: f64 = 89.0;

/// Longest free text (an objective's title, a variable's string, a prompt), in characters.
pub const MAX_TEXT_CHARS: usize = 2000;
/// Most tags on one entity.
pub const MAX_TAGS: usize = 64;
/// Largest reach of an `interactable`, metres.
pub const INTERACT_REACH_MAX_M: f64 = 100.0;
/// Strongest light, candela.
pub const LIGHT_INTENSITY_MAX_CD: f64 = 1e7;
/// Largest range of a light, metres.
pub const LIGHT_RANGE_MAX_M: f64 = 10_000.0;
/// Largest flux of a light given in lumens.
pub const LIGHT_FLUX_MAX_LM: f64 = 1.0e8;
/// Narrowest vertical field of view of a camera, degrees (the renderer's narrowest).
pub const CAMERA_FOV_MIN_DEG: f64 = 5.0;
/// Widest vertical field of view of a camera, degrees (the renderer's widest).
pub const CAMERA_FOV_MAX_DEG: f64 = 150.0;
/// Narrowest vertical field of view of the player's camera a world's view rule sets, degrees.
pub const VIEW_FOV_MIN_DEG: f64 = 30.0;
/// Widest vertical field of view of the player's camera a world's view rule sets, degrees.
pub const VIEW_FOV_MAX_DEG: f64 = 120.0;
/// Steepest tilt of a camera up or down, degrees (short of straight up and down).
pub const CAMERA_PITCH_MAX_DEG: f64 = 85.0;
/// Largest exposure compensation of a camera, stops.
pub const CAMERA_EXPOSURE_STOPS_MAX: f64 = 8.0;

/// Most variables in one world.
pub const MAX_VARS: usize = 10_000;
/// Most objectives in one world.
pub const MAX_OBJECTIVES: usize = 1000;
/// Most triggers in one world.
pub const MAX_TRIGGERS: usize = 1000;
/// Most commands in one trigger's `do`.
pub const MAX_TRIGGER_STEPS: usize = 64;
/// Deepest nesting of `all` and `any` in a trigger's condition (a comparison alone is depth 1).
pub const MAX_CONDITION_DEPTH: usize = 8;
/// Most conditions inside one `all` or `any`.
pub const MAX_CONDITION_ITEMS: usize = 64;
/// Most characters of one expression of a trigger (its `if`, or a command parameter); the
/// engine caps its depth and its work on top of that.
pub const MAX_EXPR_CHARS: usize = 2000;
/// Latest `at_s` of a `time` event, seconds of simulated time.
pub const TRIGGER_TIME_MAX_S: f64 = 1e9;
/// Highest speed a `splash` event waits for (`min_speed_mps`, `max_speed_mps`), metres a
/// second: no round of a game goes faster.
pub const TRIGGER_SPEED_MAX_MPS: f64 = 100_000.0;
/// Most timers in one world.
pub const MAX_TIMERS: usize = 256;
/// Longest duration of a timer, seconds.
pub const TIMER_DURATION_MAX_S: f64 = 86_400.0;

/// Coldest air at the world's ground level (`environment.temperature_c`), degrees Celsius.
pub const TEMPERATURE_MIN_C: f64 = -90.0;
/// Hottest air at the world's ground level, degrees Celsius.
pub const TEMPERATURE_MAX_C: f64 = 60.0;
/// Lowest height of world y = 0 above sea level (`environment.sea_level_m`), metres.
pub const SEA_LEVEL_MIN_M: f64 = -500.0;
/// Highest height of world y = 0 above sea level, metres: the top of the troposphere, where the
/// barometric formula of the standard atmosphere used for the air ends.
pub const SEA_LEVEL_MAX_M: f64 = 11_000.0;
/// Largest compensation of the picture's exposure either way, in stops (`environment.exposure`
/// and a picture's own): 8, the range VisionCraft's `view.render` takes for its
/// `exposure_offset_ev`.
pub const EXPOSURE_STOPS_MAX: f64 = 8.0;
/// Thickest leaves of one plant (`plant.leaf_density_per_m`), per metre of a line of sight:
/// a wall of leaves, which leaves `exp(-1)` of a line's visibility after a centimetre. The
/// kinds of the plant library are 0.5 (a palm) to 6 (a hedge).
pub const LEAF_DENSITY_MAX_PER_M: f64 = 100.0;

/// Fastest muzzle velocity of a `launcher`, metres per second.
pub const MUZZLE_VELOCITY_MAX_MPS: f64 = 3000.0;
/// Heaviest projectile of a `launcher`, kilograms.
pub const PROJECTILE_MASS_MAX_KG: f64 = 1000.0;
/// Largest ballistic coefficient of a `launcher`, kilograms per square metre.
pub const BALLISTIC_COEFFICIENT_MAX: f64 = 100_000.0;
/// Widest dispersion of a `launcher`, milliradians.
pub const DISPERSION_MAX_MRAD: f64 = 500.0;
/// Longest time between shots, or of a reload, seconds.
pub const LAUNCHER_TIME_MAX_S: f64 = 3600.0;
/// Most projectiles in one magazine of a `launcher`.
pub const MAGAZINE_MAX: u32 = 100_000;
/// Largest damage per joule of a `launcher`.
pub const DAMAGE_PER_JOULE_MAX: f64 = 1e6;
/// Longest flight of a projectile, seconds.
pub const MAX_FLIGHT_MAX_S: f64 = 600.0;
/// Largest range at which a shot is heard, metres.
pub const SOUND_RANGE_MAX_M: f64 = 100_000.0;
/// Largest sound pressure level in a world with `sound`: of a launcher's shot at 1 m
/// (`sound_db`), of a step, of an impact and of the hearing threshold, decibels. A shot
/// measured at the muzzle of a rifle is about 160; the loudest ever measured, under a rocket
/// launch, about 200.
pub const LEVEL_MAX_DB: f64 = 200.0;
/// Most a mount takes off the sound of a shot (`silences_db`), decibels: the best suppressors
/// take 30 to 40.
pub const SILENCING_MAX_DB: f64 = 60.0;
/// Smallest and largest factor a mount declares of the kick of its launcher's shots
/// (`recoil_scale`) or of the sway of the aim while it is held (`sway_scale`): a tenth is a
/// weapon on a rest, and no part of a weapon makes either ten times worse.
pub const MOUNT_FACTOR_MIN: f64 = 0.1;
pub const MOUNT_FACTOR_MAX: f64 = 10.0;
/// Largest share a launcher's `rest` leaves of the kick of its shots or of the sway of the aim:
/// all of it. The smallest is [`MOUNT_FACTOR_MIN`], a tenth, and with what the mounts of the
/// weapon leave the product stops there too.
pub const REST_FACTOR_MAX: f64 = 1.0;
/// Largest loss of one solid to sound (`sound.solid_db`), decibels: a heavy wall.
pub const SOLID_DB_MAX: f64 = 100.0;
/// Largest air absorption (`sound.air_db_per_km`), decibels per kilometre.
pub const AIR_DB_PER_KM_MAX: f64 = 1000.0;
/// Shortest stride between two steps (`sound.stride_m`), metres.
pub const STRIDE_MIN_M: f64 = 0.05;
/// Longest stride between two steps (`sound.stride_m`), metres.
pub const STRIDE_MAX_M: f64 = 10.0;
/// Largest distance a round may pass from a listener for its flyby to be heard
/// (`sound.flyby_m`), metres.
pub const FLYBY_MAX_M: f64 = 1000.0;
/// Largest height of a launcher's sight line over its bore (`sight_height_m`), metres.
pub const SIGHT_HEIGHT_MAX_M: f64 = 1.0;
/// Largest far zero of a launcher (`zero_m`), metres.
pub const ZERO_RANGE_MAX_M: f64 = 2000.0;
/// Longest barrel of a launcher (`barrel_m`) and longest barrel a round's `muzzle_velocity_mps`
/// is given at (`reference_barrel_m`), metres: the longest gun a game carries on a vehicle is
/// about this long (a battleship's).
pub const BARREL_LENGTH_MAX_M: f64 = 20.0;
/// Steepest change of a round's speed with its barrel (`velocity_per_barrel_m`), metres per
/// second per metre either way: a rifle's round changes by about 300 (a 5.56 mm round loses
/// some 40 m/s from a 0.51 m barrel to a 0.37 m one).
pub const VELOCITY_PER_BARREL_MAX_MPS_PER_M: f64 = 10_000.0;
/// Widest projectile of a `launcher` (`diameter_mm`), millimetres.
pub const PROJECTILE_DIAMETER_MAX_MM: f64 = 1000.0;
/// Largest penetrator of a `launcher`.
pub const PENETRATOR_MAX: f64 = 100.0;
/// Deepest a round goes through tissue (`launcher.tissue_depth_m`), metres.
pub const TISSUE_DEPTH_MAX_M: f64 = 5.0;
/// Most fragments a round breaks into (`launcher.fragmentation.fragments`).
pub const FRAGMENTS_MAX: u32 = 16;
/// Most zones of a body: the defaults and what a `hit_zones` component adds.
pub const MAX_ZONES: usize = 32;
/// Longest name of a hit zone, characters (ASCII letters, digits, `-` and `_`).
pub const MAX_ZONE_NAME_CHARS: usize = 32;
/// Largest damage multiplier of a hit zone (`damage`).
pub const ZONE_DAMAGE_MAX: f64 = 100.0;
/// Largest energy threshold of a hit zone (`down_above_j`), joules.
pub const ZONE_DOWN_ABOVE_MAX_J: f64 = 1e9;
/// Longest delay of a hit zone (`down_after_s`): how long a character hit there keeps
/// fighting before it goes down, seconds (an hour).
pub const ZONE_DOWN_AFTER_MAX_S: f64 = 3600.0;
/// Largest energy a round must still carry to break the bone of a hit zone
/// (`fracture_above_j`), joules.
pub const ZONE_FRACTURE_MAX_J: f64 = 1e9;
/// Largest rate at which a hit zone bleeds (`bleed_ml_per_min`), millilitres per minute.
pub const ZONE_BLEED_MAX_ML_PER_MIN: f64 = 2000.0;
/// Longest a limb is without blood before it is lost (`ischaemia.lost_after_s` of a hit
/// zone), seconds: a day.
pub const ZONE_ISCHAEMIA_MAX_S: f64 = 86_400.0;
/// Largest blood volume of a character (`health.blood_volume_ml`), millilitres.
pub const BLOOD_VOLUME_MAX_ML: f64 = 1.0e6;
/// Smallest share of its blood a character loses before it goes down
/// (`health.bleed_down_share`).
pub const BLEED_DOWN_SHARE_MIN: f64 = 0.05;
/// Largest share of its blood a character loses before it goes down
/// (`health.bleed_down_share`).
pub const BLEED_DOWN_SHARE_MAX: f64 = 0.9;
/// Longest a character that is down lives untreated
/// (`health.incapacitation.bleed_out_s`), seconds (an hour).
pub const INCAPACITATION_BLEED_OUT_MAX_S: f64 = 3600.0;
/// Largest damage a hit on a character that is down may do without finishing it
/// (`health.incapacitation.die_above_damage`), health points.
pub const INCAPACITATION_DAMAGE_MAX: f64 = HEALTH_MAX;
/// Most plates a character wears (`plates`).
pub const MAX_PLATES: usize = 16;
/// Thickest plate (`thickness_m`), metres.
pub const PLATE_THICKNESS_MAX_M: f64 = 0.2;
/// Widest plate (`width_m`), metres: more than any zone of a body is wide.
pub const PLATE_WIDTH_MAX_M: f64 = 2.0;
/// Most materials a world defines.
pub const MAX_MATERIALS: usize = 256;
/// Most surfaces a world defines in its `surfaces` table (`docs/design/vehicle-dynamics.md`,
/// *Grip per surface*).
pub const MAX_SURFACES: usize = 64;
/// Largest `friction` of a surface, the share of a tyre's peak friction it leaves: 1 is dry
/// asphalt, and a pack may ask for a grippier surface than a road, to a point.
pub const SURFACE_FRICTION_MAX: f64 = 5.0;
/// Largest `rolling_resistance` of a surface, a share of the weight (a ploughed field is 0.2).
pub const SURFACE_ROLLING_RESISTANCE_MAX: f64 = 1.0;
/// Least `n` of soft ground, the exponent of its pressure-sinkage relation
/// (`docs/design/vehicle-dynamics.md`, *Step 4*): 0.1 for a saturated clay, 1.1 for dry sand.
/// Above zero, so the pressure rises from the surface.
pub const SOFT_SINKAGE_EXPONENT_MIN: f64 = 0.05;
/// Largest `n` of soft ground: the tables of the literature end at 1.6.
pub const SOFT_SINKAGE_EXPONENT_MAX: f64 = 3.0;
/// Least `k_c` of soft ground, pascals per metre to the `n + 1` (Bekker's cohesive modulus):
/// a fit may be small, never negative here.
pub const SOFT_K_C_MIN_PA: f64 = 0.0;
/// Least `k_phi` of soft ground, pascals per metre to the `n + 2` (Bekker's frictional
/// modulus): `k_c / b + k_phi` is what sinks the wheel, so one of the two is at least this.
pub const SOFT_K_PHI_MIN_PA: f64 = 1.0;
/// Largest of either modulus of soft ground, pascals per metre to its power: firm ground
/// sinks nothing and is not soft.
pub const SOFT_MODULUS_MAX_PA: f64 = 1.0e12;
/// Largest `cohesion_pa` of soft ground (Mohr-Coulomb): a heavy clay has 69 kPa.
pub const SOFT_COHESION_MAX_PA: f64 = 200.0e3;
/// Largest `friction_angle_deg` of soft ground (Mohr-Coulomb): dry sand has 28 to 35.
pub const SOFT_FRICTION_ANGLE_MAX_DEG: f64 = 80.0;
/// Largest `slip_sinkage_m` of soft ground, metres of extra sinkage per unit of slip.
pub const SOFT_SLIP_SINKAGE_MAX_M: f64 = 0.5;
/// Largest `recovery_mps` of soft ground, metres a rut springs back per second: a centimetre
/// a second recovers a rut in seconds, which is not slow.
pub const SOFT_RECOVERY_MAX_MPS: f64 = 0.01;
/// Largest `softening` of soft ground, the share of its strength it loses when soaked
/// (`docs/design/run-water.md`, *Grip and footing*): 1 is ground that gives way wholly.
pub const SOFT_SOFTENING_MAX: f64 = 1.0;
/// The side of a cell of the deformation layer, metres (`crate::deformation`): the least
/// spacing of a terrain's samples, so a rut is never finer than the ground it is in.
pub const RUT_CELL_M: f64 = 0.25;
/// Largest index of a cell of the deformation layer on either axis.
pub const RUT_CELL_INDEX_MAX: i64 = 1 << 24;
/// Deepest rut a cell keeps, metres.
pub const RUT_DEPTH_MAX_M: f64 = 2.0;
/// Largest ground pressure a cell keeps, pascals.
pub const RUT_PRESSURE_MAX_PA: f64 = 20.0e6;
/// Most cells the deformation layer keeps: the oldest rut is dropped for a new one past this
/// (`docs/design/vehicle-dynamics.md`, *Step 4*). Two wheel tracks 0.5 m wide, 4 km long.
pub const DEFORMATION_CELLS_MAX: usize = 65_536;
/// Most soils a world defines in its `soils` table (`docs/design/soil.md`).
pub const MAX_SOILS: usize = 64;
/// Least bulk density of a soil, kilograms per cubic metre: fresh snow is 50 to 100.
pub const SOIL_DENSITY_MIN_KG_M3: f64 = 20.0;
/// Largest bulk density of a soil, kilograms per cubic metre: an ore or wet clay is 2 500 to
/// 3 000; nothing a heap is made of is heavier.
pub const SOIL_DENSITY_MAX_KG_M3: f64 = 5_000.0;
/// Least angle of repose of a soil, degrees: a saturated mud slumps almost flat.
pub const SOIL_REPOSE_MIN_DEG: f64 = 1.0;
/// Largest angle of repose of a soil, degrees: 90 is a cohesive lump that stands as dumped.
pub const SOIL_REPOSE_MAX_DEG: f64 = 90.0;
/// Least resistance to cutting of a soil, megapascals (the pressure a blade or a cone meets).
pub const SOIL_CUT_RESISTANCE_MIN_MPA: f64 = 0.0;
/// Largest resistance to cutting of a soil, megapascals: frozen ground and soft rock.
pub const SOIL_CUT_RESISTANCE_MAX_MPA: f64 = 200.0;
/// Most samples the soil layer keeps (`crate::soil`, `docs/design/soil.md`): a 512 m square at
/// 1 m cells. A change that would pass it is refused; nothing is dropped to make room, since
/// ground that was moved must not come back.
pub const SOIL_SAMPLES_MAX: usize = 262_144;
/// Deepest a sample of the soil layer is cut into the firm ground, metres: a quarry's bench.
pub const SOIL_CUT_MAX_M: f64 = 50.0;
/// Highest loose soil lies on a sample, metres.
pub const SOIL_FILL_MAX_M: f64 = 100.0;
/// Most soil one command takes, sets down or a load holds, cubic metres.
pub const SOIL_VOLUME_MAX_M3: f64 = 1.0e6;
/// Least radius (`radius_m`, `spread_m`) or half of a box's side of a soil command, metres.
pub const SOIL_RADIUS_MIN_M: f64 = SCULPT_RADIUS_MIN_M;
/// Most passes the slump pass of the soil layer makes in one settle (`gamecraft-sim`'s
/// `soil`): a heap spreads a cell a pass at most, so a heap 500 cells wide needs 500 and more
/// to come to rest; past this the next settle goes on.
pub const SOIL_SETTLE_PASSES_MAX: u32 = 2048;
/// Most pairs of neighbouring samples the slump pass looks at in one settle: about a second
/// of work.
pub const SOIL_SETTLE_WORK_MAX: u64 = 1 << 27;
/// Smallest side of a cell of the runoff layer, metres (`crate::runoff`): the layer is never
/// finer than a metre, as a finer one would hold more cells than the cap for a small site.
pub const RUNOFF_CELL_MIN_M: f64 = 1.0;
/// Largest side of a cell of the runoff layer, metres: the coarsest a terrain's samples are.
pub const RUNOFF_CELL_MAX_M: f64 = 64.0;
/// Largest index of a cell of the runoff layer on either axis.
pub const RUNOFF_CELL_INDEX_MAX: i64 = 1 << 24;
/// Deepest water a cell of the runoff layer keeps, metres: a flooded pit, not a lake (a lake
/// is a `water` component).
pub const RUNOFF_DEPTH_MAX_M: f64 = 50.0;
/// Most cells the runoff layer keeps (`docs/design/run-water.md`, *The grid and its caps*): a
/// square of 724 m at 4 m. Past it a new cell is refused.
pub const RUNOFF_CELLS_MAX: usize = 32_768;
/// Most cells of the sheet of rain water (`docs/design/run-water.md`, *The sheet*): a square of
/// 128 by 128. Where the terrain has more cells than the layer may hold, the rain that ponds
/// stands on a grid of its own over the whole terrain, whose cell is the smallest whole
/// multiple of the layer's that covers the terrain with at most this many cells (64 m on 8 km,
/// 16 m on 2 km, 256 m on 32 km at 4 m), so its step and its hash are bounded on every map.
pub const SHEET_CELLS_MAX: usize = 16_384;
/// From what depth a cell of the water layer is water to the eye and not a wet ground,
/// metres: the renderer draws a cell from here (`gamecraft-render`, `runoff::DRAW_AT_M`),
/// and the layer, when it is full, lets water that is placed take the place of a cell that
/// holds less (`docs/design/run-water.md`, *The grid and its caps*). The simulation may not
/// depend on the renderer, so the number is the world's.
pub const RUNOFF_DRAWN_M: f64 = 0.005;
/// Most cells of the water layer that give way for placed water in one step, when the
/// layer is full ([`crate::Runoff`], `docs/design/run-water.md`, *The grid and its caps*):
/// the bound on the work of making room.
pub const RUNOFF_GIVE_WAY_MAX: usize = 256;
/// Deepest the rain may fall per second at `rain` 1, metres: 3.6 m an hour, past any cloudburst.
pub const RUNOFF_RAIN_MAX_M_PER_S: f64 = 1.0e-3;
/// Fastest standing water may dry, metres a second: a millimetre a second empties a puddle in
/// a minute.
pub const RUNOFF_EVAPORATION_MAX_MPS: f64 = 1.0e-3;
/// Most water the ground under a cell may take before it is soaked, metres of depth: a metre
/// of soil soaked through.
pub const RUNOFF_SOIL_STORE_MAX_M: f64 = 1.0;
/// Most a `runoff_source` may give, cubic metres a second: a river in flood.
pub const RUNOFF_SOURCE_RATE_MAX_M3_PER_S: f64 = 100.0;
/// Most water one `water.pour` puts on the ground, cubic metres.
pub const RUNOFF_POUR_MAX_M3: f64 = 1.0e6;

/// The film of water a cell of the water layer holds, metres: below it water does not flow,
/// it only soaks or dries. It is the ground being wet rather than a puddle: a tyre in no more
/// of it keeps the wet ground's grip, to the bit, and gains no rolling resistance
/// (`Surface::in_runoff`; `docs/design/run-water.md`, *Grip and footing*).
pub const RUNOFF_FILM_M: f64 = 0.002;
/// Fastest a surface takes water once soaked (`soak_mps`), metres a second: clean gravel.
pub const SURFACE_SOAK_MAX_MPS: f64 = 1.0e-2;
/// Smallest Manning's roughness a surface names (`manning_n`): smoother than glass.
pub const SURFACE_MANNING_MIN_N: f64 = 0.001;
/// Largest Manning's roughness a surface names: a dense, muddy field.
pub const SURFACE_MANNING_MAX_N: f64 = 1.0;
/// Loose soil lying no deeper than this, metres, is a dressing a wheel does not feel: the
/// rut of a car tyre on ground it crosses is two to five centimetres, and a layer that holds
/// no more than a rut is what the rut pressed (`docs/design/soil.md`, *Loose soil under a
/// wheel*).
pub const SOIL_LOOSE_FADE_M: f64 = 0.05;
/// Loose soil lying at least this deep, metres, is all a wheel finds: about the rut a loaded
/// truck leaves in ground it can still cross, so a thicker layer is softer than the firm
/// ground under it for any rut the wheel digs. Between the two the loose soil counts more
/// the deeper it lies (`crate::soil::loose_share`).
pub const SOIL_LOOSE_DEPTH_M: f64 = 0.3;
/// The share of its volume that loose soil keeps where a wheel compacted it: the rest is the
/// settlement, so a compacted sample lies lower and is denser in the same proportion and its
/// mass does not change. 0.8 is a middle estimate for fill packed under a loaded wheel: a
/// loose earth or spoil heap put down at 70 to 80 percent of its compacted density settles
/// 15 to 25 percent under the first passes of heavy traffic (`docs/design/soil.md`,
/// *Compaction by wheels*). It is what every soil the engine knows keeps, and what a world's
/// soil keeps where its entry does not say (`Soil::packed_volume_share`,
/// `soils.<name>.packed_volume_share`, `soil.define`).
pub const SOIL_PACKED_VOLUME_SHARE: f64 = 0.8;
/// The least share of its volume a soil may keep where a wheel compacted it: above this, so a
/// soil never loses more than half of what a rut goes through. Below it a compacted sample
/// would weigh more than twice what its thickness says, and a rut would go on packing the
/// same ground for many passes (`docs/design/soil.md`, *Compaction by wheels*).
pub const SOIL_PACKED_SHARE_MIN: f64 = 0.5;
/// The most share of its volume a soil may keep where a wheel compacted it: 1, a soil that
/// does not settle under a wheel.
pub const SOIL_PACKED_SHARE_MAX: f64 = 1.0;
/// Least settling of the ground, metres, for which the simulation writes a wheel's compaction
/// into the soil layer at a sample: a rut that would settle it less is kept unwritten until
/// it grows past this. One millimetre: a fortieth of what a loaded truck's wheels settle in
/// a metre of loose earth on a first pass, and less than a picture of the ground can tell
/// (`docs/design/soil.md`, *Fewer writes*).
pub const SOIL_COMPACT_MIN_SETTLE_M: f64 = 0.001;
/// Longest name of a material, characters (the rule of a layer name: ASCII letters, digits,
/// `-` and `_`).
pub const MAX_MATERIAL_NAME_CHARS: usize = 64;
/// Largest penetration resistance of a material, megapascals.
pub const MATERIAL_RESISTANCE_MAX_MPA: f64 = 1e6;
/// Largest density of a material, kilograms per cubic metre.
pub const MATERIAL_DENSITY_MAX_KG_M3: f64 = 30_000.0;
/// Largest deflection of a material, milliradians per metre of a round's path through it.
pub const MATERIAL_DEFLECT_MAX_MRAD_PER_M: f64 = 10_000.0;
/// Largest radius of the area a hit damages on a plate that wears (`materials.<name>.wear.radius_m`),
/// metres.
pub const WEAR_RADIUS_MAX_M: f64 = 0.5;
/// Largest effective thickness a plate that wears loses per joule it absorbs
/// (`materials.<name>.wear.loss_m_per_j`), metres per joule.
pub const WEAR_LOSS_MAX_M_PER_J: f64 = 0.001;
/// Largest energy a plate that wears absorbs before it fails (`materials.<name>.wear.fails_after_j`),
/// joules.
pub const WEAR_FAILS_MAX_J: f64 = 1e9;
/// Most fragments a plate throws off its back face when a round stops in it or goes through
/// it (`materials.<name>.spall.fragments`).
pub const SPALL_FRAGMENTS_MAX: u32 = 16;
/// Largest mass of one such fragment (`materials.<name>.spall.mass_kg`), kilograms.
pub const SPALL_MASS_MAX_KG: f64 = 1.0;
/// Largest speed of such a fragment at the plate's back face
/// (`materials.<name>.spall.speed_mps`), metres per second.
pub const SPALL_SPEED_MAX_MPS: f64 = 2000.0;
/// Widest cone such fragments leave in, about the round's direction
/// (`materials.<name>.spall.cone_deg`): its half-angle, degrees.
pub const SPALL_CONE_MAX_DEG: f64 = 90.0;
/// Most health (and armour) of a `health` component.
pub const HEALTH_MAX: f64 = 1e9;
/// Most points of a `behaviour`'s route.
pub const MAX_ROUTE_POINTS: usize = 256;
/// Largest view, engage or search range of a `behaviour`, metres.
pub const BEHAVIOUR_RANGE_MAX_M: f64 = 10_000.0;
/// Largest aim error of a `behaviour`, milliradians.
pub const AIM_ERROR_MAX_MRAD: f64 = 1000.0;
/// Longest reaction, search, spot, settling or calm time of a `behaviour`, seconds.
pub const BEHAVIOUR_TIME_MAX_S: f64 = 3600.0;
/// Farthest a `behaviour` looks around itself for cover, metres.
pub const COVER_SEARCH_MAX_M: f64 = 100.0;
/// Slowest pace of a wary patrol of a `behaviour`, as a share of its walking speed: the
/// slowest pace a character can walk at (`gamecraft_sim::pace::SLOWEST`).
pub const BEHAVIOUR_PACE_MIN: f64 = 0.25;
/// Most members of a `team` (a squad that acts together).
pub const TEAM_MEMBERS_MAX: usize = 32;
/// Closest a follower of a `team` keeps behind the one in front of it, metres (two characters'
/// discs and the clearance avoidance keeps).
pub const TEAM_SPACING_MIN_M: f64 = 1.0;
/// Farthest a follower of a `team` keeps behind the one in front of it, metres.
pub const TEAM_SPACING_MAX_M: f64 = 100.0;
/// The spacing of a `team` when none is given, metres.
pub const TEAM_SPACING_DEFAULT_M: f64 = 3.0;
/// Seconds after a member first knew an enemy before the others are told, when none is given.
pub const TEAM_SHARE_DELAY_DEFAULT_S: f64 = 2.0;
/// What a told knowledge loses against the member that knows it, when none is given.
pub const TEAM_SHARE_LOSS_DEFAULT: f64 = 0.2;
/// Shortest step of a `team`'s bounding overwatch, seconds.
pub const TEAM_BOUND_MIN_S: f64 = 1.0;
/// The step of a `team`'s bounding overwatch when none is given, seconds: long enough to
/// reach the next cover and to fire from it.
pub const TEAM_BOUND_DEFAULT_S: f64 = 20.0;
/// Closest an enemy must stand from where it was reported for a `team` to report it again,
/// metres.
pub const TEAM_REPORT_MOVED_MIN_M: f64 = 1.0;
/// Farthest, metres.
pub const TEAM_REPORT_MOVED_MAX_M: f64 = 1000.0;
/// How far an enemy must have moved from where it was reported for a `team` to report it
/// again, metres, when none is given: about the width of a fire fight's slice of ground, far
/// enough that a soldier working a wall is not a report every second.
pub const TEAM_REPORT_MOVED_DEFAULT_M: f64 = 50.0;
/// Least time between two reports of one `team`, seconds (a tenth: a report waits for nothing
/// that comes sooner).
pub const TEAM_REPORT_EVERY_MIN_S: f64 = 0.1;
/// The least time between two reports of one `team` when none is given, seconds: long enough
/// that a count that flickers is not said, short enough that a move is news when it comes.
pub const TEAM_REPORT_EVERY_DEFAULT_S: f64 = 5.0;
/// Whether a `team` reports an enemy that went down, when none is given.
pub const TEAM_REPORT_DEFAULT_DOWN: bool = true;
/// Most characters that may work on one `task` at once.
pub const TASK_SLOTS_MAX: u32 = 32;
/// Longest one work on a `task` takes, seconds.
pub const TASK_DURATION_MAX_S: f64 = BEHAVIOUR_TIME_MAX_S;
/// How long one work on a `task` takes when none is given, seconds.
pub const TASK_DURATION_DEFAULT_S: f64 = 1.0;
/// Most characters of a kind of work (`task.kind`, a `worker`'s job): a short word.
pub const TASK_KIND_MAX_CHARS: usize = 32;
/// Most kinds of work a `worker` takes.
pub const WORKER_JOBS_MAX: usize = 16;
/// Closest a `worker` stands to work on something, metres.
pub const WORKER_REACH_MIN_M: f64 = 0.5;
/// Farthest a `worker` reaches from the middle of what it works on, metres.
pub const WORKER_REACH_MAX_M: f64 = 5.0;
/// How far a `worker` reaches when none is given, metres.
pub const WORKER_REACH_DEFAULT_M: f64 = 2.0;

/// Fewest points of a `road`'s centre line.
pub const ROAD_POINTS_MIN: usize = 2;
/// Most points of a `road`'s centre line.
pub const ROAD_POINTS_MAX: usize = 4096;
/// Narrowest `road`, metres (before the entity's scale).
pub const ROAD_WIDTH_MIN_M: f64 = 0.1;
/// Widest `road`, metres (before the entity's scale).
pub const ROAD_WIDTH_MAX_M: f64 = 200.0;
/// Shortest distance between two consecutive points of a `road`, metres (before the entity's
/// scale): a repeated point has no direction.
pub const ROAD_POINT_GAP_MIN_M: f64 = 0.01;
/// Lowest lift of a `road`'s surface above the ground, metres: closer, the depth buffer cannot
/// tell the road from the ground it lies on.
pub const ROAD_LIFT_MIN_M: f64 = 0.005;
/// Highest lift of a `road`'s surface above the ground, metres.
pub const ROAD_LIFT_MAX_M: f64 = 1.0;
/// Highest `tier` of a `road`.
pub const ROAD_TIER_MAX: u32 = 7;
/// How much higher a `road` lies per tier, metres: where roads overlap, the higher tier is on
/// top and the two surfaces are never coplanar.
pub const ROAD_TIER_STEP_M: f64 = 0.01;
/// Most terrain triangles one `road`'s surface is clipped against (the cells under its pieces,
/// two triangles each): about a second of work.
pub const ROAD_DRAPE_WORK_MAX: u64 = 1 << 24;
/// Metres of road one tile of its image covers along the centre line when `repeat_m` is left
/// out.
pub const ROAD_TILE_ALONG_M: f64 = 4.0;
/// Smallest side of a tile of a road's image, metres (`road.material.repeat_m`).
pub const ROAD_TILE_MIN_M: f64 = 0.05;
/// Largest side of a tile of a road's image, metres.
pub const ROAD_TILE_MAX_M: f64 = 1000.0;
/// Strongest wear of a road's wheel tracks (`road.wear.strength`).
pub const ROAD_WEAR_STRENGTH_MAX: f64 = 1.0;
/// Smallest patch of a road's wear, metres (`road.wear.scale_m`).
pub const ROAD_WEAR_SCALE_MIN_M: f64 = 0.05;
/// Largest patch of a road's wear, metres.
pub const ROAD_WEAR_SCALE_MAX_M: f64 = 1000.0;
/// Least depth of the ruts along a road's wheel tracks, metres (`road.ruts.depth_m`): the
/// surface is sunk this much on the tracks' centres.
pub const ROAD_RUT_DEPTH_MIN_M: f64 = 0.001;
/// Deepest ruts of a road, metres.
pub const ROAD_RUT_DEPTH_MAX_M: f64 = 0.5;
/// Least width of each of a road's two rutted tracks, metres (`road.ruts.width_m`).
pub const ROAD_RUT_WIDTH_MIN_M: f64 = 0.02;
/// Widest rutted track of a road, metres (at most a quarter of the road's width is drawn on each
/// side of a track's centre: wider ruts fill the road).
pub const ROAD_RUT_WIDTH_MAX_M: f64 = 100.0;
/// Smallest shoulder of a road that flattens the ground, metres (`road.flatten.shoulder_m`):
/// how far beyond each edge the ground blends back to the terrain. 0: a step at the edge.
pub const ROAD_SHOULDER_MIN_M: f64 = 0.0;
/// Largest shoulder of a road that flattens the ground, metres.
pub const ROAD_SHOULDER_MAX_M: f64 = 1000.0;
/// Largest `max_cut_m` of a road that flattens the ground, metres: the most the ground may be
/// raised or lowered under it. 0 leaves the ground as it is.
pub const ROAD_CUT_MAX_M: f64 = 1000.0;
/// Metres between the stations of a flattening road's profile: where its centre line's ground
/// is read before it is smoothed along the road.
pub const ROAD_FLATTEN_STEP_M: f64 = 4.0;
/// How many stations each way a flattening road's profile is smoothed over (a triangular mean:
/// `16 m` each way at the step above).
pub const ROAD_FLATTEN_SMOOTH_STATIONS: usize = 4;
/// Most work one flattening road may take to level the ground: the terrain samples under its
/// segments' boxes (with the shoulder), plus its profile's stations. About a second of work;
/// like [`ROAD_DRAPE_WORK_MAX`] it is checked before anything is built.
pub const ROAD_FLATTEN_WORK_MAX: u64 = 1 << 24;
/// Largest `max_grade` of a balanced profile, percent (`road.flatten.max_grade`): 100 is a
/// climb of 45 degrees.
pub const ROAD_GRADE_MAX_PCT: f64 = 100.0;
/// The `max_grade` of a balanced profile left out, percent: a main road's limit.
pub const ROAD_GRADE_DEFAULT_PCT: f64 = 8.0;
/// Shortest window of cut and fill balance of a balanced profile, metres
/// (`road.flatten.balance_window_m`): two stations.
pub const ROAD_BALANCE_WINDOW_MIN_M: f64 = 2.0 * ROAD_FLATTEN_STEP_M;
/// Longest window of cut and fill balance, metres.
pub const ROAD_BALANCE_WINDOW_MAX_M: f64 = 10_000.0;
/// The window of cut and fill balance left out, metres.
pub const ROAD_BALANCE_WINDOW_DEFAULT_M: f64 = 100.0;
/// Most sweeps of the grade limit over a balanced profile: each moves a profile that is not
/// within the limit towards the nearest one that is, whole stretches first and then single
/// increments from both ends in turn (`crate::grade`); the profile is exact when a sweep
/// moves nothing, which a few sweeps do.
pub const ROAD_GRADE_CYCLES_MAX: usize = 32;
/// A sweep that moves no increment by more than this, metres, is the last.
pub const ROAD_GRADE_CYCLE_MOVE_M: f64 = 1e-9;
/// Largest height difference a road's wall stands in for, metres (`road.flatten.wall.above_m`).
pub const ROAD_WALL_MAX_M: f64 = 1000.0;
/// Least height difference a road's wall stands in for, metres: below a step's height the
/// ground is a slope however narrow.
pub const ROAD_WALL_MIN_M: f64 = 0.25;
/// How far beyond its edge, in terrain cells, a road with a wall levels the ground to its bed
/// before the wall stands: a cell's diagonal, so that no triangle of the wall holds a piece
/// of the footprint (the road's own surface stays level to its side).
pub const ROAD_WALL_VERGE_CELLS: f64 = core::f64::consts::SQRT_2;
/// The sides of a junction patch's outline: a regular polygon whose chords stay under a
/// hundredth of its radius from the circle (`road_junctions`, `crate::junction`).
pub const ROAD_JUNCTION_EDGES: usize = 24;
/// How far apart the ends of two roads, or an end and a crossing, may lie and still be one
/// meeting place of a junction patch, metres.
pub const ROAD_JUNCTION_TOLERANCE_M: f64 = 2.0;
/// Most roads that may meet at one junction patch; more make none (the roads keep the tier
/// rule).
pub const ROAD_JUNCTION_ROADS_MAX: usize = 16;

/// Least metres one tile of a terrain layer's images covers (`terrain.layers[].material.tile_m`).
pub const LAYER_TILE_MIN_M: f64 = 0.05;
/// Largest side of a tile of a terrain layer's images, metres.
pub const LAYER_TILE_MAX_M: f64 = 1000.0;
/// Nearest distance to the eye at which a terrain layer's images have faded out completely,
/// metres (`terrain.layers[].material.fade_m`).
pub const LAYER_FADE_MIN_M: f64 = 1.0;
/// Farthest distance at which they have faded out, metres.
pub const LAYER_FADE_MAX_M: f64 = 10_000.0;

/// Most markings one `road` carries (`road.markings`).
pub const ROAD_MARKINGS_MAX: usize = 16;
/// How high the paint of a road's markings lies above the road's surface, metres: less than
/// the [`ROAD_TIER_STEP_M`] that keeps a junction's top road above the road under it, so the
/// markings of the road under it end under its edge; more than what the reversed-Z depth buffer
/// resolves at any distance a marking is drawn from (2^-24 of the distance: 4 mm at 60 km).
pub const MARKING_LIFT_M: f64 = 0.004;
/// Thinnest a marking's line may be, metres (`markings.json`: `width_m`).
pub const MARKING_WIDTH_MIN_M: f64 = 0.02;
/// Thickest a marking's line may be, metres.
pub const MARKING_WIDTH_MAX_M: f64 = 2.0;
/// Shortest a dash or a gap of a marking's pattern may be, metres (`pattern`: `dash_m`,
/// `gap_m`) and the shortest length of an image along a solid line (`length_m`).
pub const MARKING_LENGTH_MIN_M: f64 = 0.05;
/// Longest a dash, a gap or an image's length may be, metres.
pub const MARKING_LENGTH_MAX_M: f64 = 1000.0;
/// Farthest a marking stops before a road that lies on top of its own, metres (`stop_m`).
pub const MARKING_STOP_MAX_M: f64 = 50.0;
/// Most characters in a marking kind's id.
pub const MARKING_ID_CHARS: usize = 64;
/// Most marking kinds a pack's `markings.json` lists.
pub const MARKING_KINDS_MAX: usize = 256;
/// Most pieces of paint one road's markings are cut into (dashes, patches of wear, joins at
/// bends): beyond it the road's markings are not drawn, with a sentence that says so.
pub const MARKING_PIECES_MAX: usize = 1 << 16;
/// Shortest piece of paint drawn, metres: what a cut leaves below this is left out.
pub const MARKING_PIECE_MIN_M: f64 = 0.05;
/// Distance between the stations at which a marking's line is compared with the roads that
/// lie on top of its own, metres: a boundary is then bisected to a tenth of a millimetre.
pub const MARKING_ZONE_STEP_M: f64 = 0.5;

/// Most points of a `water` outline (the renderer tests them per pixel, as its own sea's).
pub const WATER_POINTS_MAX: usize = 64;
/// Shortest distance between two consecutive points of a `water` outline (the last and the
/// first included), metres: a repeated point has no edge.
pub const WATER_POINT_GAP_MIN_M: f64 = 0.01;
/// Fastest a `water` area flows (`water.flow`, on either axis), metres per second: faster than
/// the strongest tidal race (about 10 m/s), and far below the fastest a body is given.
pub const WATER_FLOW_MAX_MPS: f64 = 20.0;
/// How far the eye reaches through a water that does not say it (`water.visibility_m`),
/// metres: a clear pond, in which a diver three metres down is made out and one fifteen metres
/// down is not.
pub const WATER_VISIBILITY_DEFAULT_M: f64 = 10.0;
/// Least how far the eye reaches through a water (`water.visibility_m`), metres: water in
/// flood, a wall of silt a tenth of a metre thick.
pub const WATER_VISIBILITY_MIN_M: f64 = 0.1;
/// Most how far the eye reaches through a water (`water.visibility_m`), metres: the clearest
/// ocean water gives about 80.
pub const WATER_VISIBILITY_MAX_M: f64 = 1000.0;

/// Most points of a river's course (`water.river.points`): the water at a point is found from
/// the nearest piece of the course, so a course is kept to a length a world asks about often; a
/// longer river is two entities end to end.
pub const RIVER_POINTS_MAX: usize = 256;
/// Narrowest a river (`water.river.width_m`) before its entity's scale, metres: a rill.
pub const RIVER_WIDTH_MIN_M: f64 = 0.1;
/// Widest a river (`water.river.width_m`) before its entity's scale, metres: a great river a
/// world of a few kilometres can hold.
pub const RIVER_WIDTH_MAX_M: f64 = 500.0;
/// Width of a river that does not say it, metres: as wide as the default road.
pub const RIVER_WIDTH_DEFAULT_M: f64 = 6.0;
/// Deepest the water over the centre line of a river's bed (`water.river.bed.depth_m`) before
/// its entity's scale, metres.
pub const RIVER_BED_DEPTH_MAX_M: f64 = 1000.0;
/// The `bank_slope` of a river's bed left out: the banks run out two metres for every metre
/// they rise, a bank of one in two.
pub const RIVER_BANK_SLOPE_DEFAULT: f64 = 2.0;
/// Steepest bank of a river's bed (`bank_slope`, metres out for every metre of rise): a wall.
pub const RIVER_BANK_SLOPE_MIN: f64 = 0.1;
/// Flattest bank of a river's bed.
pub const RIVER_BANK_SLOPE_MAX: f64 = 100.0;
/// The `blend_m` of a river's bed left out, metres: the ground beside the river comes back to
/// the terrain over a strip 2 m wide.
pub const RIVER_BED_BLEND_DEFAULT_M: f64 = 2.0;
/// Furthest a river's bed (`blend_m`) blends the ground back to the terrain beyond its bank,
/// metres.
pub const RIVER_BED_BLEND_MAX_M: f64 = 1000.0;
/// Most work one river may take to cut its bed: the terrain samples under its pieces' boxes,
/// grown by half its width and its blend. About a second of work; like
/// [`ROAD_FLATTEN_WORK_MAX`] it is checked before anything is built.
pub const RIVER_BED_WORK_MAX: u64 = 1 << 24;

/// Largest sag of a `cable`: how far it hangs below the middle of the line between its ends
/// (before its entity's scale), metres.
pub const CABLE_SAG_MAX_M: f64 = 1000.0;
/// Thinnest `cable` (the radius of its tube, before its entity's scale), metres.
pub const CABLE_RADIUS_MIN_M: f64 = 0.001;
/// Thickest `cable` (the radius of its tube, before its entity's scale), metres.
pub const CABLE_RADIUS_MAX_M: f64 = 10.0;
/// Shortest side of a `decal` (width or height), metres, before the entity's scale: a bullet
/// pock.
pub const DECAL_SIZE_MIN_M: f64 = 0.01;
/// Longest side of a `decal` (width or height), metres, before the entity's scale.
pub const DECAL_SIZE_MAX_M: f64 = 1000.0;
/// Shortest length of a `decal`'s `normal`: it is normalised when drawn, so only its direction
/// counts.
pub const DECAL_NORMAL_MIN: f64 = 1e-6;
/// Most times a `decal`'s image repeats along a side (its `size_m` over its `tile_m`): beyond
/// it the texture coordinates the GPU interpolates as `f32` no longer tell the image's texels
/// apart close up.
pub const DECAL_REPEATS_MAX: f64 = 4096.0;
/// Shortest side of a `glow` (width or height), metres, before the entity's scale: an
/// indicator light, a lamp's filament.
pub const GLOW_SIZE_MIN_M: f64 = 0.01;
/// Longest side of a `glow` (width or height), metres, before the entity's scale: a lit
/// shopfront, a sign on a building.
pub const GLOW_SIZE_MAX_M: f64 = 1000.0;
/// Strongest a `glow` may be, in the units of a model's `emissive` (`model::EMISSIVE_STRENGTH_MAX`):
/// a colour of 1 at 1 is 1000 cd/m2, so 1000 is a surface as bright as the sun's disc.
pub const GLOW_STRENGTH_MAX: f64 = 1000.0;
/// The sides of a `glow` when it says not, metres before the entity's scale: a window pane.
pub const GLOW_SIZE_DEFAULT_M: [f64; 2] = [1.0, 1.0];
/// How strongly a `glow` glows when it says not: a lit window, a few units, as a model's
/// emissive is described (`docs/design/projects.md`, *Emissive*).
pub const GLOW_STRENGTH_DEFAULT: f64 = 3.0;
/// The colour of a `glow` when it says not, linear RGB: the warm white of a light's default
/// ([`crate::Light`]'s), a lamp behind glass.
pub const GLOW_COLOR_DEFAULT: [f32; 3] = [1.0, 0.85, 0.6];
/// Shallowest room behind a `glow` whose `interior` is set, metres: a display niche, a
/// window box.
pub const GLOW_INTERIOR_DEPTH_MIN_M: f64 = 0.1;
/// Deepest room behind a `glow` whose `interior` is set, metres: a hall, seen through a
/// shopfront.
pub const GLOW_INTERIOR_DEPTH_MAX_M: f64 = 100.0;
/// How deep the room behind a `glow` is when its `interior` says not, metres: a room of a
/// house, a few times a window's width.
pub const GLOW_INTERIOR_DEPTH_DEFAULT_M: f64 = 4.0;
/// The seed of the room behind a `glow` when its `interior` says not: every window that names
/// no other shows the same room.
pub const GLOW_INTERIOR_SEED_DEFAULT: u64 = 0;
/// Most sheets a world defines in its `sheets` table (`docs/design/sprites.md`): a town, its
/// people, its props, each an image of a pack.
pub const MAX_SHEETS: usize = 64;
/// Longest name of a sheet, characters (the rule of a material's name: ASCII letters, digits,
/// `-` and `_`).
pub const MAX_SHEET_NAME_CHARS: usize = 64;
/// Most frames along a side of a sheet's `grid` (`[columns, rows]`): 1024 tiles of 16 px on a
/// 16384 px image, the largest a renderer uploads.
pub const SHEET_GRID_MAX: u32 = 1024;
/// Most frames a sheet's `grid` holds together.
pub const SHEET_FRAMES_MAX: u32 = 65_536;
/// Shortest side of a `sprite` (width or height), metres, before the entity's scale: a coin,
/// a spark.
pub const SPRITE_SIZE_MIN_M: f64 = 0.01;
/// Longest side of a `sprite` (width or height), metres, before the entity's scale: a
/// mountain on the horizon of a side view.
pub const SPRITE_SIZE_MAX_M: f64 = 1000.0;
/// Fastest flip-book of a `sprite`, frames a second: 120, two a tick.
pub const SPRITE_FPS_MAX: f64 = 120.0;
/// Most cells along a side of a `tilemap` (`cells`).
pub const TILEMAP_SIDE_MAX: u32 = 1024;
/// Most cells one `tilemap` holds together (a 512 x 512 map): its tiles are document text,
/// copied with the entity at every change.
pub const TILEMAP_CELLS_MAX: u32 = 262_144;
/// Most tile maps a world holds.
pub const TILEMAPS_MAX: usize = 64;
/// Shortest side of a cell of a `tilemap` (`cell_m`), metres, before the entity's scale.
pub const TILEMAP_CELL_MIN_M: f64 = 0.01;
/// Longest side of a cell of a `tilemap` (`cell_m`), metres, before the entity's scale.
pub const TILEMAP_CELL_MAX_M: f64 = 1000.0;
/// Largest radius of an emitter's `sphere` or `cone` (`effect.radius_m`), metres: a burning
/// building, not a county.
pub const EFFECT_RADIUS_MAX_M: f64 = 100.0;
/// Largest side of an emitter's `box` (`effect.box_m`), metres.
pub const EFFECT_BOX_MAX_M: f64 = 100.0;
/// Largest half-angle of an emitter's `cone` (`effect.angle_deg`), degrees.
pub const EFFECT_ANGLE_MAX_DEG: f64 = 90.0;
/// The half-angle of an emitter's `cone` when it says not, degrees.
pub const EFFECT_ANGLE_DEFAULT_DEG: f64 = 30.0;
/// Largest spread of an emitter's directions (`effect.spread_deg`), degrees: a full sphere.
pub const EFFECT_SPREAD_MAX_DEG: f64 = 180.0;
/// The spread of an emitter's directions when it says not, degrees.
pub const EFFECT_SPREAD_DEFAULT_DEG: f64 = 30.0;
/// Longest a particle may live (`effect.lifetime_s`), seconds: what a host keeps of an
/// emitter's past grows with it, and a minute of smoke is a column a wind has carried far.
pub const EFFECT_LIFETIME_MAX_S: f64 = 60.0;
/// Shortest a particle may live (`effect.lifetime_s`), seconds: three ticks.
pub const EFFECT_LIFETIME_MIN_S: f64 = 0.05;
/// The lifetime of a particle when the emitter says not, seconds, from..to.
pub const EFFECT_LIFETIME_DEFAULT_S: [f64; 2] = [1.0, 2.0];
/// Fastest a particle may leave its emitter (`effect.speed_mps`), metres per second.
pub const EFFECT_SPEED_MAX_MPS: f64 = 1000.0;
/// The speed of a particle when the emitter says not, metres per second, from..to.
pub const EFFECT_SPEED_DEFAULT_MPS: [f64; 2] = [1.0, 2.0];
/// How much of standard gravity pulls on a particle (`effect.gravity`), at most either way:
/// 10 g down, or buoyant enough to rise against it ten times over.
pub const EFFECT_GRAVITY_MAX: f64 = 10.0;
/// How fast a particle may take the speed of the air it moves in (`effect.drag`), 1/s.
pub const EFFECT_DRAG_MAX_PER_S: f64 = 50.0;
/// The drag of an emitter when it says not, 1/s.
pub const EFFECT_DRAG_DEFAULT_PER_S: f64 = 0.5;
/// Largest size of a particle (`effect.size_m`), metres.
pub const EFFECT_SIZE_MAX_M: f64 = 100.0;
/// Smallest size of a particle (`effect.size_m`), metres: a spark at a hundred paces.
pub const EFFECT_SIZE_MIN_M: f64 = 0.01;
/// The size of a particle at its birth and at its end when the emitter says not, metres.
pub const EFFECT_SIZE_DEFAULT_M: [f64; 2] = [0.1, 0.3];
/// Most colour keys an emitter may have over a particle's life (`effect.color`).
pub const EFFECT_COLOR_KEYS_MAX: usize = 16;
/// Shortest length of an emitter's `direction` (`effect.direction`): it is normalised, so only
/// its direction counts.
pub const EFFECT_DIRECTION_MIN: f64 = 1e-6;
/// The most a particle may turn (`effect.spin_degps`), degrees per second: fifty radians a
/// second, the most the renderer draws.
pub const EFFECT_SPIN_MAX_DEGPS: f64 = 2864.0;
/// Most particles one burst lets out (`effect.count`): the most one emitter has alive.
pub const EFFECT_BURST_MAX: u32 = 4096;
/// The particles of a burst when the emitter says not.
pub const EFFECT_BURST_DEFAULT: u32 = 100;
/// Most particles a rate emitter lets out a second (`effect.per_s`).
pub const EFFECT_RATE_MAX_PER_S: f64 = 1000.0;
/// The particles a rate emitter lets out a second when it says not.
pub const EFFECT_RATE_DEFAULT_PER_S: f64 = 10.0;
/// Longest a rate emitter may go on by its own `duration_s`, seconds: an hour.
pub const EFFECT_DURATION_MAX_S: f64 = 3600.0;
/// The seed of an emitter when it says not: every emitter that names no other looks the same.
pub const EFFECT_SEED_DEFAULT: u64 = 1;
/// Farthest a standing `effect` may stand from its entity's position (`offset_m`), metres
/// along each axis.
pub const EFFECT_OFFSET_MAX_M: f64 = 1.0e6;
/// The name that turns an effect off where one is a default (a material's `effect`).
pub const EFFECT_NONE: &str = "none";
/// Most characters in the id of an effect preset (the engine's and a pack's, `effects.json`).
pub const EFFECT_PRESET_ID_CHARS: usize = 64;
/// Most effect presets a pack's `effects.json` lists.
pub const EFFECT_PRESETS_MAX: usize = 128;
/// Longest `nav_link` (the distance between its two points, before its entity's scale),
/// metres: a ladder, a fence, not a way across the world.
pub const NAV_LINK_LENGTH_MAX_M: f64 = 64.0;
/// Deepest a character jumps down when its `max_drop_m` says nothing, metres: a landing that
/// hurts nobody is about 1.8 m (`gamecraft_sim::falls`).
pub const MAX_DROP_DEFAULT_M: f64 = 2.0;
/// Deepest a character may jump down (`character.max_drop_m`), metres.
pub const MAX_DROP_MAX_M: f64 = 10.0;
/// Smallest `character.max_drop_m`, metres (below the step it takes anyway, so nothing drops).
pub const MAX_DROP_MIN_M: f64 = 0.01;
/// Fastest a character swims (`character.swim.speed_mps`), metres per second: a pool
/// sprint, faster than it runs is not.
pub const SWIM_SPEED_MAX_MPS: f64 = 10.0;
/// Smallest `character.swim.speed_mps`, metres per second: a float that barely moves.
pub const SWIM_SPEED_MIN_MPS: f64 = 0.1;
/// Deepest a character's body hangs in the water (`character.swim.float_depth_m`), metres
/// (and less than its eye height, so the eye stays dry).
pub const SWIM_FLOAT_DEPTH_MAX_M: f64 = 5.0;
/// Smallest `character.swim.float_depth_m`, metres.
pub const SWIM_FLOAT_DEPTH_MIN_M: f64 = 0.1;
/// Longest a character holds its breath (`character.swim.breath_s`), seconds: an hour.
pub const SWIM_BREATH_MAX_S: f64 = 3600.0;
/// Shortest `character.swim.breath_s`, seconds.
pub const SWIM_BREATH_MIN_S: f64 = 0.1;
/// Longest a character that set out to walk is held back before it says so
/// (`behaviour.held.after_s`), seconds: a minute.
pub const HELD_AFTER_S_MAX: f64 = 60.0;
/// Shortest `behaviour.held.after_s`, seconds.
pub const HELD_AFTER_S_MIN: f64 = 0.1;
/// Most covers a behaviour leaves in a row for a better one (`behaviour.cover_tries`).
pub const COVER_TRIES_MAX: u8 = 10;
/// Most tries to get round what holds a character (`behaviour.held.tries`).
pub const HELD_TRIES_MAX: u8 = 10;
/// Longest grace after walking off an edge in which `jump` still jumps
/// (`character.jump.coyote_ticks`), ticks: a second, far more than a player means.
pub const JUMP_COYOTE_MAX_TICKS: u32 = 60;
/// Largest gravity of a character's jump (`character.jump.rise_gravity_mps2` and
/// `fall_gravity_mps2`), metres per second squared: about twenty times the Earth's.
pub const JUMP_GRAVITY_MAX_MPS2: f64 = 200.0;
/// Smallest gravity of a character's jump, metres per second squared: a moon's (1.6) is
/// above it, and nothing hangs forever.
pub const JUMP_GRAVITY_MIN_MPS2: f64 = 0.1;
/// Heaviest body a character takes in its hands when its `throw` block gives none
/// (`character.throw.max_mass_kg`), kilograms: a crate, a beam, a sandbag.
pub const THROW_MAX_MASS_DEFAULT_KG: f64 = 20.0;
/// Largest `character.throw.max_mass_kg`, kilograms: what a character can push and no more,
/// so a body in its hands is never one of the heavy ones.
pub const THROW_MAX_MASS_MAX_KG: f64 = 100.0;
/// Smallest `character.throw.max_mass_kg`, kilograms.
pub const THROW_MAX_MASS_MIN_KG: f64 = 0.1;
/// How fast a tap of the primary action throws when the block gives none
/// (`character.throw.min_speed_mps`), metres per second: a light underhand toss.
pub const THROW_MIN_SPEED_DEFAULT_MPS: f64 = 5.0;
/// How fast a full charge throws when the block gives none (`character.throw.max_speed_mps`),
/// metres per second.
pub const THROW_MAX_SPEED_DEFAULT_MPS: f64 = 18.0;
/// Largest speed a character throws at (`character.throw.min_speed_mps` and
/// `max_speed_mps`), metres per second: a good throw by hand, and a little over.
pub const THROW_SPEED_MAX_MPS: f64 = 60.0;
/// Smallest speed a character throws at, metres per second.
pub const THROW_SPEED_MIN_MPS: f64 = 0.1;
/// How long the primary action is held for a full charge when the block gives none
/// (`character.throw.charge_s`), seconds.
pub const THROW_CHARGE_DEFAULT_S: f64 = 1.0;
/// Longest `character.throw.charge_s`, seconds.
pub const THROW_CHARGE_MAX_S: f64 = 10.0;
/// Shortest `character.throw.charge_s`, seconds: three ticks, so a charge always has a tick.
pub const THROW_CHARGE_MIN_S: f64 = 0.05;
/// How far a throw looks up over the look when the block gives none
/// (`character.throw.up_bias_deg`), degrees.
pub const THROW_UP_BIAS_DEFAULT_DEG: f64 = 10.0;
/// Largest `character.throw.up_bias_deg`, degrees: a throw is never straight up, so it always
/// leaves the thrower.
pub const THROW_UP_BIAS_MAX_DEG: f64 = 89.0;
/// Slowest bump that may make a carrier let go of what it holds
/// (`character.throw.drop_on_bump_mps`), metres per second: a walk into somebody is no bump.
pub const THROW_BUMP_MIN_MPS: f64 = 0.5;
/// Fastest bump a block asks for (`character.throw.drop_on_bump_mps`), metres per second: well
/// over a sprint, so a block can ask for a bump nobody gives.
pub const THROW_BUMP_MAX_MPS: f64 = 30.0;
/// The share of its walking speed a character keeps while it drags a body when its `drag`
/// block gives none (`character.drag.speed_share`): walking backwards bent over a body is half
/// a walk.
pub const DRAG_SPEED_SHARE_DEFAULT: f64 = 0.5;
/// Largest `character.drag.speed_share`: dragging is never a walk at full speed.
pub const DRAG_SPEED_SHARE_MAX: f64 = 1.0;
/// Smallest `character.drag.speed_share`: a creep, but a body always follows its holder.
pub const DRAG_SPEED_SHARE_MIN: f64 = 0.1;
/// How far the body's shoulders may be from the holder before the hold ends when its `drag`
/// block gives none (`character.drag.slack_m`), metres: a body at the edge of its reach (2 m)
/// lying with its head the other way has its shoulders that far off, so a hold begun within
/// reach holds; a door that closes between them or a fall ends it within a few steps.
pub const DRAG_SLACK_DEFAULT_M: f64 = 3.0;
/// Largest `character.drag.slack_m`, metres.
pub const DRAG_SLACK_MAX_M: f64 = 10.0;
/// Smallest `character.drag.slack_m`, metres: well over what a body's shoulders lag in a tick.
pub const DRAG_SLACK_MIN_M: f64 = 0.5;
/// Heaviest body a character carries in one hand when its `carry` says nothing: a lantern, a
/// canister, a tool. Kilograms.
pub const CARRY_ONE_HAND_MAX_KG: f64 = 5.0;
/// Largest reach from its centre (the radius of the smallest ball round its collider) of a
/// body a character carries in one hand when its `carry` says nothing, metres: a ball of
/// 0.2 m, a box of 0.23 m.
pub const CARRY_ONE_HAND_MAX_M: f64 = 0.2;
/// The time a door takes to swing when its component gives none, seconds.
pub const DOOR_OPEN_S_DEFAULT: f64 = 1.0;
/// Least time a door takes to swing (`door.open_s`), seconds: a slammed door still takes
/// three ticks, so the panel is never in two places at once for whoever meets it.
pub const DOOR_OPEN_S_MIN: f64 = 0.05;
/// Most time a door takes to swing, seconds: a minute is a door that does not move.
pub const DOOR_OPEN_S_MAX: f64 = 60.0;
/// How far a door swings when its component gives none, degrees: a quarter turn.
pub const DOOR_SWING_DEFAULT_DEG: f64 = 90.0;
/// Furthest a door swings (`door.swing_deg`), degrees either way: half a turn, back into
/// its own frame.
pub const DOOR_SWING_MAX_DEG: f64 = 180.0;
/// How far from a character a door is worked (its panel's nearest point), metres: as far as
/// an `interactable`'s default reach. A door is one without the component.
pub const DOOR_REACH_M: f64 = 2.0;
/// Soonest a door with `close_after_s` closes after it stood open, seconds: three ticks, as
/// a swing at least takes.
pub const DOOR_CLOSE_AFTER_S_MIN: f64 = 0.05;
/// Longest a door with `close_after_s` stands open before it closes by itself, seconds: an
/// hour.
pub const DOOR_CLOSE_AFTER_S_MAX: f64 = 3600.0;

/// Fastest a launcher's `ejects` throws a part out of its socket, metres per second (a spent
/// case leaves a port at 5 to 10).
pub const EJECT_SPEED_MAX_MPS: f64 = 100.0;
/// Widest cone of a launcher's `ejects.spread_deg`, degrees: a half-angle, so 90 is every way
/// sideways.
pub const EJECT_SPREAD_MAX_DEG: f64 = 90.0;
/// Fastest a launcher's `ejects.spin_rps` tumbles a part, turns per second: what the physics
/// turns a body in a tick (a quarter turn at 60 ticks a second) comes to, under it.
pub const EJECT_SPIN_MAX_RPS: f64 = 7.0;
/// Longest a loose part of a launcher (`ejects.life_s`, `drops.life_s`) is part of the world,
/// seconds.
pub const LOOSE_LIFE_MAX_S: f64 = 600.0;
/// Most characters in the name of a held part's state (a cover's `open`, a selector's `auto`).
pub const LOOSE_PART_STATE_MAX_CHARS: usize = 64;
/// Most loose parts (ejected and dropped) in one world at once; one more takes the oldest out,
/// so a long fight cannot fill the world.
pub const LOOSE_PARTS_MAX: usize = 64;

/// Most rigid bodies in one world: entities with a `body` component. Eight times the budget a
/// tick is written for (1,000 awake bodies at 60 ticks a second on the build server,
/// `docs/design/physics.md`, *Performance and limits*); a sleeping body costs a tick one look,
/// an awake one a step. A world over it is refused, naming the count and this limit, where it
/// would otherwise step slower and slower until nobody waited for it. The physics' own world
/// holds fewer still with its fixed colliders (`gamecraft_sim::physics::MAX_BODIES`).
pub const MAX_RIGID_BODIES: usize = 8_192;
/// Most joints in one world: entities with a `joint` component. Each is a constraint the
/// solver carries in every step while what it holds is awake; half as many as there may be
/// bodies, since a joint needs a body of its own and chains, ragdolls and doors are far
/// shorter than that.
pub const MAX_PHYSICS_JOINTS: usize = 4_096;
/// Most vehicles in one world: entities with a `vehicle` component. Each casts once for every
/// wheel and steps its wheel model eight times in every tick, awake or not: a few hundred is
/// every vehicle of a large battle.
pub const MAX_VEHICLES: usize = 256;
/// Most pieces a `breakable` entity breaks into (`breakable.count`): a body each, and a
/// world holds at most [`MAX_RIGID_BODIES`] of them.
pub const BREAK_PIECES_MAX: u32 = 64;
/// The density a felled trunk's wood is weighed at when its world's `physics.felling` says
/// nothing, kilograms per cubic metre: green softwood (a pine 500 to 600, a birch 650, an
/// oak about 1000, all wet; half that dry).
pub const WOOD_DENSITY_DEFAULT_KG_M3: f64 = 700.0;

/// Least mass a rigid body has, kilograms: a gram.
pub const BODY_MASS_MIN_KG: f64 = 0.001;
/// Most mass a rigid body has, kilograms: a million tonnes, a loaded ship.
pub const BODY_MASS_MAX_KG: f64 = 1.0e9;
/// Most friction a rigid body's component names (rubber on dry concrete is about 1.2).
pub const BODY_FRICTION_MAX: f64 = 2.0;
/// Farthest a rigid body's `centre_of_mass_offset_m` moves its centre of mass along one of
/// its own axes, metres: half the length of the largest ship.
pub const BODY_CENTRE_OFFSET_MAX_M: f64 = 100.0;
/// Farthest the centre of mass a `centre_of_mass_offset_m` asks for may lie outside the box
/// around the body's colliders, metres, along each of the body's own axes: room for a keel or
/// a ballast below the floor, and no more. Beyond it the simulation refuses the body: a
/// centre of mass far outside what collides turns every contact into a lever.
pub const BODY_CENTRE_BEYOND_BOUNDS_MAX_M: f64 = 1.0;

/// Fewest voxels along the longest side of a mesh that a `decomposed` collider finds the
/// convex parts of a body on ([`crate::decompose`]).
pub const DECOMPOSE_RESOLUTION_MIN: u32 = 8;
/// Most voxels along the longest side of a mesh that a decomposition is made on: a grid of at
/// most 66 by 66 by 66 over the box around the mesh, found in about a second at the most.
pub const DECOMPOSE_RESOLUTION_MAX: u32 = 64;
/// Voxels along the longest side of a mesh that a decomposition is made on when its model
/// names none: on a crate of 2 m a voxel is 6 cm, fine enough to tell a wall a hand's width
/// thick, and its parts are found in milliseconds.
pub const DECOMPOSE_RESOLUTION: u32 = 32;
/// Most convex parts a mesh is split into, whether its model names the cap or not. The
/// splitting tree is cut until a part is nearly convex, in as many leaves as this allows for
/// twice over; over the cap, the smallest part is merged into the neighbour it fits best.
pub const DECOMPOSE_PARTS_MAX: u32 = 32;
/// Most convex parts a mesh is split into when its model names no cap: a chair, a crate or an
/// L-shaped beam are a few parts each, and a body carries one collider for every part.
pub const DECOMPOSE_MAX_PARTS: u32 = 8;
/// Most triangles a mesh may have to be split into convex parts: a quarter of the most a
/// collision mesh holds ([`crate::trimesh::MAX_MESH_TRIANGLES`]). The voxeliser walks the
/// voxels under every triangle's box, and a decomposition is made while a world command
/// waits. A mesh with more is refused with a sentence that names it: it then collides as its
/// box.
pub const DECOMPOSE_TRIANGLES_MAX: usize = crate::trimesh::MAX_MESH_TRIANGLES / 4;

/// How far the length of a joint's axis may be from 1 (a unit vector to within a millionth:
/// what rounding a few decimals leaves).
pub const JOINT_AXIS_UNIT_ERROR: f64 = 1.0e-6;
/// Largest angle a joint's limit or a hinge's cone names, degrees: a full turn either way, so
/// a range may sit anywhere on the circle but is never wider than one.
pub const JOINT_LIMIT_MAX_DEG: f64 = 360.0;
/// Largest cone of a ball joint, degrees: a half turn, which is no limit at all (a swing
/// cannot be wider than that).
pub const JOINT_CONE_MAX_DEG: f64 = 180.0;
/// Fastest a joint's motor turns, degrees per second: a quarter turn in one tick, as fast as
/// a body is given ([`crate`]'s physics refuses more).
pub const JOINT_MOTOR_SPEED_MAX_DPS: f64 = 2700.0;
/// Most torque a joint's motor applies, newton-metres.
pub const JOINT_MOTOR_TORQUE_MAX_NM: f64 = 1.0e9;
/// Fastest an actuator of a slider moves, metres per second: the motor's quarter turn in a
/// tick on a circle of a metre's radius, rounded up.
pub const JOINT_ACTUATOR_SPEED_MAX_MPS: f64 = 50.0;
/// Most force an actuator of a slider applies, newtons: the most a vehicle's engine gives.
pub const JOINT_ACTUATOR_FORCE_MAX_N: f64 = 1.0e8;
/// Within how many seconds an actuator that is given no acceleration of its own comes up to
/// its speed: its acceleration is then twice its speed, in degrees (metres) per second
/// squared. The speed asked of it changes by that much each tick, up and down alike, so
/// nothing it drives is started or stopped in a tick (2026-12-21, `docs/decisions.md`).
pub const ACTUATOR_RAMP_S: f64 = 0.5;
/// Most acceleration of a hinge's actuator, degrees per second squared: its top speed in one
/// tick of the simulation (a sixtieth of a second), which is no ramp at all.
pub const JOINT_ACTUATOR_ACCEL_MAX_DPS2: f64 = 60.0 * JOINT_MOTOR_SPEED_MAX_DPS;
/// Most acceleration of a slider's actuator, metres per second squared: as the hinge's.
pub const JOINT_ACTUATOR_ACCEL_MAX_MPS2: f64 = 60.0 * JOINT_ACTUATOR_SPEED_MAX_MPS;
/// Least distance between the two ends of a tool's cutting edge, metres: a hand spade's
/// edge is 0.2 m (`docs/design/soil.md`, *Tools*).
pub const TOOL_EDGE_MIN_M: f64 = 0.05;
/// Most distance between the two ends of a tool's cutting edge, metres: the bucket of the
/// largest mining shovel is 5 m wide.
pub const TOOL_EDGE_MAX_M: f64 = 16.0;
/// What a bucket holds when its `capacity_m3` is left out, cubic metres: the bucket of a
/// 20 t excavator, 1.2 m wide.
pub const TOOL_CAPACITY_DEFAULT_M3: f64 = 1.0;
/// Most a bucket holds, cubic metres.
pub const TOOL_CAPACITY_MAX_M3: f64 = 1.0e4;
/// The tilt a bucket dumps past when its `dump_deg` is left out: degrees from upright
/// between the bucket's own up and the world's.
pub const TOOL_DUMP_DEG_DEFAULT: f64 = 100.0;
/// The tilt a body (`tool` of kind `body`) tips past when its `dump_deg` is left out: the
/// angle of repose of `earth`, the soil of ground no other soil names, for a bed tipped past
/// a heap's own slope lets its load go.
pub const TOOL_BODY_TIP_DEG_DEFAULT: f64 = 35.0;
/// Largest tilt a bucket dumps past, degrees: a half turn, upside down.
pub const TOOL_DUMP_DEG_MAX: f64 = 180.0;
/// How high the walls of a bucket or a body stand at most when `wall_m` is set, metres: the
/// walls of the largest hopper; a truck bed's stand a twentieth of it.
pub const TOOL_WALL_MAX_M: f64 = 20.0;
/// Most tools in one world: entities with a `tool` component. Each reads its chain of joints
/// and the ground under its edge every tick it moves; a body reads where it stands.
pub const MAX_TOOLS: usize = 1_024;
/// Most controls a seat lists (`Seat::controls`): one per actuator a hand reaches.
pub const SEAT_CONTROLS_MAX: usize = 16;
/// Most joints an actuator's chain of holders may count, from the actuator up to the body it
/// hangs from: a tool on a tool on a machine, a dozen times over.
pub const ACTUATOR_CHAIN_MAX: usize = 32;

/// Most wheels a vehicle has (`docs/design/physics.md`, *Vehicles*): each is a shape cast
/// the physics makes every tick.
pub const VEHICLE_WHEELS_MAX: usize = 32;
/// The radius of a wheel whose component gives none, metres (a car's wheel).
pub const WHEEL_RADIUS_DEFAULT_M: f64 = 0.35;
/// Least radius of a wheel, metres (a toy cart's).
pub const WHEEL_RADIUS_MIN_M: f64 = 0.01;
/// Largest radius of a wheel, metres.
pub const WHEEL_RADIUS_MAX_M: f64 = 50.0;
/// The rest length of a suspension whose component gives none, metres.
pub const WHEEL_SUSPENSION_DEFAULT_M: f64 = 0.3;
/// Least rest length of a suspension, metres: a spring needs travel to work in (a rigid
/// wheel is a short, stiff one).
pub const WHEEL_SUSPENSION_MIN_M: f64 = 0.01;
/// Largest rest length of a suspension, metres.
pub const WHEEL_SUSPENSION_MAX_M: f64 = 50.0;
/// The stiffness of a spring whose component gives none: the force per metre of compression
/// for each kilogram of the body (a car of four wheels then sags 8 cm).
pub const WHEEL_STIFFNESS_DEFAULT: f64 = 30.0;
/// Largest stiffness of a spring, the same units: on four wheels a ride frequency of about
/// 20 Hz, a kart without suspension. The spring is stepped in the wheel's substeps
/// (`docs/design/vehicle-dynamics.md`, *Principles*), so a stiff spring no longer rings; the
/// physics refuses one too stiff for its wheel's mass or its corner's share of the body at
/// the vehicle's `wheel_substeps`, by name (`gamecraft-sim`).
pub const WHEEL_STIFFNESS_MAX: f64 = 10_000.0;
/// The damping of a spring whose component gives none: the force per metre per second for
/// each kilogram of the body (about half of critical for the default spring).
pub const WHEEL_DAMPING_DEFAULT: f64 = 5.0;
/// Largest damping of a spring, the same units: over twice critical for the stiffest spring
/// on four wheels, a vehicle that does not bounce at all. As with the stiffness, the physics
/// refuses a damper too strong for the mass it acts on.
pub const WHEEL_DAMPING_MAX: f64 = 500.0;
/// The spring's stiffness in newtons per metre when a wheel gives `spring_n_per_m`, above 0
/// and at most this (`design/vehicle-dynamics.md`, *Step 1*).
pub const WHEEL_SPRING_MAX_N_PER_M: f64 = 1.0e8;
/// Largest damping of a strut, in bump or in rebound, newtons per metre per second.
pub const WHEEL_DAMPER_MAX_N_S_PER_M: f64 = 1.0e6;
/// How far the last of a strut's compression travel is taken by its bump stop, metres, when
/// a wheel gives `bump_stop_m`: a progressive spring over the last 5 cm.
pub const WHEEL_BUMP_STOP_DEFAULT_M: f64 = 0.05;
/// The mass of a wheel and its tyre, kilograms, when a wheel has a tyre and gives no
/// `wheel_mass_kg`: a car's wheel with its tyre.
pub const WHEEL_MASS_DEFAULT_KG: f64 = 35.0;
/// Least mass of a wheel with a tyre, kilograms: the physics refuses a lighter one whose
/// springs would ring at the vehicle's substeps.
pub const WHEEL_MASS_MIN_KG: f64 = 1.0;
/// Largest mass of a wheel, kilograms.
pub const WHEEL_MASS_MAX_KG: f64 = 2000.0;
/// The tyre's inflation pressure, kilopascals, when a wheel has a tyre and gives none: a
/// car tyre on the road. Zero is flat: the carcass still carries something.
pub const TYRE_PRESSURE_DEFAULT_KPA: f64 = 220.0;
/// Largest tyre pressure, kilopascals.
pub const TYRE_PRESSURE_MAX_KPA: f64 = 1500.0;
/// The tyre's section width, metres, when a wheel has a tyre and gives none (a 205 tyre).
pub const TYRE_WIDTH_DEFAULT_M: f64 = 0.205;
/// Least section width of a tyre, metres.
pub const TYRE_WIDTH_MIN_M: f64 = 0.05;
/// Largest section width of a tyre, metres.
pub const TYRE_WIDTH_MAX_M: f64 = 2.0;
/// The tyre's sidewall height, metres, when a wheel has a tyre and gives none (the 60 of a
/// 205/60 tyre).
pub const TYRE_SIDEWALL_DEFAULT_M: f64 = 0.123;
/// Least sidewall height of a tyre, metres.
pub const TYRE_SIDEWALL_MIN_M: f64 = 0.02;
/// Largest sidewall height of a tyre, metres (and always below the wheel's radius).
pub const TYRE_SIDEWALL_MAX_M: f64 = 1.0;
/// The tyre's own damping, newtons per metre per second, when a wheel has a tyre and gives
/// none: small, as a tyre's is.
pub const TYRE_DAMPING_DEFAULT_N_S_PER_M: f64 = 200.0;
/// Largest damping of a tyre, newtons per metre per second.
pub const TYRE_DAMPING_MAX_N_S_PER_M: f64 = 5000.0;
/// The peak of a tyre's friction against the ground, in either direction, as a share of its
/// load at the reference load, when a wheel gives none (`docs/design/vehicle-dynamics.md`,
/// *Step 2*): a road tyre on dry asphalt.
pub const TYRE_PEAK_FRICTION_DEFAULT: f64 = 1.0;
/// Least peak friction of a tyre: a weaker one slides over everything.
pub const TYRE_PEAK_FRICTION_MIN: f64 = 0.01;
/// Largest peak friction of a tyre.
pub const TYRE_PEAK_FRICTION_MAX: f64 = 5.0;
/// How much a tyre's friction falls as its load grows, when a wheel gives none: the share of
/// its peak lost for each unit of relative load over the reference load (twice the load, a
/// tenth less grip).
pub const TYRE_LOAD_SENSITIVITY_DEFAULT: f64 = 0.1;
/// Largest load sensitivity of a tyre, the same share.
pub const TYRE_LOAD_SENSITIVITY_MAX: f64 = 1.0;
/// The load a tyre's grip numbers are given at, newtons, when a wheel gives none: about the
/// static load of the default car's wheel and a third more.
pub const TYRE_REFERENCE_LOAD_DEFAULT_N: f64 = 4000.0;
/// Least reference load of a tyre, newtons.
pub const TYRE_REFERENCE_LOAD_MIN_N: f64 = 100.0;
/// Largest reference load of a tyre, newtons.
pub const TYRE_REFERENCE_LOAD_MAX_N: f64 = 1.0e6;
/// How hard a tyre resists slipping sideways at small slip angles, newtons per radian at the
/// reference load, when a wheel gives none: a fifth of its load for each degree.
pub const TYRE_CORNERING_STIFFNESS_DEFAULT_N_PER_RAD: f64 = 46_000.0;
/// Least cornering stiffness of a tyre, the same units.
pub const TYRE_CORNERING_STIFFNESS_MIN_N_PER_RAD: f64 = 100.0;
/// Largest cornering stiffness of a tyre, the same units.
pub const TYRE_CORNERING_STIFFNESS_MAX_N_PER_RAD: f64 = 1.0e7;
/// How hard a tyre resists slipping lengthways at small slip ratios, for each newton of its
/// load, when a wheel gives none.
pub const TYRE_SLIP_STIFFNESS_DEFAULT: f64 = 20.0;
/// Least longitudinal slip stiffness of a tyre, the same share.
pub const TYRE_SLIP_STIFFNESS_MIN: f64 = 0.1;
/// Largest longitudinal slip stiffness of a tyre, the same share.
pub const TYRE_SLIP_STIFFNESS_MAX: f64 = 500.0;
/// How far a tyre rolls before its sideways force follows a new slip, metres, when a wheel
/// gives none: of the order of the wheel's radius.
pub const TYRE_RELAXATION_LENGTH_DEFAULT_M: f64 = 0.2;
/// Least relaxation length of a tyre, metres.
pub const TYRE_RELAXATION_LENGTH_MIN_M: f64 = 0.01;
/// Largest relaxation length of a tyre, metres.
pub const TYRE_RELAXATION_LENGTH_MAX_M: f64 = 5.0;
/// How far behind the centre of its contact a tyre's sideways force acts while it hardly
/// slides, its pneumatic trail, as a share of its wheel's radius when a wheel gives none: the
/// eighth, 2.8 cm on the default wheel (the size is an estimate of this repository, of the
/// order public references give a road tyre; the fall of the trail with the slip is Milliken
/// and Milliken's, 1995, ch. 2, *Aligning torque and pneumatic trail*). The trail gives a
/// steering wheel its self-aligning moment.
pub const TYRE_PNEUMATIC_TRAIL_SHARE: f64 = 0.08;
/// Least pneumatic trail of a tyre, metres: none, a tyre whose sideways force acts at the
/// centre of its contact and whose steering does not align itself.
pub const TYRE_PNEUMATIC_TRAIL_MIN_M: f64 = 0.0;
/// Largest pneumatic trail of a tyre, metres.
pub const TYRE_PNEUMATIC_TRAIL_MAX_M: f64 = 5.0;
/// The shape of a tyre's sideways force curve (the `C` of the Magic Formula), when a wheel
/// gives none: how far the force has fallen once the tyre slides sideways.
pub const TYRE_LATERAL_SHAPE_DEFAULT: f64 = 1.3;
/// The shape of a tyre's lengthways force curve, the same way.
pub const TYRE_LONGITUDINAL_SHAPE_DEFAULT: f64 = 1.65;
/// Least shape of a tyre's force curve: at 1 the force never falls past its peak.
pub const TYRE_SHAPE_MIN: f64 = 1.0;
/// Largest shape of a tyre's force curve.
pub const TYRE_SHAPE_MAX: f64 = 2.0;
/// The curvature of a tyre's force curves near their peak (the `E` of the Magic Formula),
/// when a wheel gives none.
pub const TYRE_CURVATURE_DEFAULT: f64 = 0.0;
/// Least curvature of a tyre's force curve.
pub const TYRE_CURVATURE_MIN: f64 = -5.0;
/// Largest curvature of a tyre's force curve: above 1 the curve gets a second bend past its
/// peak.
pub const TYRE_CURVATURE_MAX: f64 = 0.9;
/// The wheel substeps a vehicle runs in a tick when its component gives none: 480 Hz at
/// the engine's 60 Hz.
pub const VEHICLE_WHEEL_SUBSTEPS_DEFAULT: u32 = 8;
/// Most wheel substeps a vehicle runs in a tick.
pub const VEHICLE_WHEEL_SUBSTEPS_MAX: u32 = 32;
/// Largest rate of an anti-roll bar, newtons per metre of travel difference.
pub const ANTI_ROLL_MAX_N_PER_M: f64 = 1.0e8;
/// The grip of a tyre whose component gives none: the most friction impulse for each unit of
/// suspension impulse (the library's own default, a road tyre that hardly slides).
pub const WHEEL_FRICTION_SLIP_DEFAULT: f64 = 10.5;
/// Largest grip of a tyre, the same share.
pub const WHEEL_FRICTION_SLIP_MAX: f64 = 100.0;
/// The lock of a steering wheel whose component gives none, degrees.
pub const VEHICLE_MAX_STEER_DEFAULT_DEG: f64 = 45.0;
/// Largest lock of a steering wheel, degrees: sideways.
pub const VEHICLE_MAX_STEER_LIMIT_DEG: f64 = 90.0;
/// The engine force of a vehicle whose component gives none, newtons (a small car).
pub const VEHICLE_ENGINE_FORCE_DEFAULT_N: f64 = 5000.0;
/// The brake force of a vehicle whose component gives none, newtons.
pub const VEHICLE_BRAKE_FORCE_DEFAULT_N: f64 = 10000.0;
/// Largest engine force or brake force of a vehicle, newtons.
pub const VEHICLE_FORCE_MAX_N: f64 = 1.0e8;
/// The rolling resistance of a vehicle whose component gives none: the share of its weight
/// that holds it back while its wheels are on the ground (a car tyre on asphalt).
pub const VEHICLE_ROLLING_RESISTANCE_DEFAULT: f64 = 0.015;
/// The drag of a vehicle whose component gives none, newtons per (m/s)^2 (a car's air).
pub const VEHICLE_DRAG_DEFAULT: f64 = 0.5;
/// Largest drag of a vehicle, the same units.
pub const VEHICLE_DRAG_MAX: f64 = 1.0e4;
/// Most seats a vehicle has (`docs/design/physics.md`, *Seats*): each is a place a character
/// sits while the vehicle moves.
pub const VEHICLE_SEATS_MAX: usize = 16;
/// How far from a seat a character enters it, metres, when the vehicle's component gives no
/// reach: the distance from the character to the seat's place.
pub const VEHICLE_ENTER_REACH_DEFAULT_M: f64 = 3.0;
/// Largest reach of a vehicle's seats, metres (as far as an interactable's).
pub const VEHICLE_ENTER_REACH_MAX_M: f64 = INTERACT_REACH_MAX_M;
/// The prompt a vehicle shows when its component gives none, while a character reaches a
/// free seat of it.
pub const VEHICLE_ENTER_PROMPT_DEFAULT: &str = "Get in";
/// Least rate at which a steering wheel turns towards the angle asked of it (`steering`),
/// degrees of road wheel per second.
pub const STEER_RATE_MIN_DPS: f64 = 1.0;
/// Largest rate of the steering wheels, the same units: a full turn of a steering wheel in
/// a quarter of a second.
pub const STEER_RATE_MAX_DPS: f64 = 720.0;
/// The speed at which a vehicle's steering wheels turn half as fast as at a standstill, m/s,
/// when its `steering` block gives none: a slow urban pace.
pub const STEER_HALF_RATE_DEFAULT_MPS: f64 = 10.0;
/// Least speed that halves the steering rate, m/s.
pub const STEER_HALF_RATE_MIN_MPS: f64 = 0.5;
/// Largest speed that halves the steering rate, m/s.
pub const STEER_HALF_RATE_MAX_MPS: f64 = 100.0;
/// The inertia of a steering about the steering wheels' axes, kilograms times metres
/// squared, when its block gives none: two of the default wheels, each a disc about the axis
/// through its centre (half its mass over its radius squared). It is what the tyres'
/// self-aligning moment has to turn when the driver lets go of the steering.
pub const STEER_INERTIA_DEFAULT_KG_M2: f64 =
    WHEEL_MASS_DEFAULT_KG * WHEEL_RADIUS_DEFAULT_M * WHEEL_RADIUS_DEFAULT_M;
/// Least inertia of a steering, the same units.
pub const STEER_INERTIA_MIN_KG_M2: f64 = 0.05;
/// Largest inertia of a steering, the same units.
pub const STEER_INERTIA_MAX_KG_M2: f64 = 1000.0;
/// The damping of a steering about the steering wheels' axes, newton-metre-seconds (its
/// moment for each radian per second), when its block gives none: about critical for the
/// default car, whose two front tyres turn the steering back with 2.5 kN·m per radian on
/// the inertia above (205).
pub const STEER_DAMPING_DEFAULT_NM_S: f64 = 200.0;
/// Least damping of a steering, the same units: none, a steering that weaves.
pub const STEER_DAMPING_MIN_NM_S: f64 = 0.0;
/// Largest damping of a steering, the same units.
pub const STEER_DAMPING_MAX_NM_S: f64 = 1.0e5;
/// The length of a band on the ground, metres, when a `tracks` block gives none: a band of
/// a twenty-tonne machine (`docs/design/vehicle-dynamics.md`, *Tracks*).
pub const TRACK_LENGTH_DEFAULT_M: f64 = 4.0;
/// Least length of a band, metres.
pub const TRACK_LENGTH_MIN_M: f64 = 0.2;
/// Largest length of a band, metres.
pub const TRACK_LENGTH_MAX_M: f64 = 20.0;
/// The width of a band, metres, when its block gives none.
pub const TRACK_WIDTH_DEFAULT_M: f64 = 0.4;
/// Least width of a band, metres.
pub const TRACK_WIDTH_MIN_M: f64 = 0.05;
/// Largest width of a band, metres.
pub const TRACK_WIDTH_MAX_M: f64 = 2.0;
/// The radius of the sprocket a band runs on, metres, when its block gives none: the band's
/// speed over the ground is the sprocket's turn times it.
pub const TRACK_SPROCKET_RADIUS_DEFAULT_M: f64 = 0.25;
/// Least radius of a sprocket, metres.
pub const TRACK_SPROCKET_RADIUS_MIN_M: f64 = 0.02;
/// Largest radius of a sprocket, metres.
pub const TRACK_SPROCKET_RADIUS_MAX_M: f64 = 2.0;
/// The peak friction of a band on the ground, as a share of its load, when its block gives
/// none: between a steel shoe and a rubber pad on firm ground, an estimate within what the
/// literature gives for tracks (Wong, *Theory of Ground Vehicles*, 2008, chapter 6).
pub const TRACK_PEAK_FRICTION_DEFAULT: f64 = 0.8;
/// Least peak friction of a band.
pub const TRACK_PEAK_FRICTION_MIN: f64 = 0.01;
/// Largest peak friction of a band.
pub const TRACK_PEAK_FRICTION_MAX: f64 = 5.0;
/// How far a band must slide over the ground before its grip is whole, metres, when its
/// block gives none: the shear displacement of the terramechanics at full strength, a few
/// millimetres on firm ground (the band's own give and the grousers' bite), where a soil
/// shears over centimetres. A band this stiff holds half its turning moment within a tenth
/// of a degree.
pub const TRACK_SHEAR_DEFAULT_M: f64 = 0.002;
/// Least shear displacement of a band, metres.
pub const TRACK_SHEAR_MIN_M: f64 = 0.0001;
/// Largest shear displacement of a band, metres.
pub const TRACK_SHEAR_MAX_M: f64 = 0.05;
/// How far a band rolls before its shear follows a new slip, metres, when its block gives
/// none: with the shear displacement above it is Wong's thrust-slip curve of a band on a
/// firm loam (the soil's shear deformation parameter, 2.8 cm over a 4.2 m band).
pub const TRACK_RELAXATION_LENGTH_DEFAULT_M: f64 = 0.3;
/// Least relaxation length of a band, metres.
pub const TRACK_RELAXATION_LENGTH_MIN_M: f64 = 0.01;
/// Largest relaxation length of a band, metres.
pub const TRACK_RELAXATION_LENGTH_MAX_M: f64 = 5.0;
/// Most points an engine's torque curve has (`docs/design/vehicle-dynamics.md`, *Step 3*).
pub const ENGINE_CURVE_POINTS_MAX: usize = 32;
/// Least engine speed a torque curve names, rpm.
pub const ENGINE_RPM_MIN: f64 = 100.0;
/// Largest engine speed a torque curve, the idle or the limiter names, rpm.
pub const ENGINE_RPM_MAX: f64 = 20_000.0;
/// Largest torque an engine gives at any speed, newton-metres.
pub const ENGINE_TORQUE_MAX_NM: f64 = 1.0e4;
/// The flywheel's inertia when a vehicle's engine gives none, kilograms times metres
/// squared: a four-cylinder car engine with its flywheel.
pub const ENGINE_INERTIA_DEFAULT_KG_M2: f64 = 0.2;
/// Least inertia of an engine and its flywheel.
pub const ENGINE_INERTIA_MIN_KG_M2: f64 = 0.01;
/// Largest inertia of an engine and its flywheel: a large truck engine's.
pub const ENGINE_INERTIA_MAX_KG_M2: f64 = 20.0;
/// The engine's braking torque at a closed throttle at the limiter, newton-metres, when the
/// engine gives none: nothing at idle, this at the limiter, linear between.
pub const ENGINE_BRAKING_DEFAULT_NM: f64 = 40.0;
/// Largest engine braking torque, newton-metres.
pub const ENGINE_BRAKING_MAX_NM: f64 = 5000.0;
/// The torque a clutch holds when a vehicle's clutch gives none, newton-metres: a car's
/// friction clutch, more than twice the default engine's peak.
pub const CLUTCH_TORQUE_DEFAULT_NM: f64 = 300.0;
/// Least torque a clutch holds, newton-metres.
pub const CLUTCH_TORQUE_MIN_NM: f64 = 1.0;
/// Largest torque a clutch holds, newton-metres.
pub const CLUTCH_TORQUE_MAX_NM: f64 = 1.0e5;
/// The forward gears of a gearbox whose component gives none: a car's five, lowest first.
pub const GEAR_RATIOS_DEFAULT: [f64; 5] = [3.5, 2.0, 1.4, 1.0, 0.8];
/// Most forward gears a gearbox has.
pub const GEARS_MAX: usize = 16;
/// Least ratio of a gear or of the final drive: an overdrive, or a direct drive's shaft.
pub const GEAR_RATIO_MIN: f64 = 0.1;
/// Largest ratio of a gear or of the final drive: a crawler gear behind a truck's axle.
pub const GEAR_RATIO_MAX: f64 = 15.0;
/// The final drive of a gearbox whose component gives none: a car's axle.
pub const FINAL_DRIVE_DEFAULT: f64 = 3.9;
/// How long a gear change takes, seconds, when a gearbox gives none: the clutch opens, the
/// gear engages and the clutch closes again.
pub const SHIFT_TIME_DEFAULT_S: f64 = 0.25;
/// Least time a gear change takes, seconds.
pub const SHIFT_TIME_MIN_S: f64 = 0.05;
/// Largest time a gear change takes, seconds.
pub const SHIFT_TIME_MAX_S: f64 = 2.0;
/// Most driven axles a drivetrain has.
pub const AXLES_MAX: usize = 16;
/// The bias ratio of a limited-slip differential whose component gives none: the most
/// torque it sends to one side is twice what it sends to the other.
pub const DIFF_BIAS_RATIO_DEFAULT: f64 = 2.0;
/// Largest bias ratio of a limited-slip differential.
pub const DIFF_BIAS_RATIO_MAX: f64 = 20.0;
/// The brake torque of a front wheel at `brake` 1 when the component gives none,
/// newton-metres: on a wheel of the default car's radius 0.35 m it is 2571 newtons at the
/// contact, about the share the default `brake_force_n` gives each of four wheels, so an
/// even split locks the default car's rear under a full stop as that does. With the default
/// bias a small car stops from 100 km/h in 0.7 g with its front tyres short of locking and
/// its rear rolling, in gear or out.
pub const BRAKE_TORQUE_DEFAULT_NM: f64 = 900.0;
/// Least brake torque of a wheel, newton-metres.
pub const BRAKE_TORQUE_MIN_NM: f64 = 1.0;
/// Largest brake torque of a wheel, newton-metres.
pub const BRAKE_TORQUE_MAX_NM: f64 = 1.0e5;
/// The share of the brakes' torque the front wheels take when a vehicle's brakes give no
/// bias: 0.65, a small car's. Under a stop the rear axle unloads, so an even split, as
/// `brake_force_n` gives it, locks its tyres first.
pub const BRAKE_BIAS_DEFAULT: f64 = 0.65;
/// The handbrake's torque on each of its wheels as a share of the brakes' `torque_nm` when
/// the component gives none: twice it, enough to lock the rear tyres of a car on dry ground
/// however its rear axle is loaded in a turn, which a handbrake turn needs.
pub const BRAKE_HANDBRAKE_SHARE: f64 = 2.0;
/// Least front share of the brakes' torque: a rear-biased brake would lock its rear first.
pub const BRAKE_BIAS_MIN: f64 = 0.1;
/// Largest front share of the brakes' torque.
pub const BRAKE_BIAS_MAX: f64 = 0.9;
/// The role of a seat the component gives none: a passenger's. `driver` and `gunner` are the
/// other two the engine understands; any other text is a pack's own.
pub const SEAT_ROLE_DEFAULT: &str = "passenger";
/// Most characters in the role of a seat.
pub const SEAT_ROLE_MAX_CHARS: usize = 32;
/// Most hit zones a vehicle has (`docs/design/physics.md`, *Vehicle damage*): each is a
/// part a round can meet, with its armour and its health.
pub const VEHICLE_ZONES_MAX: usize = 32;
/// Most characters in the name of a zone's `part`.
pub const ZONE_PART_MAX_CHARS: usize = 32;
/// Most characters in the name of the model node a zone is.
pub const ZONE_NODE_MAX_CHARS: usize = 128;
/// What a zone of a vehicle is for, as its `part` names it: the engine gives no torque when
/// the `engine` is at no health, a `fuel` tank at no health leaks, and a round that goes
/// through `crew` goes on into the cabin. A zone with a `wheel` is a wheel's tyre whatever its
/// `part`; any other text is a pack's own (shown, understood no further).
pub const ZONE_PARTS: [&str; 3] = [ZONE_PART_ENGINE, ZONE_PART_FUEL, ZONE_PART_CREW];
/// The part of a zone that is the engine.
pub const ZONE_PART_ENGINE: &str = "engine";
/// The part of a zone that is a fuel tank.
pub const ZONE_PART_FUEL: &str = "fuel";
/// The part of a zone that is the cabin, where the crew sits.
pub const ZONE_PART_CREW: &str = "crew";
/// The part of a zone that is a wheel.
pub const ZONE_PART_WHEEL: &str = "wheel";
/// Largest armour of a zone, millimetres of rolled homogeneous armour equivalent: a main
/// battle tank's front is of this order.
pub const ZONE_ARMOUR_MAX_MM: f64 = 1000.0;
/// Below this angle between a round's path and the surface of a zone's armour, degrees, a
/// round bounces off instead of going in, when the zone gives none: a plate met at less than
/// 20 degrees throws a round off (the same rule as a material's `ricochet_deg`).
pub const ZONE_RICOCHET_DEFAULT_DEG: f64 = 20.0;
/// The health of a zone when its component gives none: a rifle round that goes in, at the
/// damage a launcher gives per joule, uses it up.
pub const ZONE_HEALTH_DEFAULT: f64 = 100.0;
/// Largest health of a zone.
pub const ZONE_HEALTH_MAX: f64 = 1.0e6;
/// Most points in the curve of an engine zone's `torque_at_health`: a share of the torque
/// for a share of its health.
pub const ZONE_TORQUE_POINTS_MAX: usize = 16;
/// Below this share of its whole health a wheel's tyre punctures when its zone gives none
/// (`puncture_below`): at any loss of health.
pub const ZONE_PUNCTURE_DEFAULT_BELOW: f64 = 1.0;
/// Each side of a zone's box, metres, at least this and at most this: a part of a vehicle,
/// not a world.
pub const ZONE_BOX_MIN_M: f64 = 0.001;
pub const ZONE_BOX_MAX_M: f64 = 1000.0;
/// How fast a fuel tank at no health leaks when its zone gives none, litres per second (a
/// stated number: six litres a minute, a tank shot through).
pub const FUEL_LEAK_DEFAULT_L_PER_S: f64 = 0.1;
/// Largest leak of a fuel tank, litres per second.
pub const FUEL_LEAK_MAX_L_PER_S: f64 = 100.0;
/// Largest capacity of a fuel tank, litres.
pub const FUEL_CAPACITY_MAX_L: f64 = 1.0e5;
/// Fastest a punctured tyre loses air (`leak_kpa_per_s` of its zone), kilopascals per second:
/// a tyre at the largest pressure empties in a second.
pub const TYRE_LEAK_MAX_KPA_PER_S: f64 = TYRE_PRESSURE_MAX_KPA;
/// Largest penetration of a round's card (`launcher.penetration_mm`), millimetres of rolled
/// homogeneous armour equivalent.
pub const PENETRATION_MAX_MM: f64 = 1000.0;
/// Least and largest reference speed of a round's card (`launcher.penetration_ref_mps`),
/// metres per second.
pub const PENETRATION_REF_MPS_MIN: f64 = 1.0;
pub const PENETRATION_REF_MPS_MAX: f64 = 3000.0;
/// How fast a ring mount's ring turns when its seat's mount gives no rate, degrees per
/// second: a ring turned by hand (`docs/design/physics.md`, *A ring mount*).
pub const MOUNT_TRAVERSE_RATE_DEFAULT_DEG_S: f64 = 30.0;
/// How fast a ring mount's cradle raises and lowers the weapon when it gives no rate,
/// degrees per second.
pub const MOUNT_ELEVATION_RATE_DEFAULT_DEG_S: f64 = 20.0;
/// Largest rate of a ring mount's ring or cradle, degrees per second.
pub const MOUNT_RATE_MAX_DEG_S: f64 = 720.0;
/// How far a ring mount's cradle lowers the weapon when its `elevation` gives no limits,
/// degrees.
pub const MOUNT_ELEVATION_MIN_DEFAULT_DEG: f64 = -10.0;
/// How far a ring mount's cradle raises the weapon when its `elevation` gives no limits,
/// degrees.
pub const MOUNT_ELEVATION_MAX_DEFAULT_DEG: f64 = 60.0;
/// Largest lowering or raising a ring mount's cradle may name, degrees either way (as far as
/// a look tilts).
pub const MOUNT_ELEVATION_DEG: f64 = 89.0;
/// Largest distance of an end of a ring mount's sector from its rest, and the widest the
/// sector may be, degrees: a turn.
pub const MOUNT_SECTOR_DEG: f64 = 360.0;
/// Most engine loops the `sound` block of a vehicle names, each recorded at one engine speed
/// (`docs/design/sound.md`, *Engines*).
pub const ENGINE_LOOPS_MAX: usize = 16;
/// The level at 1 m of a vehicle's engine while it works, when its sound gives none, decibels:
/// a six-litre diesel under load, a metre from its bonnet.
pub const ENGINE_LEVEL_DEFAULT_DB: f64 = 100.0;
/// The level at 1 m of a vehicle's engine while it is overrun or idles, when its sound gives
/// none: about 15 dB under its work.
pub const ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB: f64 = 85.0;
/// The starter's level at 1 m when the sound gives none, decibels.
pub const STARTER_LEVEL_DEFAULT_DB: f64 = 95.0;
/// The level at 1 m of the clunk of a gear change when the sound gives none, decibels.
pub const SHIFT_LEVEL_DEFAULT_DB: f64 = 88.0;
/// How long a vehicle's engine takes from one loop to the next and from its on-load loops to
/// its off-load ones, seconds, when its sound gives none.
pub const ENGINE_FADE_DEFAULT_S: f64 = 0.2;
/// Longest an engine's crossfade takes, seconds.
pub const ENGINE_FADE_MAX_S: f64 = 60.0;
/// How long the starter turns an engine before its loops sound whole, seconds, when the sound
/// gives none.
pub const ENGINE_START_DEFAULT_S: f64 = 1.0;
/// Longest a start takes, seconds.
pub const ENGINE_START_MAX_S: f64 = 10.0;
/// Where an engine sounds from, in the entity's own frame, when its sound gives no `position`:
/// a metre above the base, at the centre.
pub const ENGINE_POSITION_DEFAULT_M: [f64; 3] = [0.0, 1.0, 0.0];
/// The cutoff of a cabin's low-pass when the vehicle's sound gives none, hertz: a closed cab
/// keeps the lows of the engine and the road.
pub const CABIN_LOWPASS_DEFAULT_HZ: f64 = 1500.0;
/// Least cutoff of a cabin's low-pass, hertz.
pub const CABIN_LOWPASS_MIN_HZ: f64 = 20.0;
/// Largest cutoff of a cabin's low-pass, hertz.
pub const CABIN_LOWPASS_MAX_HZ: f64 = 20_000.0;
/// Most tyre loops the `sound` block of a vehicle names.
pub const TYRE_LOOPS_MAX: usize = 16;
/// The speed a tyre loop is whole at, metres per second, when the sound gives none: a car
/// on a country road.
pub const TYRE_FULL_DEFAULT_MPS: f64 = 15.0;
/// Largest speed a tyre loop names, metres per second.
pub const TYRE_FULL_MAX_MPS: f64 = 100.0;
/// The level at 1 m of a tyre loop at its whole speed when the sound gives none, decibels.
pub const TYRE_LEVEL_DEFAULT_DB: f64 = 85.0;
/// Most cut loops the `sound` block of a tool names, each for one soil
/// (`docs/design/sound.md`, *Tools and actuators*).
pub const CUT_LOOPS_MAX: usize = 16;
/// The volume a second a cut loop is whole at, cubic metres, when the sound gives none: a
/// bucket that fills its cubic metre in two seconds.
pub const CUT_FULL_DEFAULT_M3S: f64 = 0.5;
/// Largest volume a second a cut loop names, cubic metres.
pub const CUT_FULL_MAX_M3S: f64 = 100.0;
/// The level at 1 m of a cut loop at its whole rate when the sound gives none, decibels: a
/// cutting edge a metre from the ear.
pub const TOOL_CUT_LEVEL_DEFAULT_DB: f64 = 85.0;
/// The level at 1 m of a dump of one cubic metre when the sound gives none, decibels; ten
/// more per tenfold volume.
pub const TOOL_DUMP_LEVEL_DEFAULT_DB: f64 = 95.0;
/// The level at 1 m of a spill of one cubic metre of heap when the sound gives none,
/// decibels; ten more per tenfold volume.
pub const TOOL_SPILL_LEVEL_DEFAULT_DB: f64 = 90.0;
/// The level at 1 m of an empty tool's scrape when the sound gives none, decibels.
pub const TOOL_SCRAPE_LEVEL_DEFAULT_DB: f64 = 80.0;
/// The level at 1 m of an actuator's flow loop at its rated speed when the sound gives
/// none, decibels: a hydraulic cylinder a metre from the ear.
pub const ACTUATOR_LOOP_LEVEL_DEFAULT_DB: f64 = 85.0;
/// The level at 1 m of an actuator's strain layer at the stall when the sound gives none,
/// decibels.
pub const ACTUATOR_STRAIN_LEVEL_DEFAULT_DB: f64 = 80.0;
/// The share of its limit a drive carries when its strain layer starts, when the sound gives
/// none: under half of it the drive is not straining audibly.
pub const STRAIN_FROM_DEFAULT: f64 = 0.5;
/// The level at 1 m of the clunk of a drive coming to its end stop when the sound gives
/// none, decibels.
pub const END_STOP_LEVEL_DEFAULT_DB: f64 = 95.0;
/// How long an actuator's flow and strain take to follow what the drive does, seconds, when
/// its sound gives none.
pub const ACTUATOR_FADE_DEFAULT_S: f64 = 0.2;
/// Longest an actuator's fade takes, seconds.
pub const ACTUATOR_FADE_MAX_S: f64 = 60.0;

/// Most characters in the name of an action a pack declares (`docs/design/controls.md`, *A
/// pack's own actions*).
pub const MAX_ACTION_NAME_CHARS: usize = 64;

/// Whether `name` is the name of an action a pack declares: 1 to [`MAX_ACTION_NAME_CHARS`]
/// characters, a lowercase letter, then lowercase letters, digits and `_`. The same rule for a
/// controls file, an input's `actions` and a trigger's `action` event.
pub fn is_action_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    let mut len = 1;
    for c in chars {
        len += 1;
        if len > MAX_ACTION_NAME_CHARS
            || !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return false;
        }
    }
    true
}

/// Largest kick of one shot (`launcher.recoil.up_max_mrad` and `side_mrad`), milliradians:
/// about 6 degrees, more than any weapon a character carries kicks once.
pub const RECOIL_MAX_MRAD: f64 = 100.0;
/// How far the sight line of a character sways when its `sway` block gives none, milliradians:
/// standing, crouched and prone (an **estimate**, from the groups a rested shooter prints at
/// 100 m). A block that gives a number replaces it.
pub const SWAY_STAND_MRAD: f64 = 2.0;
pub const SWAY_CROUCH_MRAD: f64 = 1.2;
pub const SWAY_PRONE_MRAD: f64 = 0.5;
/// Largest sway a character's `sway` block may give, milliradians: the widest cone a launcher
/// may disperse over.
pub const SWAY_MAX_MRAD: f64 = DISPERSION_MAX_MRAD;
/// What the sway is multiplied by at most after a run, and over how many seconds it builds up
/// while the run lasts and wears off once it stops, when the `sway` block gives neither (an
/// **estimate**: a sprint's heaving breath).
pub const SWAY_AFTER_RUN: f64 = 2.5;
pub const SWAY_FADE_S: f64 = 10.0;
/// What the sway is multiplied by at the walking speed when the `sway` block gives no `moving`
/// (nothing changes), and the most it may give.
pub const SWAY_MOVING: f64 = 1.0;
pub const SWAY_MOVING_MAX: f64 = 10.0;
/// Largest `character.sway.after_run` and largest `character.sway.fade_s`, seconds.
pub const SWAY_AFTER_RUN_MAX: f64 = 10.0;
pub const SWAY_FADE_MAX_S: f64 = 600.0;
/// The mass of a falling body when its `collapse` block gives none, and the range it may give,
/// kilograms.
pub const COLLAPSE_MASS_KG: f64 = 80.0;
pub const COLLAPSE_MASS_MIN_KG: f64 = 10.0;
pub const COLLAPSE_MASS_MAX_KG: f64 = 300.0;
/// What the momentum of the round that downs a character is multiplied by when its `collapse`
/// block says nothing (nothing changes), and the most it may give.
pub const COLLAPSE_PUSH: f64 = 1.0;
pub const COLLAPSE_PUSH_MAX: f64 = 50.0;
/// The box of a falling body: each side from this to this, metres.
pub const FALL_BOX_MIN_M: f64 = 0.02;
pub const FALL_BOX_MAX_M: f64 = 10.0;
/// How long a fall takes to reach the ground, seconds.
pub const FALL_DOWN_MIN_S: f64 = 0.2;
pub const FALL_DOWN_MAX_S: f64 = 3.0;
/// How high a top a character vaults when its `vault` block gives none (`max_height_m`), and
/// how far ahead it finds the obstacle (`reach_m`), metres: the engine's own numbers
/// (`gamecraft_sim::vault`).
pub const VAULT_HEIGHT_DEFAULT_M: f64 = 1.3;
pub const VAULT_REACH_DEFAULT_M: f64 = 0.8;
/// Smallest and largest `character.vault.max_height_m`, metres: from a knee-high sill to a
/// door's height.
pub const VAULT_HEIGHT_MIN_M: f64 = 0.1;
pub const VAULT_HEIGHT_MAX_M: f64 = 3.0;
/// Smallest and largest `character.vault.reach_m`, metres.
pub const VAULT_REACH_MIN_M: f64 = 0.1;
pub const VAULT_REACH_MAX_M: f64 = 5.0;
/// How far beyond the far side of an obstacle a character looks for standing room to vault
/// **over** it when its `vault` block gives none (`room_beyond_m`), metres: nearer than that,
/// it climbs **onto** the top instead.
pub const VAULT_ROOM_DEFAULT_M: f64 = 1.5;
/// Smallest and largest `character.vault.room_beyond_m`, metres.
pub const VAULT_ROOM_MIN_M: f64 = 0.1;
pub const VAULT_ROOM_MAX_M: f64 = 20.0;
/// Most rules by which a behaviour chooses its launcher's fire mode (`behaviour.select`).
pub const SELECT_RULES_MAX: usize = 4;
