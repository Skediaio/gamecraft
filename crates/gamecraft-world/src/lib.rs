//! The GameCraft world document (layer L1).
//!
//! A [`World`] is the source of truth of a game world: its terrain recipe, its environment
//! (time, sun, weather), how it is seen when it is played ([`View`]: the starting view, whether
//! the third person is allowed, the crosshair), its prefabs, its entities with their components,
//! and its scenario: variables, objectives, timers and triggers whose actions are commands. It is
//! pure data with serde:
//! [`World::to_json`] and [`World::from_json`] read and write the `.gamecraft` file format,
//! version [`FORMAT_VERSION`], with a stable field and entity order so documents diff and merge.
//! The version lives in the file, not in the world: [`format`] reads it first, brings a
//! document of an older version up step by step and refuses one of a newer version.
//! [`World::validate`] checks every invariant and names the field, the value and the allowed
//! range when one is broken.
//!
//! Derived data is rebuilt from the document, never stored in it: [`Terrain::build`] turns the
//! terrain recipe (its source, then its sculpt and paint edits, [`sculpt`]) into a
//! [`HeightField`] that answers ground height, normal and ray queries over exactly the
//! triangles the renderer draws, with the painted layers' weights; [`Terrain::rebuild`] redoes
//! only the tiles a change touches and [`tiles`] keeps resolved tiles as binary files.
//!
//! A `road` component is a centre line with a width lying on the terrain; its surface is
//! derived ([`Road::drape`]): the footprint clipped against the terrain's triangles and lifted
//! a few centimetres, so it follows the ground exactly ([`road`]). A road with `flatten` levels
//! the ground under it, as a layer derived over the terrain's own field ([`flatten`]):
//! [`World::build_ground`] is the ground of a world, terrain and roads together
//! ([`ground`]).
//!
//! A `model` component names a glTF asset of a pack; the asset's bounding box is derived data
//! that the host computes and hands over with [`World::set_model_bounds`] ([`ModelBounds`]).
//! With the `trimesh` collider the model meets the triangles of its collision meshes, which
//! the host reads from the same file and hands over the same way
//! ([`World::set_model_meshes`]). With the `decomposed` collider a model that moves meets
//! the convex parts of those triangles, which the simulation makes from them and hands back
//! to the world ([`decompose`], [`World::set_model_decompositions`]).
//! Attachments, models mounted on a model's named sockets, are [`attachments`]: a tree on the
//! component, placed by sockets the host measures ([`World::set_model_sockets`]).
//! What a character carries that way is held relative to the eye in a first-person view
//! ([`held`]): how, a model declares in its file and the host measures ([`World::set_model_holds`]).
//! An attachment may declare a view of its own to look through ([`held_view`]): binoculars,
//! a compass; so may an item taken in the hand from a weapon slot ([`Item::held_view`]).
//!
//! A `water` component is an area covered by a flat surface at one level; where it is water and
//! how deep follows from its outline, its level and the ground ([`water`]). A `camera` component
//! is a fixed camera at the entity's position, looking where it faces ([`camera`]).
//!
//! A `cable` component is a tube hanging between two points, each an entity's position plus an
//! offset ([`cable`]); where the ends are follows from those entities, so a cable follows an
//! end that moves.
//!
//! A `nav_link` component is an off-mesh link of the navigation mesh, a ladder or a vault
//! between two points placed the same way ([`nav_link`]); the mesh places it, and a character
//! crosses it because its behaviour walks the mesh.
//!
//! The `swim` block of a `character` component says it swims in deep water: how fast, and how
//! deep its body hangs ([`swim`]); left out, deep water is refused.
//!
//! A `team` component is a squad that acts together, of one side: a leader, its members by id
//! and a spacing, with what a member's knowledge of an enemy is worth to the others and the
//! step of their bounding overwatch ([`team`]); the simulation derives who leads.
//!
//! A road's `markings` are lines of paint on it, each a kind of marking by id: the engine's own
//! general kinds or a pack's, which the host hands over ([`World::set_marking_catalog`]). The
//! paint is derived on the road's surface ([`Road::drape_markings`]) and takes no part in the
//! simulation ([`marking`]).
//!
//! A `decal` component is a flat image lying on a surface: decoration that takes no part in the
//! simulation ([`decal`]).
//!
//! A `glow` component is an emissive quad of its own, a lit window or a lamp that is no model:
//! decoration that takes no part in the simulation too ([`glow`]).
//!
//! An `effect` component is a standing emitter of particles (smoke from a fire, steam from a
//! vent), an emitter as data; what a hit on a material raises is that material's `effect`. The
//! simulation never reads a particle: decoration, drawn by the host ([`effect`]).
//!
//! A 2D game's pictures are data too (`docs/design/sprites.md`): the world's `sheets` table
//! names the images of a pack cut into frames ([`Sheet`]); a `sprite` component is one frame on
//! a quad at its entity's position ([`Sprite`]) and a `tilemap` component a grid of cells each
//! showing a frame, on the ground or upright ([`TileMap`]). Both are decoration the simulation
//! never reads, drawn unlit by the host with VisionCraft's sprites and tile maps.
//!
//! A `door` component is a panel that swings about one of its edges: the entity's solid box
//! `shape` is the panel and its pose the closed one, and while the simulation runs the panel
//! turns about the hinge over `open_s` seconds, open or closed, locked or not
//! ([`door`]).
//!
//! A `material` component says what an entity's surfaces are made of where a projectile meets
//! them, and the world's `materials` table says how hard each is to go through
//! ([`material`]).
//!
//! A `hit_zones` component and a `plates` component say where a round hits a character and
//! what it costs there ([`body`]).
//! A `body` component makes the entity's shape or model a rigid body while a simulation runs:
//! the physics moves it, and every tick its pose is written back into the entity ([`Body`]).
//!
//! Sound is data too ([`Sound`]): a world says how sound travels, what may be heard and what a
//! step and an impact sound like; a launcher says how loud its shot is, a mount how much it
//! silences it (`docs/design/sound.md`). A world without `sound` hears a shot within the
//! launcher's `sound_range_m`, as every world did before.
//!
//! The document's text can be had in pieces, one per entity, and kept up to date for the
//! entities a change touched ([`Text`]); [`World::changes_since`] says which entities those
//! are.
//!
//! No GPU, no files, no clock: everything here is deterministic. Conventions: metres, Y up,
//! the ground plane is x and z, north is -Z and east is +X; an entity's position is its base.

