//! Projects and packs (layer L2, `docs/design/projects.md`): how a game lives on disk as a
//! folder of text files, and how mods change it.
//!
//! A **pack** is a folder: a manifest (`pack.json`), prefab files (`prefabs/<id>.json`, one
//! prefab each) and worlds (`worlds/<world>/world.json` for the terrain recipe, environment
//! and scenario, and `worlds/<world>/layers/<layer>.json`, each a list of entities with string
//! ids, one entity per line). A game is a pack with worlds; a mod is a pack that depends on
//! the game. A project is a root pack and its dependencies.
//!
//! Packs load in dependency order ([`dependency_order`]) and a later pack changes an earlier
//! one by id: a prefab file with the same id replaces the prefab (`{"id", "removed": true}`
//! removes it); an entity in a later layer with an id that exists replaces that entity (in
//! the later layer) and `{"id", "removed": true}` removes it; a layer file with
//! `"replace": true` first drops the layer of the same name of earlier packs; a new layer
//! name adds a layer; `world.json` fields merge field by field (a JSON merge patch).
//!
//! [`Project::load`] turns the packs' files (maps of path to text, [`PackSource`]) into one
//! [`gamecraft_world::World`] and remembers where every entity, prefab and world field came
//! from ([`Provenance`]). [`Project::plan_save`] goes the other way: from a changed world to
//! the minimal set of file texts to write, each change in the file it belongs to in the root
//! pack; a change to something a dependency brought becomes an override in the root pack, so
//! editing a game you depend on makes a mod and never edits the game. Output is pretty and
//! stable, and saving an unchanged world writes nothing.
//!
//! A pack's **assets** live under `assets/`, each with a licence record beside it
//! ([`assets`]: any licence a game's own, CC0, CC-BY or OFL for bitmap fonts here); [`Project::assets`] gives the assets of all packs, a later
//! pack's asset replacing an earlier one's of the same path. [`model::inspect`] reads a glTF
//! model's triangle count and bounding box from its bytes, and [`model::resolve_uri`] names the
//! file a model refers to inside `assets/`. Its **levels of detail** ([`lod`]: the
//! `_LOD<n>` names and the `MSFT_lod` extension of glTF, and the distances the levels change
//! at) are found there by the same walk for the host and the renderer. The images the models share are the pack's
//! **texture store** ([`textures`]): an import extracts them into `assets/textures/<hash>.<ext>`.
//! A model's **collision parts** ([`model::Collider`]): the boxes a `mesh` collider collides as,
//! from the file's `*_collider` nodes or from its meshes, measured by the same walk, and the
//! triangles the `trimesh` collider takes from the same meshes, placed where their nodes place
//! them. Its
//! **skins** ([`skin`]): the joints of every skin with their inverse bind matrices, read by the
//! same function for the host and the renderer; a skinned primitive is measured in the bind
//! pose.
//!
//! Its **state machines** ([`graphs`]): a pack's `graphs/<id>.json` files, a later pack's
//! graph of the same id replacing an earlier one's, and the engine's own locomotion graph,
//! which a character's model may name another one over (`docs/design/state-machines.md`).
//!
//! Pure: no files, no clock. The host reads and writes the files (`gamecraft-automation`).

pub mod ammo;
pub mod assets;
pub mod bake;
pub mod bundle;
pub mod bvh;
pub mod canonical;
pub mod catalogs;
pub mod cells;
pub mod clip_falls;
pub mod cover;
pub mod effects;
mod error;
pub mod features;
mod fields;
pub mod fonts;
pub mod frustum;
pub mod geodata;
pub mod geotiff;
pub mod graphs;
pub mod heightmap;
pub mod hud;
pub mod inventory_ui;
mod layer;
pub mod loading;
pub mod locale;
pub mod lod;
mod manifest;
pub mod map;
pub mod marking;
pub mod materials;
pub mod menu;
pub mod menu_style;
pub mod model;
pub mod model_check;
pub mod nearest;
mod pack;
pub mod palette;
mod paths;
pub mod player;
mod project;
mod resolve;
/// Retargeting a captured motion (a BVH file, a glTF animation) onto a skeleton by name,
/// and the clip files and clip lists a model keeps beside it.
pub mod retarget;
pub mod reticle;
pub mod rig_check;
pub mod settings;
pub mod skin;
pub mod sound_catalog;
pub mod sound_events;
pub mod steps;
/// Streaming: the cells of a project a host keeps resident around the viewer
/// (`docs/design/streaming.md`).
pub mod streaming;
mod terrain;
mod text;
pub mod textures;