mod ammo;
pub mod attachments;
pub mod audio;
mod bake;
mod barrel;
pub mod bed;
pub mod body;
/// The `breakable` component: what an entity breaks into.
pub mod breaking;
mod burst;
pub mod cable;
pub mod camera;
pub mod collapse;
mod combat;
mod component;
pub mod cooked;
pub mod debug_draw;
pub mod decal;
/// The `decomposed` collider of a model: its settings, and a decomposition made with them
/// ([`decompose`]).
pub mod decompose;
mod deformation;
pub mod door;
pub mod drag;
pub mod drivetrain;
mod effect;
mod entity;
mod environment;
mod error;
/// The felling of a plant: the record its component keeps, and the world's felling settings.
pub mod felling;
pub mod flatten;
pub mod format;
pub mod gear;
mod glow;
pub mod grade;
mod grid_heights;
pub mod ground;
pub mod heightmap;
pub mod held;
pub mod held_rule;
pub mod held_view;
pub mod hull;
mod instance;
pub mod inventory;
pub mod joint;
pub mod jump;
pub mod junction;
pub mod layers;
pub mod limits;
mod load;
pub mod marking;
mod material;
pub mod measured;
pub mod mixer;
mod model;
mod model_measurements;
pub mod named;
mod names;
pub mod nav_link;
pub mod network;
mod placement;
mod prefab;
pub mod prism;
/// The world as a host that streams cells keeps it: a copy holding only some entities.
pub mod resident;
pub mod ring_mount;
pub mod river;
pub mod road;
pub mod runoff;
mod scale;
mod scenario;
pub mod sculpt;
pub mod seat_hands;
mod sides;
pub mod sky;
pub mod soil;
pub mod sound;
mod sprite;
pub mod statemachine;
mod stock;
mod store;
mod stowage;
mod surface;
pub mod sway;
pub mod swim;
pub mod task;
pub mod team;
mod terrain;
pub mod text;
pub mod throw;
mod tilemap;
pub mod tiles;
mod tool;
/// The sound of tools and actuators: the `sound` block of the `tool` component and the
/// `actuator_sound` component (`docs/design/sound.md`, *Tools and actuators*).
pub mod tool_sound;
mod transfer;
pub mod treatment;
pub mod trimesh;
pub mod vault;
pub mod vehicle;
pub mod vehicle_nodes;
/// The `sound` block of the `vehicle` component (`docs/design/sound.md`, *Engines*).
pub mod vehicle_sound;
/// The `tracks` block of the `vehicle` component (`docs/design/vehicle-dynamics.md`,
/// *Tracks*).
pub mod vehicle_tracks;
mod view;
pub mod water;
mod world;
mod world_camera;