pub use ammo::{
    AMMO_FILE, AMMO_FORMAT, AMMO_KEY, AMMO_VERSION, AmmoCatalog, MAX_AMMO_ENTRIES, NamedLoadout,
};
pub use assets::{
    ASSETS_DIR, AssetRecord, License, MAX_LICENSE_ID_CHARS, PROPRIETARY, PackAsset, RECORD_FORMAT,
    RECORD_KEY, RECORD_SUFFIX, RECORD_VERSION, check_assets, credits, record_path,
};
pub use bake::{BAKE_FILE, BAKE_FORMAT, BAKE_FORMAT_FIRST, BAKE_RECORD_FORMAT, BakeRecord};
pub use bundle::{Bundle, Bundled};
pub use catalogs::PackCatalogs;
pub use cells::{Cell, DEFAULT_CELL_SIZE_M, cells_in_area};
pub use effects::{
    EFFECT_PRESETS_MAX, EFFECTS_FILE, EFFECTS_FORMAT, EFFECTS_KEY, EFFECTS_VERSION, EffectCatalog,
    PresetEntry,
};
pub use error::ProjectError;
pub use fields::WORLD_FORMAT;
pub use fonts::{
    FONT_EXTENSIONS, FONTS_DIR, FontFile, FontInfo, FontSpec, Fonts, MAX_FONT_BYTES, check,
    font_id, is_font_path,
};
pub use frustum::ViewLook;
pub use graphs::{
    GRAPHS_DIR, GraphEntry, GraphOf, LOCOMOTION_ID, MAX_GRAPHS, builtin_locomotion,
    builtin_locomotion_text, graph_path, is_graph_id,
};
pub use heightmap::{
    ElevationFormat, HEIGHTMAP_DIR, MAX_ELEVATION_BYTES, TILE_BYTES, TILE_HEADER,
    TILE_HEADER_BYTES, TILES_DIR, Tile, decode_tile, encode_tile, encode_tiles, read_elevation,
    read_tiles, tile_file_name, tile_path, tile_problem,
};
pub use layer::{LAYER_FILE_FORMAT, LAYER_FORMAT};
pub use locale::{
    Catalog, CatalogTexts, Category, Fallback, LANG_DIR, LANG_FORMAT, LANG_KEY, LANG_VERSION,
    LangFile, MAX_ARGS, MAX_KEY_CHARS, MAX_LANG_BYTES, MAX_LANGS, MAX_MESSAGES, Message, REFERENCE,
    Report, Table, canonical_tag, categories, format_str, is_key, is_language_tag, keyed,
    language_file, language_of, number_text, pack_tables, packs_layered, plural_category,
    system_language, tag_of_file,
};
pub use lod::{
    DRAW_COVERAGE, Levels, LodDistances, LodOverride, LodSource, MIN_MODEL_SIZE_M,
    REFERENCE_FOV_Y_DEG, REFERENCE_HEIGHT_PX, SWITCH_COVERAGE, check_coverage, coarser_check,
    extend_bounds, extend_with, follows_scale, from_coverage, levels_of, lod_name, rule,
    size_across,
};
pub use manifest::{
    BlastSamples, CrackAtMiss, CrackSamples, Dependency, MANIFEST_FORMAT, MAX_CRACK_SAMPLES,
    MAX_PACKS, MAX_SOUND_ENTRIES, Manifest, PACK_FORMAT, Sounds, dependency_order,
};
pub use map::{
    MAX_MAP_TILE_SIDE, MAX_MARKER_TEXT_CHARS, MAX_MARKERS, MAX_STROKE_POINTS, MAX_STROKES, MapGrid,
    MapImage, MapImageLayout, MapNotes, MapSheet, MapTile, Marker, NOTES_FORMAT, Stroke,
    WorldToGrid, WorldToImage, bearing, distance_m,
};
pub use marking::{
    MARKING_KINDS_MAX, MARKINGS_FILE, MARKINGS_FORMAT, MARKINGS_KEY, MARKINGS_VERSION,
    MarkingCatalog,
};
pub use materials::{
    MATERIALS_FILE, MATERIALS_FORMAT, MATERIALS_KEY, MATERIALS_VERSION, MaterialCatalog, standalone,
};
pub use menu::SettingsView;
pub use model::{
    COLLIDER_SUFFIXES, Collider, ColliderSource, MAX_MODEL_PARTS, MAX_NAMED_COLLIDERS,
    ModelSummary, inspect, is_collider_name,
};
pub use pack::{
    MAX_LAYERS, PREFAB_FILE_FORMAT, PREFAB_KEY, PREFAB_VERSION, PackSource, check_layer_file,
    languages_of, menus_of,
};
pub use palette::{CONTRAST_MIN, Chrome, Kind, MACHADO, Palette, Role, contrast, simulate};
pub use paths::{
    MAX_ENTITY_KEY_CHARS, MAX_PLAIN_NAME_CHARS, MAX_PREFAB_FILE_CHARS, is_entity_key,
    is_plain_name, is_prefab_file_id, world_path,
};
pub use player::{
    HostOffer, HostSettings, PlayerDefaults, PlayerRow, PlayerSetting, PlayerValue, ValueFrom,
};
pub use project::{
    DEFAULT_LAYER, EntitySource, InterfaceFiles, Opening, PackInfo, PacksLayered, Project,
    ProjectAsset, Provenance, SavePlan, Saving, manifests, pack_assets, pack_layer,
};
pub use reticle::Reticle;
pub use settings::{
    DEFAULT_UI_SCALE, MAX_SETTINGS_BYTES, PALETTE_NAMES, SETTINGS_FILE, SETTINGS_FORMAT,
    SETTINGS_KEY, SETTINGS_VERSION, Settings, UI_SCALE_CHOICES, UI_SCALE_RANGE, lang_parse,
    palette_parse, reduce_motion_parse, ui_scale_parse,
};
pub use skin::{AnimationSummary, INFLUENCES, MAX_JOINTS, SkeletonSummary, SkinSummary};
pub use sound_catalog::{SoundCatalog, SoundPack, SoundPackSounds, layer_sounds};
pub use sound_events::{
    AMBIENCE_FADE_MAX_S, AMBIENCE_FADE_S, AMBIENCE_LOWPASS_MAX_HZ, AMBIENCE_LOWPASS_MIN_HZ,
    AmbienceLayer, AmbiencePlace, AmbienceSound, AmbienceWeather, DEFAULT_LAYER_BUS,
    ENVIRONMENT_FROM_SHOOTER_DEFAULT_M, FirstPerson, LayerFile, LevelFrom, LevelLaw,
    MAX_AMBIENCE_LAYERS, MAX_EVENT_LAYERS, MAX_FILE_GAIN_DB, MAX_GAIN_VAR_DB, MAX_LAYER_DB,
    MAX_LAYER_ENVIRONMENTS, MAX_LAYER_FILES, MAX_PITCH_VAR, MAX_SOUND_EVENTS, SoundEvent,
    SoundLayer,
};
pub use streaming::{
    CellCost, DEFAULT_BAND_M, DEFAULT_BUDGET_BYTES, DEFAULT_CELL_BYTES, DEFAULT_CELLS_PER_FRAME,
    DEFAULT_MEMORY_BYTES, DEFAULT_RADIUS_M, MAX_BAND_M, MAX_BUDGET_BYTES, MAX_CELLS_PER_FRAME,
    MAX_KNOWN_CELLS, MAX_MEMORY_BYTES, MAX_RADIUS_M, MIN_BAND_M, MIN_BUDGET_BYTES,
    MIN_CELLS_PER_FRAME, MIN_MEMORY_BYTES, MIN_RADIUS_M, MemoryBudget, MemoryReport, StartFrom,
    StartView, StreamCost, Streamer, StreamingReport, StreamingSettings, cells_round, start_view,
};
pub use streaming::{DEFAULT_FRUSTUM_FAR_M, FrustumReport, MAX_FRUSTUM_FAR_M, MIN_FRUSTUM_FAR_M};
pub use terrain::{TERRAIN_EDITS_FILE_FORMAT, TERRAIN_EDITS_FORMAT};
pub use textures::{TEXTURES_DIR, content_hash, is_texture};