/// Where a child stands in its parent's frame, and where that frame puts it: the one maths
/// of the document and of the tick that carries a child ([`place_child`], [`relative`]), so
/// what either writes agrees to the bit.
pub mod hierarchy {
    pub use crate::prefab::{place_child, relative};
}

#[cfg(test)]
mod tests;

pub use ammo::{
    Ammo, AmmoCase, AmmoMeta, AmmoRun, Fires, TRACER_BRIGHTNESS_CD, TRACER_BRIGHTNESS_DEFAULT_CD,
    TRACER_LENGTH_M, TRACER_MIN_WIDTH_PX, TRACER_STREAK_S, TRACER_WIDTH_DEFAULT_M, TRACER_WIDTH_M,
    Tracer, round_at, validate_ammo_refs,
};
pub use attachments::{
    Attachment, AttachmentCollider, BOX_ANGLE_NOISE_DEG, ColliderBox, Factors, LocalFrame,
    MAX_ATTACHMENT_DEPTH, MAX_ATTACHMENTS, MAX_HIDDEN_NODES, MAX_NODE_NAME_CHARS,
    MAX_SOCKET_NAME_CHARS, SOCKET_PREFIX, Socket, Sockets, collider, collider_below, hidden_nodes,
    is_node_name, is_socket_name, list_sockets, place, socket_name_of, visit_colliders,
    visit_colliders_below, walk,
};
pub use audio::{
    AudioEnvironment, AudioZone, AudioZoneShape, ENVIRONMENT_DEFAULT, HDR_RELEASE_DEFAULT_S,
    HDR_WINDOW_DEFAULT_DB, environment_at, environment_outside_zones, is_environment_name,
};
pub use bake::Baked;
pub use barrel::velocity_at_barrel;
pub use bed::Cutter;
pub use body::{
    Body, CarryStyle, DEFAULT_DENSITY_KG_M3, DEFAULT_EVENT_IMPULSE_NS, DEFAULT_FRICTION,
    DEFAULT_RESTITUTION, EVENT_IMPULSE_MAX_NS, HitZone, HitZones, Ischaemia, Limb,
    PLATE_SIDE_EPSILON, Plate, PlateBand, PlateFacing, PlateSides, Plates, Reperfusion,
};
pub use breaking::Breakable;
pub use burst::{
    AMBIENT_KPA, ARM_MAX_M, BURST_CHARGE_MAX_KG, BURST_END_MAX_M, BURST_FRAGMENTS_MAX,
    BY_SURFACE_MAX, Burst, BurstSound, BySurface, FUZE_MAX_S, Fragments, Fuze, Impact, Pressure,
    SURFACE_BODY, SurfaceSays,
};
pub use cable::{Cable, PlacedCable};
pub use camera::{CAMERA_FOV_DEFAULT_DEG, Camera};
pub use collapse::{BodySide, ClipFall, Collapse, CollapseStyle, FallStance, Lies, LiesOn};
pub use combat::{
    Alertness, Behaviour, BehaviourMode, DEFAULT_CALM_S, DEFAULT_CLOSE_FIGHT_M,
    DEFAULT_CONCEALED_FIRE_RANGE_M, DEFAULT_COVER_TRIES, DEFAULT_WARY_S, DEFAULT_WOUNDED_BELOW,
    DROPS_ON, Drops, Ejects, FireMode, Fragmentation, Health, Incapacitation, Launcher,
    MAX_GRAPH_ID_CHARS, MAX_QUEUED_ORDERS, OWN_BEHAVIOUR_GRAPH, Part, PartRole, PartStates, Parts,
    Penetration, QueuedOrder, Recoil, Rest, RestStance, Select, SelectorPart, TOP_ROUND_NODE,
    TOP_ROUND_VARIANT_PREFIX, WalkStyle, WeaponSlot, Weapons, is_event_name,
};
pub use component::{
    Character, Component, Interactable, Light, Plant, Shape, ShapeCollider, ShapeKind, Tags, Zone,
    ZoneShape, cone_solid_angle,
};
pub use decal::{Decal, DecalBlend, TEXTURE_STORE_DIR};
pub use decompose::{Decompose, ModelDecomposition};
pub use deformation::{Deformation, RutCell};
pub use door::{
    Disc, Door, DoorPose, DoorRefusal, DoorWant, Hinge, Panel, check_move, sweep_meets,
    sweep_meets_from, within_reach, within_reach_from,
};
pub use drag::Drag;
pub use drivetrain::{
    Axle, Brakes, Clutch, Differential, DifferentialKind, Drivetrain, Engine, Gearbox, GearboxMode,
    TORQUE_CURVE_DEFAULT, TorquePoint,
};
pub use effect::{
    Blend, EFFECT_PRESET_ENGINE, Effect, EffectPreset, Emission, Emitter, EmitterShape, PRESETS,
    ParticleSprite, is_preset_id, preset, preset_names,
};
pub use entity::{Entity, EntityDraft, EntityId, MAX_LAYER_CHARS, is_layer_name};
pub use environment::{
    DEFAULT_DRYING_RATE_PER_S, DEFAULT_WETTING_RATE_PER_S, Environment, MoonPosition,
    STANDARD_TEMPERATURE_C, SunPosition,
};
pub use error::WorldError;
pub use felling::{Felled, Felling};
pub use flatten::{FlattenStats, Flattener, ProfileStation, RetainingWall, RoadProfileRead};
pub use format::ENGINE_VERSION;
pub use glow::{Glow, Interior};
pub use grid_heights::GridHeights;
pub use ground::Ground;
pub use heightmap::{
    Heightmap, TILE_CELLS as HEIGHTMAP_TILE_CELLS, TILE_SAMPLES as HEIGHTMAP_TILE_SAMPLES,
};
pub use held::{
    DEFAULT_EYE_RELIEF_M, DEFAULT_HIP_DEG, DEFAULT_HIP_M, DEFAULT_SIGHT_M, EYE_RELIEF_MAX_M,
    EYE_RELIEF_MIN_M, EYEPIECE_DIAMETER_MAX_M, EYEPIECE_DIAMETER_MIN_M, FOCUS_STEADY_MAX,
    FOCUS_STEADY_MIN, FOCUS_ZOOM_DEFAULT, FOCUS_ZOOM_MAX, FOCUS_ZOOM_MIN, Focus, HeldModel,
    HeldModels, Hold, LENS_FIELD_OF_VIEW_MAX_DEG, LENS_FIELD_OF_VIEW_MIN_DEG,
    LENS_MAGNIFICATION_MAX, LENS_MAGNIFICATION_MIN, Lens, MAX_HIP_DEG, MAX_HOLD_OFFSET_M,
};
pub use held_rule::{HELD_AFTER_S_DEFAULT, HELD_TRIES_DEFAULT, HeldRule};
pub use held_view::{
    BitmapFont, DEFAULT_RAISE_S, DEFAULT_SETTLE_S, DEFAULT_TEXT_FORMAT, FOV_MAX_DEG, FOV_MIN_DEG,
    HeldView, MAX_READOUTS, MILS_PER_TURN, Needle, Readout, ReadoutValue, TurnsWith, ZOOM_MAX,
    ZOOM_MIN, format_of, views_of,
};
pub use hull::{
    ConvexHull, HULL_PLANE_TOLERANCE, HullError, MAX_HULL_FACES, MAX_HULL_POINTS, MAX_HULL_STEPS,
    MAX_HULL_VERTICES,
};
pub use instance::ChildEdit;
pub use inventory::{
    AcceptRule, Container, Feed, ITEM_BOX_MAX_M, ITEM_BOX_MIN_M, Item, ItemHold, Lootable,
    Magazine, NESTING_MAX, ReloadEmpty, Slot, Stock, expand_pattern, is_tag, item_collider,
};
pub use joint::{Joint, JointKind, JointMotor};
pub use jump::Jump;
pub use junction::RoadJunction;
pub use layers::{
    Collision, DEFAULT_LAYER, EVERY_LAYER, LOOSE_PASS_OVER_DEFAULT_KG, LOOSE_PASS_OVER_MAX_KG,
    LayerMasks, LayerTable, Layers, LooseItems, MAX_COLLIDES_WITH, MAX_LAYER_NAME_CHARS,
    MAX_LAYERS, is_collision_layer,
};
pub use limits::WOOD_DENSITY_DEFAULT_KG_M3;
pub use limits::is_action_name;
pub use load::SoilLoad;
pub use marking::{
    DEFAULT_MARKING_EDGE_IN_M, DEFAULT_MARKING_WIDTH_M, MarkingFrom, MarkingKind, MarkingPaint,
    MarkingPattern, MarkingWear, RoadMarking, default_marking_kinds, lateral_place,
    validate_marking_kinds,
};
pub use material::{
    MadeOf, Material, MaterialUsers, Spall, UnknownMaterial, Wear, is_material_name,
    validate_material_catalog,
};
pub use measured::{
    Measure, Measured, measured_bytes_compared, measured_bytes_written, world_copies,
};
pub use mixer::{
    Audio, BUILTIN_BUSES, BUS_EFFECTS, BUS_MASTER, BUS_MUSIC, BUS_UI, BUS_VOICE, Bus, DUCK_MIN_DB,
    DUCK_TIME_MAX_S, Duck, EMPTY_AUDIO, MAX_BUS_DEPTH, MAX_BUSES, MAX_DUCKS, MAX_NAME_CHARS,
    MAX_TRACK_FILES, MAX_TRACKS, Track, VOLUME_MAX_DB, VOLUME_MIN_DB, crossfade, fade_db,
    gain_of_db, is_bus_name, is_sample_path,
};
pub use model::{
    EMISSIVE_STRENGTH_MAX, Emissive, IMAGE_EXTENSIONS, MAX_ASSET_PATH_CHARS, MAX_CLIP_DURATION_S,
    MAX_COLLIDER_NAME_CHARS, MAX_MODEL_CLIPS, MAX_MODEL_LOD_LEVELS, MAX_MODEL_NODES,
    MAX_MODEL_PARTS, MODEL_EXTENSIONS, Model, ModelBounds, ModelBox, ModelClip, ModelClips,
    ModelCollider, ModelHull, ModelHulls, ModelMesh, ModelMeshes, ModelPart, NodeBounds, NodePart,
    NodeParts, Nodes, is_asset_path, is_image_path, is_model_path,
};
pub use model_measurements::{MEASURED_FILE, MEASURED_FORMAT, ModelMeasurements};
pub use nav_link::{LinkKind, NavLink, PlacedLink};
pub use network::{ABSENT_KEEP_MAX_S, ABSENT_RULES, Network};
pub use prefab::{GroundBox, Prefab, PrefabChild, Spawn, Spawned, components_box, prefab_box};
pub use ring_mount::RingMount;
pub use river::{RIVER_BANK_FLOW_SHARE, River, RiverBed, RiverCourse, RiverPlace, flow_profile};
pub use road::{
    DrapeStats, DrapedPolygon, Retiered, Road, RoadEnds, RoadFlatten, RoadMaterial, RoadMesh,
    RoadProfile, RoadRuts, RoadSurfaces, RoadUv, RoadWall, RoadWear, RutBand, free_road_tier,
    raycast_roads, retier_roads, road_neighbours,
};
pub use runoff::{
    CHEZY_PER_MANNING, CellState, EVAPORATION_MPS_DEFAULT, MANNING_REFERENCE_M, MUD_AT,
    RAIN_M_PER_S_DEFAULT, RUNOFF_CELL_DEFAULT_M, Runoff, RunoffCell, RunoffSource,
    SOIL_STORE_M_DEFAULT, STANDING_GRIP_DEPTH_M, STANDING_GRIP_LOSS, STANDING_ROLLING,
    STANDING_ROLLING_DEPTH_M, WET_AT, cell_state,
};
pub use scale::Scale;
pub use scenario::{
    CLIP_END_REASONS, CompareOp, Condition, EntityRef, HEARD_KINDS, Objective, ObjectiveStatus,
    PREFAB_PREFIX, Script, ScriptWhen, Step, TAG_PREFIX, TickEvent, Timer, Trigger, VarValue, When,
};
pub use sculpt::{
    LAYER_MATERIAL_FADE_M, LAYER_MATERIAL_STRENGTH, LAYER_MATERIAL_TILE_M, PaintRule, TerrainEdit,
    TerrainLayer, TerrainLayerMaterial, is_terrain_layer_name,
};
pub use seat_hands::{HandCarrier, HandParts, HandPoint, SeatHands, SteeringWheel};
pub use sides::{DEFAULT_RELATION, Relation, SIDE_TAG_PREFIX, Sides};
pub use sky::Date;
pub use soil::{
    Amount, EARTH_COLOR, Footprint, LooseSoil, Put, Soil, SoilEntry, SoilLayer, SoilSample, Take,
    loose_share,
};
pub use sound::{Footsteps, Sound};
pub use sprite::{Sheet, Sprite, SpriteAlpha, SpriteFacing, SpriteFilter, is_sheet_name};
pub use statemachine::{GRAPH_FORMAT, Machine};
pub use stock::{Landed, STOCK_COPY_MAX_ENTITIES, Taken};
pub use store::{entity_diffs, entity_walk_places, entity_walk_places_since, entity_walks};
pub use stowage::{Inside, MassNotes, Reason, Refusal, SlotUse, StowError};
pub use surface::{DEFAULT_SOFTENING, RAIN_GRIP_LOSS, SoftGround, SoftGroundEntry, Surface};
pub use sway::Sway;
pub use swim::{SWIM_BREATH_DEFAULT_S, SWIM_FLOAT_DEPTH_DEFAULT_M, SWIM_SPEED_DEFAULT_MPS, Swim};
pub use task::{Task, Worker};
pub use team::{Formation, ReportRule, Team};
pub use terrain::{HeightField, MovedRect, Rebuilt, Shared, Terrain, TerrainSource};
pub use text::{Still, Text, text_bytes_written};
pub use throw::Throw;
pub use tilemap::{EMPTY_TILE, TileMap, TilePlane};
pub use tiles::CachedBuild;
pub use tool::{Tool, ToolKind};
pub use tool_sound::{ActuatorSound, CutLoop, SoundSample, StrainLayer, ToolSound};
pub use transfer::{
    Applied, Found, ItemThrow, LOAD_CURVE_MAX, Load, LoadFactors, LoadPoint, LoadReport,
    REACH_DEFAULT_M, REACH_MAX_M, REACH_MIN_M, SlotRef, TRANSFERS_MAX, Transfer, TransferKind,
    TransferRequest,
};
pub use treatment::{
    TREATMENT_BLOOD_MAX_ML_PER_S, TREATMENT_HEALTH_MAX_PER_S, TREATMENT_MAX_S, TreatRank,
    TreatSite, Treatment, TreatmentKind,
};
pub use trimesh::{MAX_MESH_TRIANGLES, MAX_MODEL_TRIANGLES, TriMesh};
pub use vault::Vault;
pub use vehicle::{
    AntiRollBar, ArmourFaces, SEAT_CUSHION_MAX_M, SEAT_FIT_REACH_M, SEAT_HIPS_SHARE, SEAT_ROLES,
    Seat, SeatControl, SeatFit, SeatPosture, SeatTaken, Steering, TorqueAtHealth, Vehicle,
    VehicleZone, Wheel, ZoneBox, seated_eye_rise,
};
pub use vehicle_sound::{Cabin, EngineLoop, EngineSound, EngineStart, TyreLoop, VehicleSound};
pub use vehicle_tracks::{Band, Tracks};
pub use view::{VIEW_FOV_DEFAULT_DEG, View, ViewMode};
pub use water::{
    UnderWater, WATER_SIGHT_HALVINGS, WATER_SIGHT_STATION_M, WATER_SIGHT_STATIONS_MAX, Water,
    WaterArea, WaterStretch, WaterSurface, depth_at, flow_at, inside_outline, sight_share,
    surface_at, under_water, under_water_through, water_area, water_areas,
};
pub use world::{Changes, DOCUMENT_FORMAT, Document, EntityFile, FORMAT_VERSION, FromPacks, World};
pub use world_camera::{CameraLook, CameraMode, CameraProjection, CameraTarget, WorldCamera};
