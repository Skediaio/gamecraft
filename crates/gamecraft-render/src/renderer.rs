//! The world renderer: the only module that touches VisionCraft's renderer
//! (`visioncraft-render`). A VisionCraft API change lands here. The matrices it is given as
//! instances and palettes go through one door ([`door`]), which writes them affine.

use crate::StreamingStats;
use crate::attachments;
use crate::blit::Blit;
use crate::cables;
use crate::camera::{self, Planes};
use crate::collapse_pose;
use crate::culling::{self, LodDistance};
use crate::decals::{self, DecalKey};
use crate::effects::{self, Effects, OwnTracer, Segment};
use crate::foot_ik::{ElbowGround, FootGround};
use crate::glow;
use crate::held::{self, Carried, Hands, Held, Mount};
use crate::held_view::{HeldViewFrame, Quad as SpriteQuad, quads as held_view_quads};
use crate::hlod::{self, Cell, CellPlan, Content, FAR_M, HORIZON_M, Merged, NEAR_MIN_M};
use crate::hold::{self, HeldPose, HoldKit};
use crate::images_ahead::{DecodedAhead, ImageDecodes, ImagesAhead, SharedBudget};
use crate::keyframes;
use crate::light;
use crate::locomotion::{LocomotionReport, LocomotionState};
use crate::map_images::Pace;
use crate::marks;
use crate::mesh::{self, MeshData};
use crate::model::{self, Alpha, ModelMaterial, TexRef};
use crate::mound::{self, Mound};
use crate::mounts::MountPose;
use crate::parts;
use crate::plants::{self, PartKind, PlantImage};
use crate::playback::{self, Clip, Cycle, NodePlay, Play, Playback, Shot};
use crate::plays;
use crate::pose::{Motion, StancePose};
use crate::reload::ReloadPose;
use crate::reload_clip;
use crate::reticle;
use crate::rig::{BodyMotion, CharacterRig};
use crate::road_surface::{self, FailedSurface, ResidentSurface};
use crate::roads::RoadLook;
use crate::scope::ScopeFrame;
use crate::shadows::{self, ShadowFilter};
use crate::sheets;
use crate::skinned_lod;
use crate::sprites::{self, SpriteTextures, Sprites};
use crate::stream_scene::{ChunkPart, PlantMeshes, PlantRecipe};
use crate::streaming_view::StreamView;
use crate::terrain_surface::{self, LayerDetails, LayerImages};
use crate::variants_ahead::{Dressed, GearFile, Taken, VariantsAhead, dressed_of};
use crate::wheels::WheelPose;
use crate::{
    Build, BuildTimings, Camera, CameraView, FrameStats, FrameTimings, HlodStats, LevelCount,
    LiveTuning, ModelStats, PoseTimings, Quality, RenderError, WaterStats,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    PICTURE_MAX_HEIGHT, PICTURE_MAX_WIDTH, PICTURE_MIN_SIDE, Picture, PictureRequest, PictureStats,
};
use gamecraft_math::{DMat4, DQuat, DVec3, Orientation, Portable, deg_to_rad};
use gamecraft_project::ViewLook;
use gamecraft_project::locale::Translate;
use gamecraft_project::lod::{Levels, LodDistances, LodOverride, follows_scale};
use gamecraft_project::model::resolve_uri;
use gamecraft_project::streaming::{StreamCost, Streamer, StreamingReport, StreamingSettings};
use gamecraft_world::attachments::{DrawDistance, Sockets, chain_scale, hidden_nodes, shown};
use gamecraft_world::gear::Regions;
use gamecraft_world::{
    Cable, Character, Decal, DecalBlend, EARTH_COLOR, Emissive, Entity, EntityId, Environment,
    Glow, HeightField, Model, Plant, Road, Scale, Shape, ShapeKind, Sheet, Sprite, Terrain,
    TerrainLayer, TileMap, Vehicle, Water, WeaponSlot, World,
};
use glam::{Mat4, Vec3};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use visioncraft_render as vc;
use web_time::Instant;

pub(crate) mod door;
mod far_ahead;
pub(crate) mod far_cache;
mod ground;
mod map_screen;
mod move_models;
mod part_poses;
pub(crate) mod pipelines;
pub(crate) mod plant_files;
pub(crate) mod prepare;
mod stream_parts;
mod uploads_ahead;
mod water_layer;
use ground::GroundDrawn;
use stream_parts::{RoadKey, StreamParts, cell_cost_of};
use water_layer::RunoffDrawn;

use crate::downpose;
use crate::picture_log;

/// The output format: sRGB-encoded RGBA8.
const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The size of the renderer's live targets until [`WorldRenderer::resize`]. Pictures are
/// offscreen stills at their own size; a renderer that only makes pictures keeps them tiny.
const LIVE_SIZE: (u32, u32) = (64, 36);
/// The largest side of the live targets, pixels.
const LIVE_MAX_SIDE: u32 = 8192;
/// Roughness of shapes and character bodies.
const SHAPE_ROUGHNESS: f32 = 0.6;
/// Roughness of road surfaces (worn asphalt and packed earth).
const ROAD_ROUGHNESS: f32 = 0.85;
/// The roughness of road paint: matte, a little smoother than the asphalt under it.
const MARKING_ROUGHNESS: f32 = 0.7;
/// A character's body: safety orange, linear RGB, clear against grass, rock and sky.
const CHARACTER_COLOR: [f32; 3] = [0.85, 0.30, 0.03];
/// A character's visor: near black.
const VISOR_COLOR: [f32; 3] = [0.02, 0.02, 0.025];
/// The terrain layers' linear albedo: grass, bare earth, rock (`mesh::LAYER_*` order).
const LAYER_COLORS: [[f32; 4]; mesh::TERRAIN_LAYERS] = [
    [0.075, 0.13, 0.035, 1.0],
    [
        EARTH_COLOR[0] as f32,
        EARTH_COLOR[1] as f32,
        EARTH_COLOR[2] as f32,
        1.0,
    ],
    [0.28, 0.27, 0.25, 1.0],
];
/// The endless ground plane's linear albedo: the grass layer, a shade darker (far land).
const GROUND_COLOR: [f32; 3] = [0.065, 0.11, 0.03];
/// With painted layers the ground plane is the first layer's colour times this (far land).
const GROUND_SHADE: f32 = 0.87;
/// What one instance of an item uploads as (VisionCraft's instance: a model matrix). Counted
/// with what a build in parts uploads, as a cell's cost is ([`WorldRenderer::streaming_cell_cost`]).
const INSTANCE_BYTES: u64 = 64;
/// The endless ground's colour: the first painted layer's, shaded ([`GROUND_SHADE`]), or the
/// one ground where nothing is painted.
fn ground_color(layers: &[TerrainLayer]) -> [f32; 3] {
    match layers.first() {
        Some(l) => l.color.map(|c| c as f32 * GROUND_SHADE),
        None => GROUND_COLOR,
    }
}
/// The material of a heap of the soil `soil` of `world`: the colour and the roughness of the
/// terrain layer the soil wears ([`World::soil_wearing`]), as the moved ground is painted
/// where the soil lies; of the first layer for a soil that names none (`earth`: the ground
/// wherever nothing else is painted); and the built-in earth's where no layer is painted.
/// Flat: a layer's images are not shown on it, as a layer whose images could not be read is
/// drawn in its colour.
pub(crate) fn soil_material(world: &World, soil: &str) -> vc::Material {
    let (color, roughness) = match world.soil_look(soil) {
        Some(layer) => (layer.color, layer.roughness as f32),
        None => (EARTH_COLOR, 0.9),
    };
    let [r, g, b] = color.map(|c| c as f32);
    vc::Material {
        base_color: [r, g, b, 1.0],
        roughness,
        ..Default::default()
    }
}

/// How much the shading of a painted layer varies (VisionCraft's `variation`).
const LAYER_VARIATION: f32 = 0.5;
/// How far sun shadows reach: twice the distance to the point looked at, within these
/// bounds (metres).
const SHADOW_SHARE: f64 = 2.0;
const SHADOW_MIN_M: f64 = 80.0;
const SHADOW_MAX_M: f64 = 3000.0;
/// The share of the sun's glow in the haze by day (VisionCraft's `studio.rs`).
const SUN_GLOW: f64 = 0.5;

/// A glTF emissive colour of 1 glows with this luminance, cd/m2 (glTF gives no unit; this is a
/// lit panel's, bright at dusk and readable by day).
pub(crate) const GLTF_EMISSIVE_CD_M2: f32 = 1_000.0;
/// The stand-in of a model that cannot be drawn: magenta, so it is seen.
const MISSING_MODEL_COLOR: [f32; 3] = [1.0, 0.0, 1.0];
/// The stand-in's side, metres (times the entity's and the model's scale).
const MISSING_MODEL_SIZE_M: f64 = 0.5;
/// Most entities a problem line about one model names.
const MAX_NAMED_ENTITIES: usize = 8;
/// What is passed as the renderer's `band_m` of a model item: any value above 0 switches on
/// the dissolve of the cells that cross the draw distance while the camera moves (a parked
/// camera shows no dither); the value is not a distance.
const MODEL_CULL_FADE: f32 = 1.0;
/// The step of the buckets of scale that entities sharing a model item are sorted into when
/// the item's distances follow the scale (a scattered field of copies, each its own size):
/// about a tenth of the draw distance between one bucket and the next.
const SCALE_STEP: f64 = 1.25;
/// The vertices of merged meshes a live frame makes for the blocks of the horizon level that
/// first take over in it: the first block however big, then more while their vertices stay
/// under this; the rest follow in the frames after, their cells' merged meshes drawing
/// meanwhile. A picture makes every one it needs. A block of sixteen full cells holds 98 304
/// in the town of the far-cells bench (boxes 8 m apart), so there a live frame merges one
/// block, in some 40 ms of its draw at the dev profile; a sparser world merges several
/// smaller ones in a frame.
const LAZY_VERTICES_PER_FRAME: usize = 65_536;

/// A character that is down lies on its side; the base of its body is turned about this.
const LYING_DEG: f64 = 90.0;
/// How far one picture's clock runs a character's locomotion at most, seconds: the time since
/// the picture before, cut here, so that a pause or a hitch does not make the clips race on.
const POSE_DT_MAX_S: f64 = 0.25;
/// A device without a window (native), or an error that says why there is none.
#[cfg(not(target_arch = "wasm32"))]
pub fn headless_gpu() -> Result<(wgpu::Device, wgpu::Queue), RenderError> {
    let _timer = picture_log::scope("adapter", None);
    let gpu = pollster::block_on(vc::headless_device()).map_err(RenderError::NoGpu)?;
    // The renderers made on this device share their pipelines (`pipeline_share`).
    crate::pipeline_share::adopt_device(&gpu.0);
    Ok(gpu)
}

/// The items impact marks are drawn with: the holes' disc, the scuffs' lighter one (the same
/// mesh, stretched along the round's way), and for the dust a soft camera-facing
/// quad in the colour of each surface at each step of the fade ([`marks::FADE_STEPS`]; empty
/// when the puff's image could not be uploaded: then there is no dust).
struct MarkItems {
    hole: vc::ItemId,
    scuff: vc::ItemId,
    dust: Vec<vc::ItemId>,
}

impl MarkItems {
    /// The place of the item of a surface at a step of the fade in [`MarkItems::dust`].
    fn dust_slot(surface: marks::Surface, step: usize) -> usize {
        surface.index() * marks::FADE_STEPS + step
    }
}

/// The item that draws every wheel that has no node of its own, and the instances it had at
/// the last frame.
struct WheelItem {
    item: vc::ItemId,
    instances: Vec<Mat4>,
}

/// The unit wheel on the GPU: its tyre and what shows its rolling ([`mesh::wheel`]).
#[derive(Clone, Copy)]
struct WheelUnit {
    tyre: vc::MeshId,
    spokes: vc::MeshId,
}

/// The unit meshes every shape and cable is drawn with.
#[derive(Clone, Copy)]
struct UnitMeshes {
    cube: vc::MeshId,
    sphere: vc::MeshId,
    cylinder: vc::MeshId,
    /// The tube of a cable's segments ([`mesh::unit_tube`]).
    tube: vc::MeshId,
}

impl UnitMeshes {
    /// The unit mesh a shape is drawn with. A prism has none: its walls and roof are its own
    /// mesh ([`prism_surface`]), and it is never drawn as a unit shape.
    fn of(&self, kind: ShapeKind) -> vc::MeshId {
        match kind {
            ShapeKind::Box => self.cube,
            ShapeKind::Sphere => self.sphere,
            ShapeKind::Cylinder => self.cylinder,
            ShapeKind::Prism => self.cube,
        }
    }
}

/// The ruts of the run as the renderer has them ([`WorldRenderer::set_ruts`]).
#[derive(Default)]
struct RutDrawn {
    /// The simulation's layer the cells were read from and its revision then: they are read
    /// again only when it moved (a wheel pressed a cell, a rut sprang back whole) or when the
    /// layer handed is another one ([`gamecraft_sim::LayerOrigin`]).
    seen: Option<(gamecraft_sim::LayerOrigin, u64)>,
    /// Each cell with how deep it is drawn there, metres.
    cells: Vec<([i64; 2], f64)>,
    /// The items that draw the bands, with their mesh and material; made again when the cells
    /// change and after every rebuild, which frees the scene.
    items: Vec<(vc::ItemId, vc::MeshId, vc::MaterialId)>,
    /// How many cells the items draw.
    drawn: usize,
    /// Whether the items are out of date: cells changed, or none could be made for want of a
    /// height field.
    dirty: bool,
}

/// The tracks the wheels compacted into the soil layer of the world ([`crate::tracks`]), as
/// the last build or ground change drew them: made again wherever the ruts are, for the
/// ground they lie on is the same change's.
#[derive(Default)]
struct TrackDrawn {
    /// The item that draws the track, with its mesh and material; `None` while no sample of
    /// the layer is compacted.
    item: Option<(vc::ItemId, vc::MeshId, vc::MaterialId)>,
    /// How many samples the item draws.
    drawn: usize,
}

/// What the last sync added to the renderer, freed by the next rebuild.
#[derive(Default)]
struct Built {
    items: Vec<vc::ItemId>,
    /// How long its plants took, milliseconds, for a measurement ([`BuildTimings`]).
    plants_ms: f64,
    meshes: Vec<vc::MeshId>,
    materials: Vec<vc::MaterialId>,
    textures: Vec<vc::TextureId>,
    /// The ponds, one item each ([`crate::water`]): matched with the renderer's statistics by
    /// the item's index.
    ponds: Vec<PondItem>,
    /// The character items, whose instances follow the characters without a rebuild.
    characters: Vec<CharacterGroup>,
    /// The shape items, with what stands in their lists: the shapes the simulation moves are
    /// placed again at every sync ([`WorldRenderer::move_shapes`]).
    shapes: Vec<ShapeGroup>,
    /// The cable items, whose instances follow the entities the cables hang between without a
    /// rebuild ([`crate::cables`]).
    cables: Vec<CableItem>,
    /// The one item that draws the wheels of the vehicles that have no node of their own as
    /// plain cylinders ([`crate::wheels`]), when the world has any: its instances are placed
    /// again before every frame and picture ([`WorldRenderer::place_wheels`]).
    wheel_cylinders: Option<WheelItem>,
    /// Per model a vehicle shows, the nodes the simulation moves (`wheel_<i>`, `hub_<i>`, a
    /// mount's ring and cradle) and which parts of the model's rows hang under them
    /// ([`WorldRenderer::place_wheels`]).
    carriers: Vec<Carrier>,
    /// The model items, for the count of what a frame drew ([`WorldRenderer::render`]).
    models: Vec<ModelItem>,
    /// The rows among [`Built::models`] whose asset declares reticles
    /// ([`ResidentModel::reticles`]): the only ones a frame looks at for the dots of optics.
    reticles: Vec<usize>,
    /// The merged meshes of the far levels of detail, by cell: kept from one build to the
    /// next while a cell's content, assets and take-over distance are the same, and freed
    /// by hand (not by [`free`]) when they change.
    hlod: BTreeMap<Cell, HlodBuilt>,
    /// The bytes this build's meshes uploaded as: what a change of the streamed cells counts
    /// ([`WorldRenderer::stream_cost`]). Not the textures' ([`Built::textures`] are a build's
    /// own; models' and decals' are kept from one build to the next).
    uploaded: u64,
    /// The plant recipes whose near meshes this build shows ([`PlantMeshes`]): let go of when
    /// the build is freed.
    plant_meshes: Vec<PlantRecipe>,
    /// The plain colours the build's items draw with ([`Scene::color`]), and the species whose
    /// materials its plants' parts draw with: asked for again by a build that stands through a
    /// change of the streamed cells ([`Built::ask_again`]), so that what it shows stays.
    colours: Vec<[u32; 3]>,
    plant_parts: BTreeSet<PlantPart>,
    /// The decal items, whose instances are placed again for every view: they carry the
    /// lift, which depends on where the camera is ([`WorldRenderer::place_decals`]).
    decals: Vec<DecalItem>,
    /// How many items draw road markings ([`Scene::roads`]): a count for tests.
    marking_items: usize,
    /// The glow items ([`crate::glow`]), whose instances are placed again at every sync for
    /// the glows of entities that walk ([`WorldRenderer::move_glows`]).
    glows: Vec<GlowItem>,
    /// The same by block of the horizon level ([`hlod::BLOCK_M`] metres). A block's meshes
    /// are made the first frame it takes over, from what it keeps meanwhile
    /// ([`HlodBuilt::pending`]).
    horizon: BTreeMap<Cell, HlodBuilt>,
    /// The sprites of every `sprite` component, shown or hidden, in id order
    /// ([`crate::sheets`]), and the list of the shown ones as last handed to VisionCraft's
    /// sprite pass, which draws it until the next call replaces it. A sprite follows its
    /// entity at every sync ([`WorldRenderer::move_sprites`]) and a flip-book its clock
    /// ([`WorldRenderer::animate_sprites`]).
    sprites: Vec<BuiltSprite>,
    sprite_list: Vec<vc::Sprite>,
    /// The map of every `tilemap` component in VisionCraft's tile pass, by entity
    /// ([`Scene::sheets`]): kept from one build to the next while all but the tiles is the
    /// same, and brought up to date cell by cell at every sync
    /// ([`WorldRenderer::refresh_tiles`]).
    tile_maps: Vec<BuiltTileMap>,
    /// The items that hold a prism with its walls on the ground ([`Scene::prisms`]), with the
    /// entities each merged, in the order they were merged. A change of the ground under a
    /// corner of one makes the item's mesh again from the same entities, where it stands
    /// (`WorldRenderer::rebuild_ground`); the items without one are not noted, for they do not
    /// follow the ground. Cleared with the items and the meshes ([`free`]).
    prisms: Vec<PrismGroup>,
    /// The heaps of the loads of soil this build draws ([`Scene::loads`]): one on a body the
    /// simulation moves is placed again at every sync ([`WorldRenderer::move_shapes`]).
    loads: Vec<Heap>,
    /// The magenta boxes that stand in for the models of entities that are no characters and
    /// whose file cannot be drawn ([`Scene::models`]), one item: one on a body the simulation
    /// moves follows it ([`WorldRenderer::move_models`]).
    stand_ins: Option<move_models::StandIns>,
    /// Where the models of the entities the simulation moves are among the rows
    /// ([`Built::models`]) and the stand-ins: made at the first sync after a build
    /// ([`WorldRenderer::move_models`]), gone with the rows.
    followers: Option<move_models::Followers>,
}

/// What one item of the prisms draws ([`Built::prisms`]): its mesh, and the entities merged
/// into it in world coordinates, in the order they were merged.
struct PrismGroup {
    mesh: vc::MeshId,
    entities: Vec<EntityId>,
}

/// The prisms of one item under construction ([`Scene::prisms`]): what its mesh holds, the
/// entities merged into it in that order, and whether one of them stands on the ground.
#[derive(Default)]
struct MergedPrisms {
    merged: hlod::Merged,
    entities: Vec<EntityId>,
    on_ground: bool,
}

/// One sprite of the scene: its entity, its component as built, the sheet it shows and the
/// sprite as last handed to the renderer, with the frame that one shows. A hidden sprite
/// (`visible: false`) is kept here with `shown` false: it takes no place in the list the
/// renderer draws until a sync shows it again, and neither costs a rebuild.
struct BuiltSprite {
    id: EntityId,
    sprite: Sprite,
    sheet: Sheet,
    frame: u32,
    /// Whether the sprite is in the list the renderer was last given.
    shown: bool,
    vc: vc::Sprite,
}

/// One tile map of the scene: its entity, its component as built (its tiles as last
/// uploaded), the sheet it was built with and the texture that sheet's image was (another
/// file under the same path is another texture), and the renderer's id for it while the
/// renderer holds it: `None` while the map is hidden (`visible: false`), when a sync adds it
/// again where it stands.
struct BuiltTileMap {
    id: EntityId,
    map: TileMap,
    sheet: Sheet,
    texture: vc::TextureId,
    vc: Option<vc::TileMapId>,
    /// Where the map stands as last told to the renderer, or where it will be told when it
    /// is shown again, to see when its entity moved ([`WorldRenderer::refresh_tiles`]).
    placed: vc::TileMap,
}

/// A pond on the GPU: its item, and what to say of it in the statistics.
struct PondItem {
    entity: EntityId,
    name: String,
    item: vc::ItemId,
}

/// One decal item: every decal that shares an image, a blend, a tint and an opacity
/// ([`DecalKey`]), with what is needed to place its instances for a view.
struct DecalItem {
    item: vc::ItemId,
    /// The decals, in instance order.
    placed: Vec<PlacedDecal>,
    /// The instances as last handed to the renderer (lifted); an unchanged view uploads nothing.
    instances: Vec<Mat4>,
}

/// One glow item: every glow that shares a colour, a strength and its sides
/// ([`glow::Key`]), with what is needed to place its instances again.
struct GlowItem {
    item: vc::ItemId,
    /// The glows, in instance order.
    placed: Vec<PlacedGlow>,
    /// The instances as last handed to the renderer; an unchanged sync uploads nothing.
    instances: Vec<Mat4>,
}

/// One glow of an item: placed again at every sync while its entity walks.
struct PlacedGlow {
    id: EntityId,
    /// The entity is a character that walks (no shape or plant with it) or what the
    /// simulation moves ([`rolls`]): it moves without a rebuild, and so does its glow.
    walks: bool,
}

/// One decal of an item: its quad before the lift, placed again at every sync while its
/// entity walks.
struct PlacedDecal {
    id: EntityId,
    placed: decals::Placed,
    /// The entity is a character that walks (no shape or plant with it) or what the
    /// simulation moves ([`rolls`]): it moves without a rebuild, and so does its decal.
    walks: bool,
}

/// Places every decal's quad of `built` off its surface by what the depth buffer resolves at
/// the camera's distance from its farthest corner ([`decals::lift_m`]); a group whose lift is
/// as it was hands the renderer nothing.
fn place_decals_of(lists: &mut Lists<'_>, built: &mut Built, eye: DVec3) {
    for group in &mut built.decals {
        let mut instances = Vec::with_capacity(group.placed.len());
        for p in &group.placed {
            let (farthest, largest) = decals::sight(&p.placed, eye);
            if let Some(lift) = decals::lift_m(farthest, largest) {
                instances.push(decals::matrix(&p.placed, lift));
            }
        }
        // A decal that followed its entity, or whose lift changed, where it is in the list;
        // the list whole when it is another list or one left its ground cell.
        lists.place(group.item, &mut group.instances, &instances);
    }
}

/// Whether `e` moves without a rebuild: a character without a shape or a plant, whose items
/// follow it between syncs ([`WorldRenderer::move_characters`]).
fn walks(e: &Entity) -> bool {
    e.character().is_some() && e.visible_shape().is_none() && e.standing_plant().is_none()
}

/// Whether `e` is a cable and nothing that is drawn in its own place: its tube follows the
/// entities it hangs between without a rebuild ([`WorldRenderer::move_cables`]).
fn cable_only(e: &Entity) -> bool {
    e.cable().is_some()
        && e.visible_shape().is_none()
        && e.standing_plant().is_none()
        && e.character().is_none()
        && e.model().is_none()
        && e.road().is_none()
        && e.water().is_none()
}

/// The entities the simulation moves: every entity with a `body`, and what hangs on them (a
/// child of one, and a child of that, up to [`MOVED_DEPTH_MAX`] links). The simulation writes
/// where a body stands at every tick it moves, and what hangs on it stands with it, so what
/// they draw in their own place follows them between builds ([`rolls`]).
pub(crate) fn moved_by_the_simulation(world: &World) -> BTreeSet<EntityId> {
    let bodies: BTreeSet<EntityId> = world
        .entities()
        .filter(|e| e.body().is_some())
        .map(|e| e.id)
        .collect();
    let mut moved = bodies.clone();
    for e in world.entities() {
        if moved.contains(&e.id) {
            continue;
        }
        let mut at = e.parent;
        // The world lets a chain be at most `MAX_HIERARCHY_DEPTH` links long; one more is
        // looked at, so a chain the world would refuse is cut, as every hierarchy the
        // renderer walks is bounded.
        for _ in 0..=gamecraft_world::limits::MAX_HIERARCHY_DEPTH {
            let Some(id) = at else { break };
            if bodies.contains(&id) {
                moved.insert(e.id);
                break;
            }
            at = world.entity(id).and_then(|p| p.parent);
        }
    }
    moved
}

/// Whether `e` of `world` is one the simulation moves ([`moved_by_the_simulation`]), asked of
/// this entity alone: it has a `body`, or what it hangs on has, up the same number of links.
/// Work in proportion to the chain, not to the world.
pub(crate) fn moved_one(world: &World, e: &Entity) -> bool {
    if e.body().is_some() {
        return true;
    }
    let mut at = e.parent;
    for _ in 0..=gamecraft_world::limits::MAX_HIERARCHY_DEPTH {
        let Some(parent) = at.and_then(|id| world.entity(id)) else {
            return false;
        };
        if parent.body().is_some() {
            return true;
        }
        at = parent.parent;
    }
    false
}

/// Whether what `e` draws in its own place follows it between builds: it is moved by the
/// simulation ([`moved_by_the_simulation`]) and draws a shape with a unit mesh (a box, a sphere
/// or a cylinder: [`WorldRenderer::move_shapes`]), a model with what is mounted on it
/// ([`WorldRenderer::move_models`]), the wheels of a vehicle
/// ([`WorldRenderer::place_wheels`]), a decal, a glow or a sprite ([`WorldRenderer::move_decals`],
/// [`WorldRenderer::move_glows`], [`WorldRenderer::move_sprites`]), and nothing that is built
/// where it stands. Where it stands is then not of the scene's key and it takes no part in a
/// cell's far level ([`HlodPlan::of`]), as a character does not: a body that came to rest is
/// in no merged cell either, so it does not go into one and out again. A character follows by
/// its own way ([`walks`]); a prism, a plant, a road, a water, a cable and a tile map are built
/// where the entity stood, so an entity with one of them is built again when it moves.
pub(crate) fn rolls(e: &Entity, moved: &BTreeSet<EntityId>) -> bool {
    moved.contains(&e.id) && rolls_when_moved(e)
}

/// [`rolls`] for an entity the simulation moves: what it draws is nothing that is built where
/// it stands.
fn rolls_when_moved(e: &Entity) -> bool {
    draws(e)
        && e.character().is_none()
        && e.visible_shape().is_none_or(|s| s.kind != ShapeKind::Prism)
        && e.standing_plant().is_none()
        && e.road().is_none()
        && e.water().is_none()
        && e.cable().is_none()
        && e.tile_map().is_none()
}

/// Whether a change of `e` moves what it draws without a build: it walks, it is only a picture
/// ([`pictures_only`]), it is only a cable ([`cable_only`]) or it rolls ([`rolls`]). While
/// cells are streamed a change of the world that is all of these leaves the parts of the
/// scene as they are.
fn moves_without_rebuild(e: &Entity, moved: &BTreeSet<EntityId>) -> bool {
    walks(e) || pictures_only(e) || cable_only(e) || rolls(e, moved)
}

/// An image uploaded for decals, kept from one rebuild to the next.
struct ResidentImage {
    texture: vc::TextureId,
    /// Whether the texture repeats outside 0..1: an image some decal tiles is; it is uploaded
    /// again when that changes ([`upload_decals`]).
    repeat: bool,
}

/// Why a decal image could not be read or uploaded (it depends on its one file alone).
type FailedImage = String;

/// A far cell on the GPU: its merged meshes as one item, a part per colour (or per material
/// of a model, glowing with an `emissive` override or not, or per material of a plant's part),
/// and the meshes to free with it. The materials are not its own: a colour's is the world's
/// ([`WorldRenderer::colour_materials`]), a model's the model's, the variant a glowing part
/// draws with is the world's too ([`WorldRenderer::glow_materials`]) and a plant's part's is
/// the species' ([`WorldRenderer::plant_species`]).
struct HlodBuilt {
    /// What it was built from: the cell, its content's hash and its take-over distance.
    key: (Cell, u64, u64),
    /// Its one item, every merged mesh of the cell in it, drawn until [`FAR_M`] from wherever
    /// the cell is far enough for them to take over ([`WorldRenderer::place_far_cells`]);
    /// `None` when none of the meshes could be uploaded. A block that waits for its meshes
    /// ([`HlodBuilt::pending`]) has it without a part, so that it is one of the scene's items
    /// from the sync on.
    item: Option<vc::ItemId>,
    meshes: Vec<vc::MeshId>,
    /// The colours of its shapes' parts: what asks for their materials at every build.
    colours: Vec<[u32; 3]>,
    /// The glowing materials of its model parts whose entities glowed with an `emissive`
    /// override: what asks for them at every build, so they stay.
    glows: Vec<GlowKey>,
    /// The materials of its plant parts: what asks for them at every build, so they stay.
    plants: Vec<PlantPart>,
    /// Triangles of its merged meshes, all materials together; a waiting block's are its
    /// cells', the same geometry merged once more.
    triangles: u64,
    /// The plants its meshes hold (their triangles are among `triangles`); a waiting block's
    /// are its cells'.
    plant_count: usize,
    plant_triangles: u64,
    /// The box of every merged mesh, in world coordinates; a waiting block's is its cells'.
    bounds: (Vec3, Vec3),
    /// Where it takes over from the cell's own items.
    near_m: f64,
    /// The cells of 128 m it covers: one, or those of a block with a far level.
    cells: usize,
    /// The level the item was last left at by [`WorldRenderer::place_far_cells`], for the
    /// renderer's hysteresis: for a cell 0 while its own items draw and 1 beyond its
    /// take-over; for a block 0 while its cells' merged meshes draw and 1 beyond the horizon;
    /// `None` before the first frame.
    level: Option<usize>,
    /// Whether the item has its instance now: a cell's while its level is 1 and its block has
    /// not taken over, a block's while its level is 1 and it is merged. It is made without one.
    shown: bool,
    /// A block of the horizon level whose merged meshes are not made yet: what to make them
    /// from. The first frame it takes over makes them ([`WorldRenderer::place_far_cells`]);
    /// until then its item has no part, and its cells' merged meshes draw on. `None` for a
    /// cell, for a block that is made, and for one that cannot be (a problem says why).
    pending: Option<Pending>,
    /// The parts of the item to be made of the meshes, until the build that stands it up
    /// ([`Scene::far_levels`]).
    parts: Vec<(vc::MeshId, vc::MaterialId, f32)>,
    /// The bytes the meshes uploaded as.
    bytes: u64,
    /// Frames its merged meshes draw on after the cell's own items took over again: as long as
    /// those dissolve in ([`WorldRenderer::place_far_cells`]).
    leaving: u8,
}

impl HlodBuilt {
    /// Whether it draws in the place of its cell's own items: from its take-over on.
    fn stands_in(&self) -> bool {
        self.item.is_some() && self.level.is_some_and(|level| level > 0)
    }

    /// A far level with nothing on the GPU yet.
    fn empty(key: (Cell, u64, u64), near_m: f64, cells: usize) -> HlodBuilt {
        HlodBuilt {
            key,
            item: None,
            meshes: Vec::new(),
            colours: Vec::new(),
            glows: Vec::new(),
            plants: Vec::new(),
            triangles: 0,
            plant_count: 0,
            plant_triangles: 0,
            bounds: (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            near_m,
            cells,
            level: None,
            shown: false,
            pending: None,
            parts: Vec::new(),
            bytes: 0,
            leaving: 0,
        }
    }
}

/// What a block of the horizon level keeps until the first frame it takes over.
struct Pending {
    /// Its entities, placed ([`Placed`]).
    placed: Vec<Placed>,
    /// The vertices their merged meshes hold: a live frame makes as many blocks as stay within
    /// [`LAZY_VERTICES_PER_FRAME`], one at least.
    vertices: usize,
}

/// A material of a plain colour and the build that last asked for it: a colour nothing shows
/// any more is let go of at the end of a build.
struct ColourMaterial {
    id: vc::MaterialId,
    build: u64,
}

/// The variant of a model's material that a far level draws a part with when the entities it
/// merged glowed with an `emissive` override ([`Scene::glowing`] makes the near levels'), and
/// the build that last asked for it: one nothing shows any more is let go of at the end of a
/// build, as a colour's is.
struct GlowMaterial {
    id: vc::MaterialId,
    build: u64,
}

/// The plants of a build per (species, seed, growth bits, take-over bits): the instances of
/// one generation, and the take-over distance.
type PlantGroups = BTreeMap<(String, u64, u64, u64, Option<vc::StandIn>), (Vec<Mat4>, f64)>;

/// A species' textures and the materials of its plant parts (by the part's kind and the bits
/// of its foliage tint), and the build that last asked for the species: a species nothing
/// shows any more is let go of at the end of a build, as a colour is. The plants' own items
/// and the far levels share them: the textures are made once ([`plants::textures`]), however
/// many builds and far levels show the species.
struct PlantMaterials {
    /// The textures on the GPU; `None` when they could not be made or uploaded (said once a
    /// build, as long as something asks for the species).
    textures: Option<PlantTextures>,
    /// The material of each (kind, foliage tint) asked for, made by [`plant_material`].
    materials: BTreeMap<(PartKind, [u32; 3]), vc::MaterialId>,
    build: u64,
}

impl PlantMaterials {
    /// A species with these textures and no material yet, asked for by `build`.
    fn of(textures: Option<PlantTextures>, build: u64) -> PlantMaterials {
        PlantMaterials {
            textures,
            materials: BTreeMap::new(),
            build,
        }
    }
}

/// What names such a variant: the asset, the place of the material among the asset's (what a
/// cooked far level names it by too), the bits of the override (the colour's three, then the
/// strength's) and the revision of the assets it was made at, so that another file of the
/// asset is another variant, made from the new material.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GlowKey {
    asset: String,
    slot: usize,
    glow: ([u32; 3], u64),
    revision: u64,
}

/// The override `glow` as an [`Emissive`] reads it.
fn emissive_of(glow: ([u32; 3], u64)) -> Emissive {
    Emissive {
        color: glow.0.map(f32::from_bits),
        strength: f64::from_bits(glow.1),
    }
}

/// What draws a part of a far cell's item: the material of a shape's colour (the world's), a
/// model's material as its asset has it or as an `emissive` override glows it, or a plant
/// part's, as the world makes it for the species ([`plant_part_material`]).
enum PartMaterial {
    Colour([u32; 3]),
    Model(ModelPart),
    Plant(PlantPart),
}

/// What names a model's part of a far level: the asset and the place of the material among the
/// asset's (the renderer's material ids are of one run), and the bits of the `emissive` override
/// of the entities the part merged (`None`: the asset's own material). Entities of one asset
/// that glow alike share a part; a part per override beside the asset's own.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ModelPart {
    asset: String,
    slot: usize,
    glow: Option<([u32; 3], u64)>,
}

/// What names a plant's part of a far level: the species (whose textures and materials are
/// the world's), the material kind of the part (bark, foliage, flowers, twigs) and the bits of
/// the foliage tint the part is drawn with. Entities of one species whose leaves tint alike
/// share a part.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PlantPart {
    species: String,
    kind: PartKind,
    tint: [u32; 3],
}

/// A static entity as a far level merges it: its shape, its model or its plant, placed where
/// the entity's transform sends it. The same list merges a cell's meshes at the sync and a
/// block's the first frame it takes over, so the two hold the same triangles.
enum Placed {
    /// A shape: the unit mesh it is drawn with, and the bits of its colour.
    Shape {
        at: Mat4,
        kind: ShapeKind,
        color: [u32; 3],
    },
    /// A prism: its walls and roof in metres ([`prism_surface`]), the entity's extent along
    /// its own axes (how far the merged mesh may inset them), and the bits of its colour.
    Prism {
        at: Mat4,
        mesh: MeshData,
        size: [f32; 3],
        color: [u32; 3],
    },
    /// A model: its asset (resident on the GPU), every part of its coarsest level, the nodes
    /// the mounts on it hide ([`hidden_nodes`]: the level without those nodes,
    /// [`ResidentModel::shown`]) and the bits of its entity's `emissive` override (`None`: the
    /// asset's own materials), which every part of it glows with in the far level too.
    Model {
        at: Mat4,
        asset: String,
        hidden: Vec<String>,
        emissive: Option<([u32; 3], u64)>,
    },
    /// A plant: its recipe (the species, the seed and the bits of the growth its farthest
    /// level is grown from, [`plants::Coarsest`]) under the entity's transform.
    Plant {
        at: Mat4,
        species: String,
        seed: u64,
        growth: u64,
    },
}

/// A far cell's merged meshes before anything is uploaded.
struct CellMeshes {
    /// The shapes' triangles by the bits of their colour, in colour order.
    colours: BTreeMap<[u32; 3], Merged>,
    /// The models' triangles by what draws them ([`ModelPart`]: the asset's material, or its
    /// variant for an `emissive` override), in the order the entities show them (the renderer's
    /// ids do not order).
    models: Vec<(ModelPart, Merged)>,
    /// The plants' triangles by what draws them ([`PlantPart`]), in the order the entities
    /// show them: every plant at its farthest level ([`plants::Coarsest`]).
    plants: Vec<(PlantPart, Merged)>,
    /// How many plant entities the plants' meshes hold, and their triangles (among the
    /// meshes': what the statistics say of them, [`HlodStats::plants`]).
    plant_count: usize,
    plant_triangles: u64,
    /// A mesh could not take everything: the cell has no far level then, and says so.
    over: bool,
}

impl CellMeshes {
    /// Nothing merged yet.
    fn empty() -> Self {
        CellMeshes {
            colours: BTreeMap::new(),
            models: Vec::new(),
            plants: Vec::new(),
            plant_count: 0,
            plant_triangles: 0,
            over: false,
        }
    }

    /// Counts the plants among `sources` whose farthest level the meshes hold (a species the
    /// library does not know merges nothing) and the triangles of the plants' parts.
    fn count_plants(&mut self, sources: &[Placed]) {
        self.plant_count = sources
            .iter()
            .filter(
                |source| matches!(source, Placed::Plant { species, .. } if plants::known(species)),
            )
            .count();
        self.plant_triangles = self.plants.iter().map(|(_, m)| m.triangles()).sum();
    }
}

/// Merges `placed` ([`placed`]) into the meshes of a far level: the shapes by colour, every
/// model at its coarsest level by material, a part per `emissive` override beside the asset's
/// own (the override glows in the far level as it does near: [`Scene::glowing`]), and every
/// plant at its farthest level by species, material and foliage tint (`coarsest` keeps the
/// levels). A part without triangles is no part. A plant with nothing to merge (a species the
/// library does not know: said by the plants' own items) is left out.
fn merge(
    placed: &[Placed],
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    coarsest: &mut plants::Coarsest,
) -> CellMeshes {
    let mut out = CellMeshes::empty();
    for source in placed {
        match *source {
            Placed::Shape { at, kind, color } => {
                let unit = match kind {
                    ShapeKind::Box => mesh::unit_box(),
                    ShapeKind::Sphere => mesh::unit_sphere(),
                    ShapeKind::Cylinder => mesh::unit_cylinder(),
                    // A prism is never a unit shape: `Placed::Prism` carries its mesh.
                    ShapeKind::Prism => mesh::unit_box(),
                };
                out.over |= !out.colours.entry(color).or_default().push_mesh(&unit, at);
            }
            Placed::Prism {
                at,
                ref mesh,
                size,
                color,
            } => {
                out.over |= !out
                    .colours
                    .entry(color)
                    .or_default()
                    .push_mesh_sized(mesh, at, size);
            }
            Placed::Model {
                at: pose,
                ref asset,
                ref hidden,
                emissive,
            } => {
                let Some(Ok(model)) = resident.get(asset) else {
                    continue;
                };
                let (_, level, _) = model.shown(hidden);
                for part in level {
                    // A part without triangles is no part (it drew as an empty level before).
                    if part.indices.is_empty() {
                        continue;
                    }
                    // The material's place among the asset's: what names the part and its
                    // variant. A material that is not among the asset's is no part of it.
                    let Some(slot) = model.materials.iter().position(|&id| id == part.material)
                    else {
                        continue;
                    };
                    let what = ModelPart {
                        asset: asset.clone(),
                        slot,
                        glow: emissive,
                    };
                    let at = match out.models.iter().position(|(part, _)| *part == what) {
                        Some(at) => at,
                        None => {
                            out.models.push((what, Merged::default()));
                            out.models.len() - 1
                        }
                    };
                    let Some((_, merged)) = out.models.get_mut(at) else {
                        continue;
                    };
                    out.over |= !merged.push(
                        &part.positions,
                        &part.normals,
                        Some(&part.uvs),
                        &part.indices,
                        pose,
                    );
                }
            }
            Placed::Plant {
                at,
                ref species,
                seed,
                growth,
            } => {
                // Without its wind: a merged mesh stands still (`docs/decisions.md`,
                // 2026-12-07).
                let Some(plant) = coarsest.mesh(species, seed, f64::from_bits(growth)) else {
                    continue;
                };
                for part in &plant.parts {
                    if part.indices.is_empty() {
                        continue;
                    }
                    let tint = match part.kind {
                        PartKind::Foliage => plant.foliage_tint,
                        _ => [1.0; 3],
                    };
                    let what = PlantPart {
                        species: species.clone(),
                        kind: part.kind,
                        tint: tint.map(f32::to_bits),
                    };
                    let slot = match out.plants.iter().position(|(other, _)| *other == what) {
                        Some(slot) => slot,
                        None => {
                            out.plants.push((what, Merged::default()));
                            out.plants.len() - 1
                        }
                    };
                    let Some((_, merged)) = out.plants.get_mut(slot) else {
                        continue;
                    };
                    out.over |= !merged.push(
                        &part.positions,
                        &part.normals,
                        Some(&part.uvs),
                        &part.indices,
                        at,
                    );
                }
            }
        }
    }
    out.count_plants(placed);
    out
}

/// A mount a far level merges with its root ([`HlodPlan::of`], *A mount in a far level*): one
/// of the attachments of the model of the entity it is keyed by.
#[derive(Clone, Debug, PartialEq)]
struct FarMount {
    /// Its path: the chain of socket names from the entity's model.
    path: Vec<String>,
    /// Its asset.
    asset: String,
    /// Its own scale.
    scale: f64,
}

/// What the draw distance of a model comes from ([`HlodPlan::of`]): its asset, its scale, and
/// the distances of its component.
type EndKey = (String, u64, Vec<u64>, Option<u64>);

/// What the far levels hold of the model entities of the world beyond the entities themselves.
#[derive(Default)]
struct FarModels {
    /// Per entity, the mounts of its model that its cell's merged mesh shows with it (*A mount
    /// in a far level*): those still drawn where the merged mesh takes over.
    mounts: IdMap<Vec<FarMount>>,
    /// The entities whose own model a distance in metres (the component's, the file's) ends
    /// before the merged mesh takes over: no merged mesh holds the model or a mount on it, so
    /// that it does not come back beyond where it was told to stop.
    ended: HashSet<EntityId, BuildHasherDefault<IdHasher>>,
}

/// The static shapes, models and plants among `members` (the entities of a cell, or of a
/// block of cells), placed; and how many vertices their unit meshes, coarsest levels and
/// farthest levels hold, which is the work of merging them. A plant's farthest level is
/// generated here the first time it is asked for (`coarsest`), for its count. The mounts of
/// `models` are merged with their root, each where its own item draws it near; a model that
/// ended before the take-over is left out.
fn placed(
    members: &[EntityId],
    world: &World,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    models: &FarModels,
    coarsest: &mut plants::Coarsest,
) -> (Vec<Placed>, usize) {
    let (box_v, sphere_v, cylinder_v) = (
        mesh::unit_box().positions.len(),
        mesh::unit_sphere().positions.len(),
        mesh::unit_cylinder().positions.len(),
    );
    let mut out = Vec::new();
    let mut vertices = 0;
    for &id in members {
        let Some(e) = world.entity(id) else { continue };
        if let Some(shape) = e.visible_shape() {
            if shape.kind == ShapeKind::Prism {
                // A prism on the terrain is never a member of a cell ([`HlodPlan::of`]): its
                // walls follow the ground, which a merged mesh does not.
                if shape.base.is_flat()
                    && let Some((mesh, size)) = prism_surface(e, shape, None)
                {
                    vertices += mesh.positions.len();
                    out.push(Placed::Prism {
                        at: placement_of(e, [1.0; 3]),
                        mesh,
                        size,
                        color: shape.color.map(f32::to_bits),
                    });
                }
            } else {
                out.push(Placed::Shape {
                    at: placement_of(e, shape_size(e, shape)),
                    kind: shape.kind,
                    color: shape.color.map(f32::to_bits),
                });
                vertices += match shape.kind {
                    ShapeKind::Box => box_v,
                    ShapeKind::Sphere => sphere_v,
                    ShapeKind::Cylinder => cylinder_v,
                    ShapeKind::Prism => box_v,
                };
            }
        } else if let Some(m) = e.model()
            && !models.ended.contains(&e.id)
            && let Some(Ok(model)) = resident.get(&m.asset)
        {
            // What the mounts on the model hide is part of what a far level shows.
            let hidden = hidden_nodes(m, world.all_model_sockets(), &[]);
            let (_, level, _) = model.shown(&hidden);
            let own = placement_of(e, model_size(e, m));
            out.push(Placed::Model {
                at: own,
                asset: m.asset.clone(),
                hidden,
                // The entity's `emissive` override glows in the far level too.
                emissive: m
                    .emissive
                    .map(|g| (g.color.map(f32::to_bits), g.strength.to_bits())),
            });
            vertices += level.iter().map(|p| p.positions.len()).sum::<usize>();
            // The mounts the level merges with it ([`FarModels::mounts`]): each where its own
            // item draws it near (on the entity's frame where a socket of its chain was not
            // measured), merged as the model's own parts are, with the nodes the mounts on it
            // hide left out. A mount whose asset is not resident is no part, as its item is
            // no picture.
            if let Some(mounts) = models.mounts.get(&e.id) {
                let sockets = world.all_model_sockets();
                for mount in mounts {
                    let Some(Ok(mounted)) = resident.get(&mount.asset) else {
                        continue;
                    };
                    let hidden = hidden_nodes(m, sockets, &mount.path);
                    let (_, coarsest, _) = mounted.shown(&hidden);
                    out.push(Placed::Model {
                        at: attachments::frame(world, e, m, &mount.path).unwrap_or(own),
                        asset: mount.asset.clone(),
                        hidden,
                        emissive: None,
                    });
                    vertices += coarsest.iter().map(|p| p.positions.len()).sum::<usize>();
                }
            }
        }
        // Beside the shape or the model, when the entity has both: a planter with a shrub
        // shows its box and its shrub.
        if let Some(p) = e.standing_plant() {
            vertices += coarsest.vertices(&p.species, p.seed, p.growth);
            out.push(Placed::Plant {
                at: placement_of(e, [e.scale.middle(); 3]),
                species: p.species.clone(),
                seed: p.seed,
                growth: p.growth.to_bits(),
            });
        }
    }
    (out, vertices)
}

/// A cell's merged meshes before anything is uploaded: [`merge`] of its members [`placed`].
fn cell_meshes(
    members: &[EntityId],
    world: &World,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    models: &FarModels,
    coarsest: &mut plants::Coarsest,
) -> CellMeshes {
    let (sources, _) = placed(members, world, resident, models, coarsest);
    merge(&sources, resident, coarsest)
}

/// The materials the far levels draw with that outlive a build, and the build that asks for
/// them: the world's colours, the glowing variants of models' materials ([`GlowKey`]), the
/// revision of the assets a variant is keyed by, and the species' textures and the materials
/// of their plant parts ([`PlantMaterials`]).
struct KeptMaterials<'a> {
    colors: &'a mut BTreeMap<[u32; 3], ColourMaterial>,
    glows: &'a mut BTreeMap<GlowKey, GlowMaterial>,
    plants: &'a mut BTreeMap<String, PlantMaterials>,
    build: u64,
    revision: u64,
}

/// The material at `slot` among the asset's materials, when the asset is resident.
fn asset_material(
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    asset: &str,
    slot: usize,
) -> Option<vc::MaterialId> {
    resident
        .get(asset)?
        .as_ref()
        .ok()?
        .materials
        .get(slot)
        .copied()
}

/// The variant of the asset's material at `slot` that glows with the `emissive` override of
/// `key`: its emissive colour and strength replaced by the override's, everything else as the
/// file says (what [`Scene::glowing`] makes for the near levels). The world's, made the first
/// time a build asks for the key and asked for by build `build`, so it stays until nothing
/// shows it. `None` when the asset is not resident or has no such material.
fn glow_material(
    r: &mut vc::Renderer,
    glows: &mut BTreeMap<GlowKey, GlowMaterial>,
    build: u64,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    key: &GlowKey,
) -> Option<vc::MaterialId> {
    if let Some(material) = glows.get_mut(key) {
        material.build = build;
        return Some(material.id);
    }
    let mut lit = *resident
        .get(&key.asset)?
        .as_ref()
        .ok()?
        .cpu_materials
        .get(key.slot)?;
    let glow = emissive_of(key.glow);
    lit.emissive = glow.color;
    lit.emissive_strength = glow.strength as f32 * GLTF_EMISSIVE_CD_M2;
    // Not one of the build's own materials ([`Scene::add_material`]): it stays.
    let id = r.add_material(&lit);
    glows.insert(key.clone(), GlowMaterial { id, build });
    Some(id)
}

/// Uploads the merged meshes of the far level at `at` into `made`, which has nothing yet, with
/// the parts of its one item, a part per mesh with triangles: the shapes' by colour, then the
/// models' by material, then the plants' by species and material. The caller makes the item
/// ([`stand_up`]). A mesh that cannot be uploaded is missing, with a problem line; so is a
/// model's part whose asset is not resident any more, and a plant's whose species the library
/// does not know.
fn upload_level(
    r: &mut vc::Renderer,
    kept: &mut KeptMaterials<'_>,
    problems: &mut Vec<String>,
    at: Cell,
    mut made: HlodBuilt,
    meshes: CellMeshes,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
) -> HlodBuilt {
    let KeptMaterials {
        colors,
        glows,
        plants,
        build,
        revision,
    } = kept;
    let CellMeshes {
        colours,
        models,
        plants: plant_meshes,
        plant_count,
        plant_triangles,
        over: _,
    } = meshes;
    made.plant_count = plant_count;
    made.plant_triangles = plant_triangles;
    let meshes = colours
        .into_iter()
        .map(|(color, mesh)| (PartMaterial::Colour(color), mesh))
        .chain(
            models
                .into_iter()
                .map(|(part, mesh)| (PartMaterial::Model(part), mesh)),
        )
        .chain(
            plant_meshes
                .into_iter()
                .map(|(part, mesh)| (PartMaterial::Plant(part), mesh)),
        );
    for (what, mesh) in meshes {
        if mesh.indices.is_empty() {
            continue;
        }
        let material = match what {
            PartMaterial::Plant(part) => {
                // The species' material ([`plant_part_material`]), which says why when its
                // textures cannot be made: the part is missing then.
                let tint = part.tint.map(f32::from_bits);
                let found = plant_part_material(
                    r,
                    plants,
                    problems,
                    *build,
                    &part.species,
                    part.kind,
                    tint,
                );
                if found.is_some() {
                    made.plants.push(part.clone());
                }
                let Some(material) = found else {
                    continue;
                };
                material
            }
            PartMaterial::Colour(color) => {
                made.colours.push(color);
                colour_material(r, colors, *build, color.map(f32::from_bits))
            }
            PartMaterial::Model(part) => {
                // The asset's own material, or the variant the entities' `emissive` override
                // glows with (a part per override beside the asset's own).
                let found = match part.glow {
                    None => asset_material(resident, &part.asset, part.slot),
                    Some(glow) => {
                        let key = GlowKey {
                            asset: part.asset.clone(),
                            slot: part.slot,
                            glow,
                            revision: *revision,
                        };
                        let id = glow_material(r, glows, *build, resident, &key);
                        if id.is_some() {
                            made.glows.push(key);
                        }
                        id
                    }
                };
                let Some(material) = found else {
                    problems.push(format!(
                        "A part of the far level of ({}, {}) that shows `{}` is missing: the \
                         asset is not resident, or has no material at its place.",
                        at.x, at.z, part.asset
                    ));
                    continue;
                };
                material
            }
        };
        let data = mesh.mesh();
        match upload_mesh(r, &data) {
            Ok(id) => {
                made.bytes = made.bytes.saturating_add(mesh::mesh_bytes(&data));
                if let Some(b) = mesh.bounds() {
                    made.bounds = (made.bounds.0.min(b.0), made.bounds.1.max(b.1));
                }
                made.triangles += mesh.triangles();
                made.meshes.push(id);
                // One level: every part ends at the same distance.
                made.parts.push((id, material, FAR_M as f32));
            }
            Err(e) => problems.push(format!(
                "A merged mesh of the far level of ({}, {}) could not be uploaded and is \
                 missing: {e}.",
                at.x, at.z
            )),
        }
    }
    made
}

/// Makes the one item of a far level's uploaded meshes, once: false when it stands already or
/// no mesh could be uploaded. It has no instance: a frame gives it one where the level takes
/// over ([`WorldRenderer::place_far_cells`]).
fn stand_up(
    r: &mut vc::Renderer,
    counts: &ListCounts,
    first_cascade: Option<u8>,
    level: &mut HlodBuilt,
) -> bool {
    if level.parts.is_empty() {
        return false;
    }
    let item = door::add_lod_item(r, counts, &std::mem::take(&mut level.parts), &[]);
    // Out of the cascades before `first_cascade`, the first that ends where the level takes over
    // or beyond (a cell's by [`shadows::Cascades::first_for_cell`], a block's by
    // [`shadows::Cascades::first_for`]): before the item's first frame (VisionCraft keeps a
    // cascade it has already drawn). Before any frame was drawn there are no splits yet; the
    // next frame tells every far item. For a block the item is made in a frame, and the far
    // items are told again only when the splits move ([`WorldRenderer::aim`]).
    if let Some(first) = first_cascade {
        r.set_item_shadow_cascades(item, first);
    }
    level.item = Some(item);
    true
}

/// The material of a plain linear colour: the world's, made the first time a build asks for
/// the colour, and asked for by build `build`, so it stays ([`WorldRenderer::rebuild`] lets
/// go of the others).
fn colour_material(
    r: &mut vc::Renderer,
    colors: &mut BTreeMap<[u32; 3], ColourMaterial>,
    build: u64,
    color: [f32; 3],
) -> vc::MaterialId {
    let key = color.map(f32::to_bits);
    if let Some(material) = colors.get_mut(&key) {
        material.build = build;
        return material.id;
    }
    let [red, green, blue] = color;
    // Not one of the build's own materials ([`Scene::add_material`]): it stays.
    let id = r.add_material(&vc::Material {
        base_color: [red, green, blue, 1.0],
        roughness: SHAPE_ROUGHNESS,
        ..Default::default()
    });
    colors.insert(key, ColourMaterial { id, build });
    id
}

/// A hasher for maps by entity id ([`IdMap`]): the id mixed, so that ids handed out in a row
/// (as a generated town's are) spread over the buckets instead of piling up in a few, and
/// with nothing random, so a plan is the same at every run. The maps are asked by id only:
/// nothing is listed from them, so their order is nobody's business.
#[derive(Default)]
struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn write_u64(&mut self, id: u64) {
        // The finaliser of splitmix64 (Steele, Lea and Flood, 2014), public domain.
        let mut z = id.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        self.0 = z ^ (z >> 31);
    }
}

/// A map by entity id: one step to an entry, where a tree of a quarter million entities walks
/// five nodes for every question (a plan of a town asked one three times per entity).
type IdMap<T> = HashMap<EntityId, T, BuildHasherDefault<IdHasher>>;

/// What the far levels of detail need before anything is built: every static entity's own
/// end (the distance its item is culled at) and, per cell, its plan. A hidden shape or model
/// (`visible: false`) takes no part.
struct HlodPlan {
    /// Per entity, the end of its own item: a model's as resolved for it, a shape's
    /// [`NEAR_MIN_M`] when its cell has a merged mesh and infinite when it has none.
    ends: IdMap<f64>,
    /// The cells with a merged mesh, and the entities in each.
    cells: BTreeMap<Cell, (CellPlan, Vec<EntityId>)>,
    /// The blocks of the horizon level with merged meshes (those with at least one cell that
    /// has some), and the entities in each.
    blocks: BTreeMap<Cell, (CellPlan, Vec<EntityId>)>,
    /// What the merged meshes hold of the models, and what they leave out.
    models: FarModels,
}

/// A cell of the ground while the plan is made: what is gathered about it in one walk of the
/// entities, looked up once per entity ([`HlodPlan::of`]).
struct CellWork {
    /// The hash of its content.
    content: Content,
    /// The vertices its entities' unit meshes and coarsest levels hold.
    vertices: usize,
    /// Its entities, in the order of the walk.
    members: Vec<EntityId>,
    /// The largest draw distance of its own items.
    near: f64,
}

impl HlodPlan {
    /// The plan for `world`, its models resident (uploaded) at `assets_revision`. A cell
    /// with more vertices than [`hlod::MAX_CELL_VERTICES`] has no merged mesh and says so.
    fn of(
        world: &World,
        resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
        assets_revision: u64,
        coarsest: &mut plants::Coarsest,
        problems: &mut Vec<String>,
    ) -> HlodPlan {
        let (box_v, sphere_v, cylinder_v) = (
            mesh::unit_box().positions.len(),
            mesh::unit_sphere().positions.len(),
            mesh::unit_cylinder().positions.len(),
        );
        // A model entity's own end: resolved once per asset, set of distances and scale.
        // And whether it is one given in metres ([`stops_in_metres`]).
        let mut resolved: BTreeMap<EndKey, (f64, bool)> = BTreeMap::new();
        let sockets = world.all_model_sockets();
        let mut cells: BTreeMap<Cell, CellWork> = BTreeMap::new();
        let mut ends: IdMap<f64> = IdMap::default();
        let mut pending: IdMap<Vec<(FarMount, f64, usize)>> = IdMap::default();
        // The models that end at a distance in metres: where, their vertices, and whether the
        // entity has nothing but the model.
        let mut in_metres: IdMap<(f64, usize, bool)> = IdMap::default();
        let moved = moved_by_the_simulation(world);
        for e in world.entities() {
            // Characters and the bodies the simulation moves: their items follow them; they
            // take no part.
            if e.character().is_some() || rolls(e, &moved) {
                continue;
            }
            // A prism on the terrain has its walls down to the ground under its corners: what
            // it draws follows the ground, which a cell's hash does not hold. It is never
            // merged, and its own item draws at every distance ([`Scene::prisms`]).
            if e.visible_shape()
                .is_some_and(|s| s.kind == ShapeKind::Prism && !s.base.is_flat())
            {
                continue;
            }
            let cell = Cell::of(e.position[0], e.position[2]);
            let work = cells.entry(cell).or_insert_with(|| CellWork {
                content: Content::new(cell, assets_revision),
                vertices: 0,
                members: Vec::new(),
                near: NEAR_MIN_M,
            });
            let CellWork {
                content,
                vertices,
                members,
                near,
            } = work;
            // A plant's farthest level ([`plants::Coarsest`]): what its merged mesh holds. A
            // species the library does not know, or a plant without geometry, has none; the
            // plants' own items say so.
            let plant_vertices = e
                .plant()
                .map_or(0, |p| coarsest.vertices(&p.species, p.seed, p.growth));
            let plant = e.standing_plant().filter(|_| plant_vertices > 0);
            let shape_or_model = if let Some(m) = e.visible_model() {
                let Some(Ok(model)) = resident.get(&m.asset) else {
                    continue;
                };
                let component = LodOverride {
                    switch_m: m.lod_distances_m.clone(),
                    draw_m: m.draw_distance_m,
                    coverage: None,
                };
                let scale = scale_bucket(m.scale * e.scale.largest());
                let key = (
                    m.asset.clone(),
                    scale.to_bits(),
                    component
                        .switch_m
                        .iter()
                        .flatten()
                        .map(|d| d.to_bits())
                        .collect(),
                    component.draw_m.map(f64::to_bits),
                );
                let (end, given) = *resolved.entry(key).or_insert_with(|| {
                    let end = LodDistances::resolve(
                        model.read.levels,
                        model.size_m * scale,
                        model.read.file.as_ref(),
                        Some(&component),
                    )
                    .0
                    .draw_m;
                    (end, stops_in_metres(model.read.file.as_ref(), &component))
                });
                content.model(e, m);
                // What the mounts on it hide is part of what the cell shows.
                let hidden = hidden_nodes(m, sockets, &[]);
                content.hidden(&hidden);
                let (_, level, _) = model.shown(&hidden);
                // Its mounts, each with the end of its own item: as its item takes them
                // ([`WorldRenderer::models`]: the root's levels, its own draw distance and
                // never beyond its root's, or its root's when it says `root`) and the
                // vertices of its coarsest level. Which of them the cell's merged mesh shows
                // is decided where the cell's take-over is known.
                let mut mounts: Vec<(FarMount, f64, usize)> = Vec::new();
                for shown in shown(m) {
                    let Some(Ok(mounted)) = resident.get(&shown.asset) else {
                        continue;
                    };
                    let as_root = m
                        .attachment(&shown.path)
                        .is_some_and(|a| a.draw_distance == DrawDistance::Root);
                    let own = LodDistances::resolve(
                        mounted.read.levels,
                        mounted.size_m * scale_bucket(chain_scale(e, m, &shown.path)),
                        mounted.read.file.as_ref(),
                        Some(&LodOverride::default()),
                    )
                    .0
                    .draw_m;
                    let (_, coarsest, _) = mounted.shown(&hidden_nodes(m, sockets, &shown.path));
                    mounts.push((
                        FarMount {
                            path: shown.path.clone(),
                            asset: shown.asset.clone(),
                            scale: shown.scale,
                        },
                        if as_root { end } else { own.min(end) },
                        coarsest.iter().map(|p| p.positions.len()).sum(),
                    ));
                }
                if !mounts.is_empty() {
                    pending.insert(e.id, mounts);
                }
                let count = level.iter().map(|p| p.positions.len()).sum();
                if given {
                    in_metres.insert(e.id, (end, count, plant.is_none()));
                }
                Some((end, count))
            } else if let Some(shape) = e.visible_shape() {
                content.shape(e, shape);
                // A shape alone never gave way: the cell's plan says where it stops.
                Some((
                    NEAR_MIN_M,
                    match shape.kind {
                        ShapeKind::Box => box_v,
                        ShapeKind::Sphere => sphere_v,
                        ShapeKind::Cylinder => cylinder_v,
                        ShapeKind::Prism => prism_surface(e, shape, None)
                            .map_or(0, |(mesh, _)| mesh.positions.len()),
                    },
                ))
            } else {
                None
            };
            // A plant alone takes part like a shape: the cell's plan says where its own
            // items stop. Beside a shape or a model it merges too (a planter with a shrub).
            let (end, count) = match (shape_or_model, plant) {
                (Some(own), None) => own,
                (Some((end, count)), Some(p)) => {
                    content.plant(e, p);
                    (end, count + plant_vertices)
                }
                (None, Some(p)) => {
                    content.plant(e, p);
                    (NEAR_MIN_M, plant_vertices)
                }
                (None, None) => continue,
            };
            ends.insert(e.id, end);
            *vertices += count;
            members.push(e.id);
            // What never ends by distance (a shape of a cell over the vertex cap) does not
            // put the take-over off.
            if end.is_finite() {
                *near = near.max(end);
            }
        }
        let mut plan = HlodPlan {
            ends,
            cells: BTreeMap::new(),
            blocks: BTreeMap::new(),
            models: FarModels::default(),
        };
        let mut counts: BTreeMap<Cell, usize> = BTreeMap::new();
        for (cell, work) in cells {
            let CellWork {
                mut content,
                vertices: mut count,
                near,
                mut members,
            } = work;
            // Never under the minimum: a cell's own items never end before it.
            let near_m = near.max(NEAR_MIN_M);
            // A model that a distance in metres ends before the take-over stays gone: the
            // merged mesh does not hold it, and its own item ends where it was told to. The
            // cell's content says which they are.
            members.retain(|id| {
                let Some(&(end, vertices_of, alone)) = in_metres.get(id) else {
                    return true;
                };
                if end >= near_m {
                    return true;
                }
                content.ended(*id);
                count = count.saturating_sub(vertices_of);
                pending.remove(id);
                plan.models.ended.insert(*id);
                if alone {
                    plan.ends.remove(id);
                }
                !alone
            });
            if members.is_empty() {
                continue;
            }
            // The mounts still drawn at the take-over are merged with their roots and are
            // part of the cell's content: the merged mesh shows what the picture showed just
            // before. A mount that ended nearer (its own draw distance) is not put back far
            // away, as its root is not when a file ends it sooner.
            let mut merged: IdMap<Vec<FarMount>> = IdMap::default();
            for &id in &members {
                let Some(mounts) = pending.get(&id) else {
                    continue;
                };
                for (mount, mount_end, vertices_of) in mounts {
                    if *mount_end >= near_m {
                        content.mounted(&mount.path, &mount.asset, mount.scale);
                        count = count.saturating_add(*vertices_of);
                        merged.entry(id).or_default().push(mount.clone());
                    }
                }
            }
            if count > hlod::MAX_CELL_VERTICES {
                problems.push(format!(
                    "Cell ({}, {}) has no far level: its shapes, models and plants hold more than {} \
                     vertices together, so its own items draw on instead",
                    cell.x,
                    cell.z,
                    hlod::MAX_CELL_VERTICES
                ));
                for &id in &members {
                    if let Some(end) = plan.ends.get_mut(&id)
                        && world.entity(id).is_some_and(|e| {
                            e.visible_shape().is_some() || e.standing_plant().is_some()
                        })
                    {
                        *end = f64::INFINITY;
                    }
                }
                continue;
            }
            let hash = content.finish();
            // Every member's own item ends where the merged mesh takes over (one switch
            // for both, [`WorldRenderer::place_far_cells`]).
            for &id in &members {
                if let Some(end) = plan.ends.get_mut(&id) {
                    *end = near_m;
                }
            }
            counts.insert(cell, count);
            for (id, mounts) in merged {
                plan.models.mounts.insert(id, mounts);
            }
            plan.cells.insert(
                cell,
                (
                    CellPlan {
                        cell,
                        hash,
                        near_m,
                        cells: 1,
                    },
                    members,
                ),
            );
        }
        // The horizon level: per block, the cells with a far level in it, merged the same way
        // into one item. A block too dense for it has none, and its cells draw on to the far
        // plane.
        let mut blocks: BTreeMap<Cell, BlockPlan> = BTreeMap::new();
        for (cell, (cell_plan, members)) in &plan.cells {
            let block = cell.block();
            let entry = blocks.entry(block).or_insert_with(|| BlockPlan {
                content: Content::new(block, assets_revision),
                members: Vec::new(),
                vertices: 0,
                cells: 0,
            });
            entry.content.cell(*cell, cell_plan.hash);
            entry.members.extend(members.iter().copied());
            entry.vertices += counts.get(cell).copied().unwrap_or(0);
            entry.cells += 1;
        }
        for (
            block,
            BlockPlan {
                content,
                members,
                vertices: count,
                cells,
            },
        ) in blocks
        {
            if count > hlod::MAX_BLOCK_VERTICES {
                problems.push(format!(
                    "Block ({}, {}) has no horizon level: its cells hold more than {} \
                     vertices together, so their merged meshes draw on instead",
                    block.x,
                    block.z,
                    hlod::MAX_BLOCK_VERTICES
                ));
                continue;
            }
            plan.blocks.insert(
                block,
                (
                    CellPlan {
                        cell: block,
                        hash: content.finish(),
                        near_m: HORIZON_M,
                        cells,
                    },
                    members,
                ),
            );
        }
        plan
    }

    /// The end of entity `id`'s own item, when it takes part.
    fn end_of(&self, id: EntityId) -> Option<f64> {
        self.ends.get(&id).copied()
    }

    /// Where the merged mesh that holds the model of entity `id` takes over; `None` when no
    /// merged mesh holds it.
    fn model_near(&self, id: EntityId) -> Option<f64> {
        self.end_of(id).filter(|_| !self.models.ended.contains(&id))
    }
}

/// A block of the horizon level while the plan is made: the hash of its cells' content, its
/// members, and how many vertices and cells they are.
struct BlockPlan {
    content: Content,
    members: Vec<EntityId>,
    vertices: usize,
    cells: usize,
}

/// What shows a model asset: an entity's own model, one of its attachments, or the model of a
/// slot of its `weapons` at a socket of its model ([`Mount`]).
#[derive(Clone)]
struct Source<'a> {
    entity: &'a Entity,
    /// Where the asset sits on the entity.
    mount: Mount,
}

impl Source<'_> {
    /// The entity's model component.
    fn model(&self) -> Option<&Model> {
        self.entity.model()
    }

    /// The scale the levels of detail follow: the model's, the entity's largest, and every
    /// attachment's of the chain (a slot's model sits on the entity's model as an attachment
    /// of scale 1 does; what is mounted below it takes its own chain's scales).
    fn scale(&self, model: &Model) -> f64 {
        let mut scale =
            gamecraft_world::attachments::chain_scale(self.entity, model, self.mount.path());
        if let Some((index, path)) = self.mount.slot_below()
            && let Some(slot) = self.entity.weapons().and_then(|w| w.slots.get(index))
        {
            scale *= gamecraft_world::attachments::walk_in(&slot.attachments, path)
                .map_or(1.0, |chain| chain.iter().map(|a| a.scale).product::<f64>());
        }
        scale
    }
}

/// Where the body the host handed over has a character drawn otherwise than the document
/// alone places it: the one thing that makes the character lists again between syncs
/// ([`WorldRenderer::place_fallen`]). A body on its feet, one up in its seat and one that lies
/// by the document's word without a record are where the document puts them, and need none.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PlacedFor {
    /// In the box of its fall ([`collapse_pose::Fall`]): what is posed on a skeleton takes the
    /// box alone as its instance, a model without the engine's skeleton turns as a whole in
    /// it.
    Fall(collapse_pose::Fall),
    /// Down in its seat, and upright there: not in a box and not lying on its side from the
    /// seat's base, as the document alone would have it ([`unfallen_instance`]).
    Seat,
}

/// One character item: the characters it draws, in instance order, and where it drew them.
struct CharacterGroup {
    /// The items the group draws with: the parts at rest, and those that move with an animated
    /// node of the model ([`RowItem`]); every one has the group's instances.
    items: Vec<RowItem>,
    ids: Vec<EntityId>,
    /// For each of `ids`, where the model it shows sits on the entity: its own model
    /// ([`Mount::Own`]), an attachment's path, or the slot of its `weapons`.
    mounts: Vec<Mount>,
    /// The instances the items draw, as last handed to the renderer: the entries of `ids`
    /// the list keeps ([`CharacterGroup::placed_in`]), in their order.
    instances: Vec<Mat4>,
    /// The entries of `ids`, by their place among them, that the list leaves out: a hidden
    /// character's own body, or an entity the world no longer has. Every entry after one of
    /// them sits lower in the list than among the ids ([`Self::listed_at`]). Written where
    /// the list is; empty while the list has them all.
    left_out: Vec<usize>,
    body: Body,
    /// Its row among [`Built::models`] when it draws a model.
    model: Option<usize>,
    /// The locomotion of each character, by its place among the ids ([`LocomotionState`]):
    /// what still plays, from frame to frame.
    locomotion: Vec<LocomotionState>,
    /// The skinned items' instance list changed since the frame before posed them: matrices
    /// and palettes go together then ([`vc::Renderer::set_skinned_instances`]).
    resend: bool,
    /// The list that waits (`resend`) differs from the one the items hold only by where its
    /// instances are, one of them in another ground cell: the skinned items take it as a
    /// move ([`vc::Renderer::move_skinned_instances`]), not as a change of the scene.
    as_move: bool,
    /// The palette each character was last given, by its place among the ids and in the order
    /// of its skeleton's joints: what the renderer handed VisionCraft ([`Self::last_of`]),
    /// kept for a character the list leaves out too (what it carries is posed with it).
    last: Vec<Vec<Mat4>>,
    /// The group draws gear skinned on the canonical skeleton ([`model::ModelData::wearable`]):
    /// each entry in the frame of the character that wears it, not on its socket, and with
    /// the wearer's palette by joint name.
    on_skeleton: bool,
    /// The group's model is posed on a skeleton of the engine's, in a fit inside its
    /// instance; else every part of it is where its instance puts it (a stand-in, or a skin
    /// the engine cannot pose). A character that has fallen is drawn in the box of its fall
    /// either way: posed, the box alone; whole, the model in the box, its feet at the sole
    /// end ([`Self::instance_of`]).
    on_rig: bool,
    /// Per character, by its place among the ids: the fit and the posed globals its body was
    /// drawn with when it was posed this frame, for what is mounted on its bone sockets.
    posed: Vec<Option<(Mat4, Vec<Mat4>)>>,
    /// The level of detail each listed instance's skin was drawn at the last frame, in the
    /// order of the list ([`crate::skinned_lod`]); empty before the first.
    skin_levels: Vec<usize>,
}

impl CharacterGroup {
    /// The instance the group draws the character `e` with, from what it draws: posed on a
    /// skeleton of the engine's (its own rig, or gear on the wearer's) in the box of a fall
    /// alone ([`posed_instance`]), anything else as a whole ([`whole_instance`]).
    fn instance_of(&self, e: &Entity, motion: Option<&BodyMotion>) -> Mat4 {
        instance_by(self.on_rig || self.on_skeleton)(e, self.body, motion)
    }

    /// The palette the last frame gave the body of the character `entity` (worn or own),
    /// when the group has the character.
    fn last_of(&self, entity: EntityId) -> Option<&[Mat4]> {
        let at = self.ids.iter().position(|&id| id == entity)?;
        self.last.get(at).map(Vec::as_slice)
    }
}

impl CharacterGroup {
    /// Where the renderer keeps each instance of the list that differs in `now`, in every item
    /// that has it, with what to write there: for a list as long as the one held whose moved
    /// instances all stay in their ground cells ([`move_models::stays`]), so that each can be
    /// written in its place and no list is given. A plain item has the whole list; a skinned
    /// one has the instances of its level, in the list's order ([`send_at_level`]). `None`
    /// when a list must be given instead: an instance left its cell or is not finite, the
    /// skinned items still wait for their list (`resend`), or an item does not hold what the
    /// levels say (a wearer that was not posed, a group not posed yet).
    fn places_of_moved(&self, now: &[Mat4]) -> Option<Vec<(vc::ItemId, u32, Mat4)>> {
        if self.resend || !move_models::stays(&self.instances, now) {
            return None;
        }
        let n = now.len();
        let mut places = Vec::new();
        for item in &self.items {
            // The instances of the list the item has, in its order: all of them, or those of
            // its level as the levels were when its list was given.
            let listed = match item.skin {
                None => (0..n).collect(),
                Some(_) if self.skin_levels.len() != n => return None,
                Some(s) => skinned_lod::at_level(&self.skin_levels, s.level),
            };
            if item.order.len() != listed.len() {
                return None;
            }
            for (index, at) in item.order.iter().zip(listed) {
                let (before, to) = (self.instances.get(at)?, now.get(at)?);
                if before != to {
                    places.push((item.item, *index, *to));
                }
            }
        }
        Some(places)
    }

    /// The group's instance list for `world`: every entry the list keeps, each where it
    /// stands now ([`mount_pose`]); told apart are the entries it leaves out, by their place
    /// among the ids. Left out is a hidden character's own model (which would fill a view
    /// through its eyes from inside; what it carries stays) unless `hidden_joints` names the
    /// joints its first person hides ([`WorldRenderer::move_characters`]: a body skinned on the
    /// canonical skeleton is drawn without them, posed by its weapon), a rigid item the viewer
    /// wears on a socket under one of those joints, an entity the world no longer has, and the
    /// model of a slot that is nowhere (no socket declared for where it is).
    #[allow(clippy::too_many_arguments)] // a map per thing a placement reads
    fn placed_in(
        &self,
        world: &World,
        hidden: Option<EntityId>,
        hands: &BTreeMap<EntityId, Hands>,
        hidden_joints: &[String],
        bodies: &BTreeMap<EntityId, BodyMotion>,
    ) -> (Vec<Mat4>, Vec<usize>) {
        let mut instances = Vec::with_capacity(self.ids.len());
        let mut left_out = Vec::new();
        for (at, (id, mount)) in self.ids.iter().zip(&self.mounts).enumerate() {
            if Some(*id) == hidden && mount.is_own() && hidden_joints.is_empty() {
                left_out.push(at);
                continue;
            }
            let Some(e) = world.entity(*id) else {
                left_out.push(at);
                continue;
            };
            // What the viewer wears and `first_person` keeps out of his own view, and a
            // rigid item on a joint his first person hides (a helmet on the head): it would
            // float where the head is, around the eye.
            if Some(*id) == hidden
                && (third_only(e, mount) || worn_under(world, e, mount, hidden_joints))
            {
                left_out.push(at);
                continue;
            }
            let in_hands = hands_of(hands, e);
            // A weapon mounted on the body's own hand is out of hands that are empty, as a
            // slot's is (it is stowed: [`mount_pose`]).
            if in_hands.is_empty() && held::is_mounted_weapon(e, mount) {
                left_out.push(at);
                continue;
            }
            let first_person_slot = Some(*id) == hidden && mount.slot() == Some(in_hands.held());
            // A character that has fallen is drawn in the box of its fall
            // (`docs/design/death.md`, *The picture*).
            // In a seat the body stands where the seat has it, down or not: no box, no
            // lying on its side ([`unfallen_instance`]).
            // The body drawn by its own rig, and the gear on its skeleton, which stands in the
            // wearer's frame: both take the box of a fall. A rigid item stands here by its
            // socket's place at rest, on the wearer as a whole; one on a joint of a posed body
            // is moved onto the joint when the body is posed ([`WorldRenderer::skin`]).
            let own = |e: &Entity| self.instance_of(e, bodies.get(&e.id));
            let pose = if self.on_skeleton || first_person_slot {
                // Gear on the skeleton stands in the wearer's frame, whatever it is mounted on.
                Some(own(e))
            } else {
                mount_pose(world, e, mount, hands, || own(e))
            };
            if let Some(pose) = pose {
                instances.push(pose);
            } else {
                left_out.push(at);
            }
        }
        (instances, left_out)
    }

    /// Where the entry `at` of the ids sits in the instance list: its place among the ids less
    /// the entries left out before it; `None` for one left out itself, or no entry of the
    /// group. What poses an instance and what puts it back agree through this: the place
    /// among the ids is not it.
    fn listed_at(&self, at: usize) -> Option<usize> {
        if at >= self.ids.len() || self.left_out.contains(&at) {
            return None;
        }
        Some(at - self.left_out.iter().filter(|&&left| left < at).count())
    }
}

/// One cable item: the cables it draws, in instance order ([`crate::cables::SEGMENTS`] each),
/// and where it drew them.
struct CableItem {
    item: vc::ItemId,
    cables: Vec<cables::CableDrawn>,
    instances: Vec<Mat4>,
}

/// One model item: what is needed to count again what the renderer draws of it.
struct ModelItem {
    asset: String,
    /// Where each level ends by the component, the file and the rule alone (without the far
    /// level's margin).
    own_until_m: Vec<f64>,
    /// The entity of each instance (an attachment's: the entity it is shown on).
    ids: Vec<EntityId>,
    /// The items the row draws with when it is a static row (empty for the row that only
    /// counts a character group, whose items are the group's).
    items: Vec<RowItem>,
    /// Where the model of each instance of a static row sits on its entity, as `ids` orders
    /// them: what places it again when the simulation moves the entity
    /// ([`WorldRenderer::move_models`]). Empty for the row of a character group.
    mounts: Vec<Mount>,
    /// The item's instances, as last handed to the renderer.
    instances: Vec<Mat4>,
    /// Triangles each level submits per instance, finest first (the moving parts' included).
    triangles: Vec<u64>,
    /// Triangles each level leaves out per instance because a layer worn over the model
    /// covers their region, finest first; zeros without gear.
    covered: Vec<u64>,
    /// The level of the file each of those is (a level without geometry is left out).
    drawn: Vec<usize>,
    /// The box of every level's meshes, in the model's own axes.
    bounds: (Vec3, Vec3),
    /// Where each level ends, metres; the last is the draw distance, or where the cell's merged
    /// mesh takes over (`stand_in`).
    until_m: Vec<f64>,
    /// Whose merged mesh draws in the place of its instances ([`stand_in`]); `None` when no
    /// merged mesh does and its last level ends by distance.
    stand_in: Option<vc::StandIn>,
}

/// What decides the levels of detail of the models an item draws. Entities that agree share
/// the item; the numbers are kept as their bits, so that a map can order them.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ModelKey {
    /// The component's switch distances, as their bits (none given: empty).
    lod_distances_m: Vec<u64>,
    /// The component's draw distance, as its bits.
    draw_distance_m: Option<u64>,
    /// Where a distance follows the model's scale: the upper bound of the bucket of scales
    /// (steps of [`SCALE_STEP`]) the item's distances are computed for, as its bits, so that
    /// a model of the bucket never disappears early. `None` when every distance is given in
    /// metres: entities of every scale then share the item.
    scale: Option<u64>,
    /// The item draws the character the camera follows, which is never culled by distance.
    followed: bool,
    /// Where the merged mesh of the cell these entities lie in takes over, as its bits (the
    /// cell's near distance). The bits of infinity when no merged mesh takes over.
    cell_near: u64,
    /// The cell whose merged mesh that is ([`stand_in`]); `None` when none takes over.
    stand_in: Option<vc::StandIn>,
    /// The emissive override of these entities' models, as its bits (the colour's three, then
    /// the strength's): an item's materials are one set, so an entity that glows has an item
    /// of its own. `None` without an override (attachments always: their root's override is not
    /// theirs).
    emissive: Option<([u32; 3], u64)>,
    /// The simulation moves these entities and their models follow them ([`rolls`]): an item
    /// of their own, so that one that moves is written among the few that move and not among
    /// the thousands of the same model that stand still, whose list, bounds and shadow caches
    /// stay ([`WorldRenderer::move_models`]).
    follows: bool,
}

/// What makes one model item of an asset: what decides its levels ([`ModelKey`]), the nodes
/// the mounts on it hide (none: the model as it is) and the body regions a layer worn over it
/// covers (none: as it is).
type SetKey = (ModelKey, Vec<String>, Regions);

impl ModelKey {
    /// The switch distances the component gives.
    fn distances(&self) -> LodOverride {
        LodOverride {
            switch_m: Some(
                self.lod_distances_m
                    .iter()
                    .map(|b| f64::from_bits(*b))
                    .collect(),
            ),
            draw_m: self.draw_distance_m.map(f64::from_bits),
            coverage: None,
        }
    }

    /// The scale the item's distances are computed for: the bucket's upper bound, or 1 when
    /// they do not follow the scale.
    fn scale(&self) -> f64 {
        self.scale.map_or(1.0, f64::from_bits)
    }

    /// Where the merged mesh of the cell takes over for these entities; infinite when none
    /// does.
    fn cell_near(&self) -> f64 {
        f64::from_bits(self.cell_near)
    }
}

/// The upper bound of the bucket of scales in steps of [`SCALE_STEP`] that holds `scale`.
/// A scale that is not a positive finite number counts as 1.
fn scale_bucket(scale: f64) -> f64 {
    if !(scale.is_finite() && scale > 0.0) {
        return 1.0;
    }
    let mut upper = 1.0;
    let mut steps = 0usize;
    while scale > upper && steps < 512 {
        upper *= SCALE_STEP;
        steps += 1;
    }
    while scale <= upper / SCALE_STEP && steps < 1024 {
        upper /= SCALE_STEP;
        steps += 1;
    }
    upper
}

/// What a character item draws, which says how it places its characters.
#[derive(Clone, Copy)]
enum Body {
    /// The capsule and visor of one character size, unscaled; a downed body lies `radius_m`
    /// (the body's radius, metres) above the ground.
    Capsule { radius_m: f64 },
    /// The character's model, or its magenta stand-in: `size` times the model's scale times
    /// the entity's, as a model without a character is placed.
    Model { size: f64 },
}

/// The weapons `e` has in its hands: what the host handed over for it
/// ([`WorldRenderer::set_hands`]), else its document's word (its `active` slot, switching
/// nothing; nothing at all for an entity without `weapons`).
fn hands_of(hands: &BTreeMap<EntityId, Hands>, e: &Entity) -> Hands {
    hands
        .get(&e.id)
        .copied()
        .unwrap_or_else(|| Hands::on_document(e.weapons().map_or(0, |weapons| weapons.active)))
}

/// Whether `mount` is worn gear that is drawn in the third person only.
fn third_only(e: &Entity, mount: &Mount) -> bool {
    mount
        .worn()
        .and_then(|i| e.model()?.wears.get(i))
        .is_some_and(|w| w.first_person == gamecraft_world::gear::FirstPerson::ThirdOnly)
}

fn picture_slot(
    world: Option<&World>,
    hands: &BTreeMap<EntityId, Hands>,
    id: EntityId,
) -> Option<usize> {
    let entity = world?.entity(id)?;
    entity.weapons()?;
    Some(hands_of(hands, entity).held())
}

/// The slot `index` of `e`'s `weapons` if it has a model, with the name of the socket of `e`'s
/// model the model is at while `held` is the slot in the picture's hands: its `held_socket`
/// then, else the hand ([`held::held_socket_of`]), else its `stowed_socket`. `None` for a slot
/// without a model (it draws nothing: what it holds is the character's own mount, an
/// attachment), one that declares no `stowed_socket` while it is stowed (drawn nowhere), or no
/// such slot.
fn slot_socket(e: &Entity, index: usize, held: usize) -> Option<(&WeaponSlot, &str)> {
    let slot = e.weapons()?.slots.get(index)?;
    slot.model.as_ref()?;
    let socket = if index == held {
        Some(held::held_socket_of(slot))
    } else {
        slot.stowed_socket.as_deref()
    }?;
    Some((slot, socket))
}

/// The frame of the model of slot `index` of `e`'s `weapons` relative to the frame an item
/// draws `model`, the entity's model, in: the socket's frame, its rotation then its position,
/// as an attachment's ([`attachments::relative`]) but with no chain. `None` for a slot that is
/// nowhere ([`slot_socket`]) or whose socket the host did not measure.
fn slot_frame(
    world: &World,
    e: &Entity,
    model: &Model,
    index: usize,
    held: usize,
) -> Option<DMat4> {
    let (_, socket) = slot_socket(e, index, held)?;
    Some(held::socket_frame(
        world.model_sockets(&model.asset)?.get(socket)?,
    ))
}

/// The frame of the attachment at `path` below the model of slot `index` of `e`'s `weapons`
/// ([`Mount::Slot`]), relative to that model's own axes: the chain of sockets and scales, as
/// [`attachments::relative`] composes one from the entity's model
/// ([`gamecraft_world::attachments::frame_below`]). The identity for the model itself; `None`
/// when the path names no attachment below it or a socket was not measured.
fn slot_below(world: &World, e: &Entity, index: usize, path: &[String]) -> Option<DMat4> {
    let slot = e.weapons()?.slots.get(index)?;
    let asset = slot.model.as_deref()?;
    gamecraft_world::attachments::frame_below(
        asset,
        &slot.attachments,
        world.all_model_sockets(),
        path,
    )
}

/// The frame of what `Mount::Slot` shows (the slot's model, or the attachment at its path
/// below it) relative to the frame an item draws the entity's model in: the slot's frame at
/// its socket ([`slot_frame`]), then the chain below the model ([`slot_below`]).
fn slot_chain(
    world: &World,
    e: &Entity,
    model: &Model,
    index: usize,
    path: &[String],
    held: usize,
) -> Option<DMat4> {
    Some(slot_frame(world, e, model, index, held)? * slot_below(world, e, index, path)?)
}

/// Where a character item draws a source: the entity's own model standing at its position and
/// turned to its facing (lying when it is down), an attachment on that frame, or the model of a
/// slot of its `weapons` at its socket; `None` for a slot that is nowhere ([`mount_pose`]).
/// `posed` when the source's model is posed on a skeleton of the engine's ([`instance_by`]).
fn source_pose(
    world: &World,
    s: &Source<'_>,
    body: Body,
    hands: &BTreeMap<EntityId, Hands>,
    motion: Option<&BodyMotion>,
    posed: bool,
) -> Option<Mat4> {
    mount_pose(world, s.entity, &s.mount, hands, || {
        instance_by(posed)(s.entity, body, motion)
    })
}

/// Where a static item draws a model of `e`: its own model at its position, turned and scaled
/// axis by axis, the attachment at its path where the engine places it
/// ([`attachments::frame`]), or the model of a slot of its `weapons` at its socket as the
/// hands have it ([`mount_pose`]). An attachment whose chain has a socket nobody measured has
/// no place and is drawn on the entity's frame. A slot that is nowhere has none (`None`).
fn static_pose(
    world: &World,
    e: &Entity,
    model: &Model,
    mount: &Mount,
    hands: &BTreeMap<EntityId, Hands>,
) -> Option<Mat4> {
    let own = || placement_of(e, model_size(e, model));
    match mount {
        Mount::Own => Some(own()),
        Mount::Attached(path) => Some(
            e.model()
                .and_then(|model| attachments::frame(world, e, model, path))
                .unwrap_or_else(own),
        ),
        Mount::Slot(..) | Mount::Worn(_) => mount_pose(world, e, mount, hands, own),
    }
}

/// The distances of the levels of the model of `e` as its own item takes them: what its
/// component says, else its file's, else the rule's for the size it has in the world (as the
/// plan of the far levels works it out). The levels of its attachments change with the switch
/// distances, and none is drawn beyond the last. `None` when its asset is not resident.
fn root_distances(
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    e: &Entity,
    model: &Model,
) -> Option<LodDistances> {
    let Some(Ok(m)) = resident.get(&model.asset) else {
        return None;
    };
    let component = LodOverride {
        switch_m: model.lod_distances_m.clone(),
        draw_m: model.draw_distance_m,
        coverage: None,
    };
    Some(
        LodDistances::resolve(
            m.read.levels,
            m.size_m * scale_bucket(model.scale * e.scale.largest()),
            m.read.file.as_ref(),
            Some(&component),
        )
        .0,
    )
}

/// Where a model of `e` is drawn on the frame `own`, in which the item draws the entity's own
/// model: that frame for the entity's own model, the attachment at its path on it, at its
/// socket's full rotation ([`attachments::pose`]), or the model of a slot of `e`'s `weapons` at
/// the socket of the entity's model the slot is at ([`slot_frame`]), lowered while it
/// switches ([`held::lowered`]). An attachment whose chain has a socket nobody measured (a
/// world opened without its pack) has no place of its own and is drawn on the entity's frame.
/// A slot that is nowhere is drawn nowhere (`None`).
fn mount_pose(
    world: &World,
    e: &Entity,
    mount: &Mount,
    hands: &BTreeMap<EntityId, Hands>,
    own: impl Fn() -> Mat4,
) -> Option<Mat4> {
    match mount {
        Mount::Own => Some(own()),
        Mount::Attached(path) => Some(
            e.model()
                .and_then(|model| attachments::pose(world, e, model, path, own()))
                .unwrap_or_else(own),
        ),
        Mount::Slot(index, path) => {
            let model = e.model()?;
            let hands = hands_of(hands, e);
            let frame = slot_chain(world, e, model, *index, path, hands.held())?;
            let lower = if *index == hands.held() {
                hands.lower()
            } else {
                0.0
            };
            Some((own().as_dmat4() * held::lowered(frame, lower)).as_mat4())
        }
        // Gear on the skeleton stands in the wearer's frame; a rigid item on its socket's.
        Mount::Worn(index) => match worn_frame(world, e, *index)? {
            None => Some(own()),
            Some(frame) => Some((own().as_dmat4() * frame).as_mat4()),
        },
    }
}

/// The socket frame of the rigid item `index` of `e`'s `wears` relative to the entity's model
/// frame: `Some(None)` for a skinned item (it stands in the wearer's frame), `None` when the
/// item is not there or its socket was not measured.
fn worn_frame(world: &World, e: &Entity, index: usize) -> Option<Option<DMat4>> {
    let model = e.model()?;
    let worn = model.wears.get(index)?;
    let Some(socket) = worn.socket() else {
        return Some(None);
    };
    Some(Some(held::socket_frame(
        world.model_sockets(&model.asset)?.get(socket)?,
    )))
}

/// The socket of `e`'s model that the model at `mount` sits on, and the mount's frame relative
/// to the entity's model frame: the first socket of an attachment's chain with the chain
/// ([`attachments::relative`]), or the socket a slot's model is at with its frame
/// ([`slot_frame`]). `None` for the entity's own model, and for a mount that is nowhere.
fn mount_socket(
    world: &World,
    e: &Entity,
    mount: &Mount,
    hands: &BTreeMap<EntityId, Hands>,
) -> Option<(String, DMat4)> {
    match mount {
        Mount::Own => None,
        Mount::Attached(path) => {
            let first = path.first()?;
            let model = e.model()?;
            Some((first.clone(), attachments::relative(world, e, model, path)?))
        }
        Mount::Slot(index, path) => {
            let model = e.model()?;
            let hands = hands_of(hands, e);
            let (_, socket) = slot_socket(e, *index, hands.held())?;
            Some((
                socket.to_owned(),
                slot_chain(world, e, model, *index, path, hands.held())?,
            ))
        }
        Mount::Worn(index) => {
            let socket = e.model()?.wears.get(*index)?.socket()?.to_owned();
            let frame = worn_frame(world, e, *index)??;
            Some((socket, frame))
        }
    }
}

/// The palettes of an item's instances from the palettes of a posed skeleton, joint by joint
/// name: borrowed as they are when the item's skin is the skeleton's own in the same order,
/// else each remapped (a joint the skeleton lacks is the identity). `None` for a palette of
/// another size than the skeleton's.
fn remapped_from<'a>(
    palettes: &[&'a [Mat4]],
    names: &[String],
    skeleton: &crate::pose::Skeleton,
) -> Option<Vec<Cow<'a, [Mat4]>>> {
    let order: Vec<Option<usize>> = names.iter().map(|name| skeleton.joint(name)).collect();
    let own = order.iter().enumerate().all(|(k, at)| *at == Some(k));
    let mut given = Vec::with_capacity(palettes.len());
    for palette in palettes {
        if palette.len() != skeleton.len() {
            return None;
        }
        if own {
            given.push(Cow::Borrowed(*palette));
        } else {
            given.push(Cow::Owned(
                order
                    .iter()
                    .map(|at| {
                        at.and_then(|at| palette.get(at))
                            .copied()
                            .unwrap_or(Mat4::IDENTITY)
                    })
                    .collect(),
            ));
        }
    }
    Some(given)
}

/// The palettes as the renderer takes them: a slice each.
fn as_slices<'a>(given: &'a [Cow<'a, [Mat4]>]) -> Vec<&'a [Mat4]> {
    given
        .iter()
        .map(|c| match c {
            Cow::Borrowed(slice) => *slice,
            Cow::Owned(owned) => owned.as_slice(),
        })
        .collect()
}

/// Each palette in its place ([`vc::Renderer::set_instance_palette`]): how many were given
/// when one is refused. The `k`-th palette is the `k`-th instance of the list the item was
/// last given whole, which the renderer keeps sorted by ground cell: `order` says where that
/// instance is ([`vc::Renderer::instance_order`]). Numbered as listed, a character would take
/// the pose of the one the sort put in its place (until 2026-12-08: any two of a group's
/// characters in different cells, posed apart, took each other's pose every frame after the
/// first).
fn send_palettes(
    lists: &mut Lists<'_>,
    item: vc::ItemId,
    order: &[u32],
    given: &[&[Mat4]],
) -> Result<usize, String> {
    if order.len() != given.len() {
        return Err(format!(
            "{} palettes for the {} instances the item keeps",
            given.len(),
            order.len()
        ));
    }
    for (k, palette) in given.iter().enumerate() {
        let index = order.get(k).copied().unwrap_or(0) as usize;
        door::set_instance_palette(lists.renderer, lists.count, item, index, palette)?;
    }
    Ok(given.len())
}

/// Whether the worn item `mount` is a rigid one on a socket under a joint named in `joints`
/// ([`CharacterGroup::placed_in`]).
fn worn_under(world: &World, e: &Entity, mount: &Mount, joints: &[String]) -> bool {
    let Some(i) = mount.worn() else {
        return false;
    };
    let Some(worn) = e.model().and_then(|m| m.wears.get(i)) else {
        return false;
    };
    !joints.is_empty()
        && worn.mount != gamecraft_world::gear::SKELETON
        && e.model()
            .and_then(|m| world.model_sockets(&m.asset))
            .and_then(|s| s.get(gamecraft_world::gear::socket_of(&worn.mount)))
            .and_then(|s| s.joint.as_deref())
            .is_some_and(|joint| joints.iter().any(|j| j == joint))
}

/// The sight point of a weapon held in the hands: what its hold declares, and, when the hold
/// declares none (the default sight height), the weapon's own `socket_sight` where it has one
/// (`-Z` the sight line), so a weapon that marks its sight is aimed on it.
fn sight_of(own: Option<&BTreeMap<String, gamecraft_world::Socket>>, declared: [f64; 3]) -> Vec3 {
    let point = if declared == gamecraft_world::held::DEFAULT_SIGHT_M {
        own.and_then(|s| s.get(hold::SIGHT_SOCKET))
            .map_or(declared, |s| s.position)
    } else {
        declared
    };
    Vec3::new(point[0] as f32, point[1] as f32, point[2] as f32)
}

/// What a character that holds a weapon in its right hand needs to hold it ([`HoldKit`]), and
/// the sentence to say when the weapon has no handguard for the left hand. `None` for a
/// character that carries nothing, whose weapon is not on the right hand's joint, or whose
/// body has no sockets for the hands.
fn hold_kit(
    world: &World,
    e: &Entity,
    hands: &BTreeMap<EntityId, Hands>,
    skeleton: &crate::pose::Skeleton,
    models: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
) -> Option<(HoldKit, String, Option<String>)> {
    let model = e.model()?;
    let carried = held::carried_in(world, e, Some(hands_of(hands, e).held()))?;
    let (socket_name, rel) = mount_socket(world, e, &carried.weapon, hands)?;
    let body = world.model_sockets(&model.asset)?;
    if body.get(&socket_name)?.joint.as_deref() != Some(hold::RIGHT_HAND) {
        return None;
    }
    let asset = weapon_asset(e, &carried.weapon)?;
    let own = world.model_sockets(asset);
    let frame = |name: &str| {
        own.and_then(|s| s.get(name))
            .map(|s| held::socket_frame(s).as_mat4())
    };
    let grip = frame(hold::GRIP_SOCKET).unwrap_or(Mat4::IDENTITY);
    let local = body.get(hold::LEFT_SOCKET)?.local;
    let to_f32 = |v: [f64; 3]| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
    let left_socket = Mat4::from_rotation_translation(
        glam::Quat::from_xyzw(
            local.rotation[0] as f32,
            local.rotation[1] as f32,
            local.rotation[2] as f32,
            local.rotation[3] as f32,
        ),
        to_f32(local.position),
    );
    let hand = skeleton.node(skeleton.joint(hold::RIGHT_HAND))?;
    let rest = skeleton.rig.rest_space().get(hand).copied()?;
    let handguard = frame(hold::HANDGUARD_SOCKET);
    let note = handguard.is_none().then(|| {
        format!(
            "Model `{asset}` has no `socket_{}`: a character holds it in the right hand only",
            hold::HANDGUARD_SOCKET
        )
    });
    let sight = sight_of(own, carried.sight_m);
    // The stock's butt: the centre of the model's rear face (its box as it is resident, the
    // model's own axes), at half the sight's height.
    let butt = models
        .get(asset)
        .and_then(|m| m.as_ref().ok())
        .map(|m| Vec3::new(0.0, 0.5 * sight.y, m.bounds.1.z));
    // How the weapon says it is held: the palm on its parts and the fingers at each place.
    let said = world.model_held(asset).map(|held| &held.fingers);
    let fingers = |socket: &str| {
        said.and_then(|by| by.get(socket))
            .copied()
            .unwrap_or_default()
    };
    let grips = hold::Grips {
        magazine: frame(hold::MAGAZINE_GRIP_SOCKET),
        handle: frame(hold::HANDLE_GRIP_SOCKET),
        right_fingers: fingers(hold::GRIP_SOCKET),
        handguard_fingers: fingers(hold::HANDGUARD_SOCKET),
        magazine_fingers: fingers(hold::MAGAZINE_GRIP_SOCKET),
        handle_fingers: fingers(hold::HANDLE_GRIP_SOCKET),
    };
    Some((
        HoldKit {
            grips,
            in_hand: rest.inverse() * rel.as_mat4() * grip.inverse(),
            grip,
            handguard,
            left_socket,
            sight,
            eye_relief_m: carried.hold.eye_relief_m as f32,
            well: frame(crate::reload::WELL_SOCKET),
            handle: frame(crate::reload::HANDLE_SOCKET),
            butt,
        },
        asset.to_string(),
        note,
    ))
}

/// The weapon model the character `e` holds in the slot `slot`, and the clip of its own body
/// it names for a reload that was `empty` or not; `None` for one that names none.
fn reload_clip_in(world: &World, e: &Entity, slot: Option<usize>, empty: bool) -> Option<String> {
    let carried = held::carried_in(world, e, slot)?;
    let asset = weapon_asset(e, &carried.weapon)?;
    Some(world.model_held(asset)?.reload_clip_of(empty)?.to_string())
}

/// The magazine's node of the weapon the entity holds: the one its launcher's `drops` names,
/// else the agreed name.
fn magazine_node(world: Option<&World>, entity: EntityId) -> String {
    world
        .and_then(|w| {
            w.entity(entity)
                .and_then(|e| crate::held_item::launcher_of(w, e))
        })
        .and_then(|launcher| launcher.drops.as_ref())
        .map(|d| d.node.as_str())
        .filter(|node| !node.is_empty())
        .unwrap_or(crate::reload::MAGAZINE_NODE)
        .to_string()
}

/// The name of the entity, or its id when it has none.
fn name_of(world: Option<&World>, id: EntityId) -> String {
    world
        .and_then(|w| w.entity(id))
        .map(|e| e.name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| id.0.to_string())
}

/// The names of a model's clips in a sentence.
fn clips_listed(animation: Option<&model::Animation>) -> String {
    let mut names: Vec<&str> = animation
        .map(|a| a.clips.iter().map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    names.sort_unstable();
    if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    }
}

/// Where each drawn level of a row ends, metres, as the skinned levels are chosen by
/// ([`crate::skinned_lod::choose`]).
fn ends_of(row: &ModelItem) -> Vec<f32> {
    row.until_m.iter().map(|&end| end as f32).collect()
}

/// How a skinned item is given what a frame posed ([`send_at_level`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Give {
    /// The palettes alone, each in its place: the list is the one the item holds.
    Palettes,
    /// The list with its palettes, a change of the scene: other instances, or other levels.
    Whole,
    /// The list with its palettes as a move: the same instances, one in another ground cell.
    Move,
}

impl Give {
    /// How a group's skinned items are given this frame: its list waits (`resend`), as a
    /// move or not, and `levels_changed` says the instances of each level are others.
    fn of(group: &CharacterGroup, levels_changed: bool) -> Give {
        if !group.resend && !levels_changed {
            Give::Palettes
        } else if group.as_move && !levels_changed {
            Give::Move
        } else {
            Give::Whole
        }
    }
}

/// The palettes `given` (one per listed instance, `instances` in the same order) to the
/// skinned item `item` of the level `level`, of the instances whose level `levels` says is
/// that one: with their matrices when `resend` (the list or the levels changed since the
/// frame before), each in its place otherwise ([`send_palettes`]: `order` says where the
/// renderer keeps each instance of the list the item was last given whole). Given whole, the
/// list is sorted by ground cell again: where each instance is now is returned, for the item
/// to keep. With every instance at one level this is what one item of a model without levels
/// was given; a list whose palettes do not match its instances (a wearer not posed this
/// frame) goes whole to the finest level, as before.
fn send_at_level(
    lists: &mut Lists<'_>,
    item: vc::ItemId,
    (level, levels): (usize, &[usize]),
    instances: &[Mat4],
    order: &[u32],
    given: &[Cow<'_, [Mat4]>],
    give: Give,
) -> Result<(usize, Option<Vec<u32>>), String> {
    let places = skinned_lod::at_level(levels, level);
    let whole = places.len() == instances.len() && places.len() == given.len();
    let matched = levels.len() == instances.len() && given.len() == instances.len();
    if whole || !matched {
        if !whole && level != 0 {
            return Ok((0, None));
        }
        if give != Give::Palettes {
            return lists
                .skinned(item, instances, &as_slices(given), give)
                .map(|_| (given.len(), Some(vc::Renderer::instance_order(instances))));
        }
        return send_palettes(lists, item, order, &as_slices(given)).map(|n| (n, None));
    }
    let mine: Vec<&[Mat4]> = places
        .iter()
        .filter_map(|&i| given.get(i).map(|c| &**c))
        .collect();
    if give != Give::Palettes {
        let at: Vec<Mat4> = places
            .iter()
            .filter_map(|&i| instances.get(i).copied())
            .collect();
        lists
            .skinned(item, &at, &mine, give)
            .map(|_| (mine.len(), Some(vc::Renderer::instance_order(&at))))
    } else {
        send_palettes(lists, item, order, &mine).map(|n| (n, None))
    }
}

/// The steering wheels of `vehicle`'s seats that name a node of its model, each node once.
fn steering_nodes(
    vehicle: &gamecraft_world::Vehicle,
) -> Vec<(&gamecraft_world::SteeringWheel, &str)> {
    let mut out: Vec<(&gamecraft_world::SteeringWheel, &str)> = Vec::new();
    for wheel in vehicle
        .seats
        .iter()
        .filter_map(|s| s.steering_wheel.as_ref())
    {
        if let Some(node) = wheel.node.as_deref()
            && !out.iter().any(|(_, had)| *had == node)
        {
            out.push((wheel, node));
        }
    }
    out
}

/// The turn of a steering wheel by `deg` degrees about its axis through its centre, in the
/// vehicle's own frame: where [`gamecraft_world::SteeringWheel::carried`] puts each point.
fn steering_frame(wheel: &gamecraft_world::SteeringWheel, deg: f64) -> DMat4 {
    let to = |p: [f64; 3]| DVec3::from_array(wheel.carried(deg, p));
    let [x, y, z] = wheel.at;
    let at = DVec3::from_array(wheel.at);
    DMat4::from_cols(
        (to([x + 1.0, y, z]) - at).extend(0.0),
        (to([x, y + 1.0, z]) - at).extend(0.0),
        (to([x, y, z + 1.0]) - at).extend(0.0),
        at.extend(1.0),
    ) * DMat4::from_translation(-at)
}

/// Puts `value` in `map` for `id`, or takes what is there out for `None`.
fn keep<T>(map: &mut BTreeMap<EntityId, T>, id: EntityId, value: Option<T>) {
    match value {
        Some(value) => {
            map.insert(id, value);
        }
        None => {
            map.remove(&id);
        }
    }
}

/// The motion to pose the character `id` of the last synced `world` with: what the host hands
/// over of its body ([`WorldRenderer::set_bodies`]) under its measures and facing; standing
/// tall and still for a character the host says nothing of, or that the world no longer has.
fn motion_of(world: Option<&World>, id: EntityId, body: BodyMotion) -> Motion {
    let Some(e) = world.and_then(|w| w.entity(id)) else {
        return Motion::default();
    };
    e.character()
        .map_or(Motion::default(), |c| body.motion(c, e.rotation_y_deg))
}

/// The palette of a body drawn as the viewer's own in the first person: the skin of the head
/// and of the neck ([`Skeleton::head_and_neck`]) shrinks to a point at each of their joints
/// ([`Skeleton::palette_hiding`]), the rest of the body as it is posed under `fit`.
fn palette_hiding_head(rig: &CharacterRig, globals: &[Mat4], fit: Mat4) -> Vec<Mat4> {
    palette_hiding_set(rig, globals, fit, &rig.skeleton.head_and_neck())
}

/// [`palette_hiding_head`] for a body that lies: the upper body is left out with the head
/// ([`gamecraft_render::pose::Skeleton::lying_hidden`]).
fn palette_hiding_lying(rig: &CharacterRig, globals: &[Mat4], fit: Mat4) -> Vec<Mat4> {
    palette_hiding_set(rig, globals, fit, &rig.skeleton.lying_hidden())
}

fn palette_hiding_set(
    rig: &CharacterRig,
    globals: &[Mat4],
    fit: Mat4,
    hidden: &[usize],
) -> Vec<Mat4> {
    let mut flags = vec![false; rig.skeleton.joints.len()];
    for j in hidden {
        if let Some(flag) = flags.get_mut(*j) {
            *flag = true;
        }
    }
    rig.skeleton.palette_hiding(globals, fit, &flags)
}

/// The sprites the renderer is given of `sprites`: those that are shown, at most
/// `vc::MAX_SPRITES` of them, in id order.
fn shown_sprites(sprites: &[BuiltSprite]) -> Vec<vc::Sprite> {
    sprites
        .iter()
        .filter(|s| s.shown)
        .map(|s| s.vc)
        .take(vc::MAX_SPRITES)
        .collect()
}

/// The sentence that says how many shown sprites of `sprites` the renderer is not given, when
/// more are shown than it draws.
fn sprites_left_out(sprites: &[BuiltSprite]) -> Option<String> {
    let over = sprites
        .iter()
        .filter(|s| s.shown)
        .count()
        .saturating_sub(vc::MAX_SPRITES);
    (over > 0).then(|| {
        format!(
            "{over} sprite{} left out: a picture draws at most {}",
            if over == 1 { " was" } else { "s were" },
            vc::MAX_SPRITES
        )
    })
}

/// The sentence of a map the renderer cannot hold.
fn cannot_hold(e: &Entity, why: impl std::fmt::Display) -> String {
    format!(
        "Entity {} \"{}\" has a tile map the renderer cannot hold, so it is not drawn: {why}",
        e.id, e.name
    )
}

/// Lets the renderer go of the map of `b` while it holds it: the tile pass draws nothing of
/// it. A hidden map (`visible: false`) is let go, and shown again by an `add_map`.
fn hide_map(r: &mut vc::Renderer, b: &mut BuiltTileMap) {
    if let Some(vc) = b.vc.take() {
        r.remove_tile_map(vc);
    }
}

/// Adds the map of `b` to the renderer where its entity stands, with every tile: one write
/// (a map that was hidden, or a new one). `false` when the renderer cannot hold it, which is
/// said.
fn add_map(
    r: &mut vc::Renderer,
    b: &mut BuiltTileMap,
    vc_map: &vc::TileMap,
    map: &TileMap,
    e: &Entity,
    problems: &mut Vec<String>,
) -> bool {
    match r.add_tile_map(vc_map, &sheets::vc_tiles(map)) {
        Ok(vc) => {
            b.vc = Some(vc);
            b.placed = *vc_map;
            b.map = map.clone();
            true
        }
        Err(why) => {
            problems.push(cannot_hold(e, why));
            false
        }
    }
}

/// Sets the map of `b` again where its entity stands, with every tile: one write (it moved).
/// `false` when the renderer cannot hold it any more, which is said.
fn set_again(
    r: &mut vc::Renderer,
    b: &mut BuiltTileMap,
    vc: vc::TileMapId,
    vc_map: &vc::TileMap,
    map: &TileMap,
    e: &Entity,
    problems: &mut Vec<String>,
) -> bool {
    match r.set_tile_map(vc, vc_map, &sheets::vc_tiles(map)) {
        Ok(()) => {
            b.placed = *vc_map;
            b.map = map.clone();
            true
        }
        Err(why) => {
            r.remove_tile_map(vc);
            b.vc = None;
            problems.push(cannot_hold(e, why));
            false
        }
    }
}

/// Brings `b`, a map the build before kept, to `map` as the world has it now: hidden (the
/// renderer lets go of it), or shown where its entity stands: in its place when it did not
/// move and its sheet was not cut again nor given another image (`redrawn`), its changed
/// cells costing their chunks alone; set again with every tile when it moved or `redrawn`
/// (its cells are frame rects of another layout); added with every tile when it was hidden.
/// `None` when the renderer cannot hold it, which is said (`Scene::sheets`).
fn keep_map(
    r: &mut vc::Renderer,
    mut b: BuiltTileMap,
    vc_map: &vc::TileMap,
    map: &TileMap,
    e: &Entity,
    redrawn: bool,
    problems: &mut Vec<String>,
) -> Option<BuiltTileMap> {
    if !map.visible {
        hide_map(r, &mut b);
        b.placed = *vc_map;
        b.map = map.clone();
        return Some(b);
    }
    let kept = match b.vc {
        Some(vc) if !redrawn && sheets::same_place(&b.placed, vc_map) => {
            let (cells, tiles) = sheets::cell_changes(&b.map.tiles, &map.tiles, map.cells[0]);
            if !cells.is_empty() {
                r.set_tiles(vc, &cells, &tiles);
            }
            b.map = map.clone();
            true
        }
        Some(vc) => set_again(r, &mut b, vc, vc_map, map, e, problems),
        None => add_map(r, &mut b, vc_map, map, e, problems),
    };
    kept.then_some(b)
}

/// What of an entity the scene's geometry is built from. A character's position and rotation
/// are left out (unless it also has a shape or a plant): a character that walks moves its
/// instance (its capsule's or its model's), it does not rebuild the scene.
#[derive(PartialEq)]
struct DrawnEntity {
    id: EntityId,
    pose: Option<([f64; 3], Orientation)>,
    scale: Scale,
    shape: Option<Shape>,
    plant: Option<Plant>,
    character: Option<Character>,
    model: Option<Model>,
    /// What is drawn of the slots of its `weapons` ([`drawn_slots`]): a model, and the sockets
    /// it is held and stowed at. Which slot is in the hands is not here: that moves the
    /// instances, it does not rebuild ([`CharacterGroup::placed_in`]).
    slots: Vec<DrawnSlot>,
    road: Option<Road>,
    water: Option<Water>,
    cable: Option<Cable>,
    decal: Option<Decal>,
    /// Its `vehicle`: its wheels are drawn where the simulation has them
    /// ([`crate::wheels`]), and a vehicle added to an entity is a rebuild.
    vehicle: Option<Vehicle>,
    glow: Option<Glow>,
    sprite: Option<Sprite>,
    /// Its `tilemap` without the content of its tiles ([`sheets::head`]): a changed tile
    /// costs its chunk alone, not a rebuild.
    tilemap: Option<TileMap>,
    /// The soil it carries, as it is heaped ([`mound::carried`]): the volume's bits and the
    /// soil. A load that comes, goes or changes is a rebuild: its mound is made again
    /// ([`Scene::loads`]).
    load: Option<(u64, String)>,
}

/// What the picture takes from a slot of a `weapons` component: its model and the sockets of
/// the character's model it is held at and stowed on.
#[derive(Clone, PartialEq)]
struct DrawnSlot {
    model: Option<String>,
    held_socket: Option<String>,
    stowed_socket: Option<String>,
}

/// The load of `e` as its heap takes it ([`mound::carried`]): the volume's bits and the soil.
fn drawn_load(e: &Entity) -> Option<(u64, String)> {
    mound::carried(e).map(|load| (load.volume_m3.to_bits(), load.soil.clone()))
}

/// The slots of `e`'s `weapons` as the picture takes them ([`DrawnSlot`]); empty without a
/// `weapons` component. Their models are drawn on the sockets of `e`'s model, so an entity
/// whose model is hidden shows none of them ([`Scene::models`]).
fn drawn_slots(e: &Entity) -> Vec<DrawnSlot> {
    e.weapons()
        .map(|weapons| {
            weapons
                .slots
                .iter()
                .map(|slot| DrawnSlot {
                    model: slot.model.clone(),
                    held_socket: slot.held_socket.clone(),
                    stowed_socket: slot.stowed_socket.clone(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether an entity draws anything (a zone, a light or tags alone draw nothing; a shape or a
/// model with `visible: false` neither, in anything: items, far levels). A character draws its
/// model, or its capsule when it has no model: with a hidden model it draws nothing, and no
/// capsule takes the model's place; with `visible: false` itself it draws nothing either (since
/// 2026-12-07: the unseen driver of a car). A hidden sprite or tile map still counts: it is shown and
/// hidden without a rebuild ([`WorldRenderer::move_sprites`],
/// [`WorldRenderer::refresh_tiles`]), so the scene's key keeps the entity. A hidden glow does
/// not: its item is made again.
fn draws(e: &Entity) -> bool {
    e.visible_shape().is_some()
        || e.standing_plant().is_some()
        || e.visible_model().is_some()
        || (e.character().is_some_and(|c| c.visible) && e.model().is_none())
        || e.road().is_some()
        || e.water().is_some()
        || e.cable().is_some()
        || e.decal().is_some()
        // The wheels of a vehicle are drawn whatever else of it is.
        || e.vehicle().is_some_and(|v| !v.wheels.is_empty())
        || e.visible_glow().is_some()
        || e.sprite().is_some()
        || e.tile_map().is_some()
}

/// Whether `e` draws a sprite or a tile map and nothing else: both are placed again at every
/// sync from the entity's pose, so it moves without a rebuild.
fn pictures_only(e: &Entity) -> bool {
    (e.sprite().is_some() || e.tile_map().is_some())
        && e.visible_shape().is_none()
        && e.standing_plant().is_none()
        && e.character().is_none()
        && e.model().is_none()
        && e.road().is_none()
        && e.water().is_none()
        && e.cable().is_none()
        && e.decal().is_none()
        && e.vehicle().is_none()
        && e.visible_glow().is_none()
}

impl DrawnEntity {
    /// What of `e` is drawn; `None` when it draws nothing (a zone, a light, tags).
    fn of(e: &Entity) -> Option<DrawnEntity> {
        let (shape, plant, character, cable) = (
            e.visible_shape(),
            e.standing_plant(),
            e.character(),
            e.cable(),
        );
        if !draws(e) {
            return None;
        }
        // What moves its instances between rebuilds: a character without a shape or a plant
        // (its body or its model), an entity that is only a cable (its tube follows the
        // entities it hangs between), and one that is only a picture, a sprite or a tile map
        // (`move_sprites`, `refresh_tiles`): a layer a script slides does not rebuild.
        let it_walks = walks(e) || pictures_only(e);
        let cable_only = cable_only(e);
        Some(DrawnEntity {
            id: e.id,
            pose: (!it_walks && !cable_only).then_some((e.position, e.orientation())),
            scale: e.scale,
            shape: shape.cloned(),
            plant: plant.cloned(),
            character: character.cloned(),
            model: e.model().cloned(),
            slots: drawn_slots(e),
            road: e.road().cloned(),
            water: e.water().cloned(),
            cable: cable.cloned(),
            decal: e.decal().cloned(),
            vehicle: e.vehicle().cloned(),
            // Shown or hidden: which it is costs no rebuild, so the key does not say.
            glow: e.visible_glow().cloned(),
            sprite: e.sprite().cloned(),
            tilemap: e.tile_map().map(sheets::head),
            load: drawn_load(e),
        })
    }

    /// Whether `e` draws the same as this.
    fn is(&self, e: &Entity) -> bool {
        let walks = self.pose.is_none();
        self.id == e.id
            && self.scale == e.scale
            && self.shape.as_ref() == e.visible_shape()
            && self.plant.as_ref() == e.standing_plant()
            && self.character.as_ref() == e.character()
            && self.model.as_ref() == e.model()
            && self.slots == drawn_slots(e)
            && self.road.as_ref() == e.road()
            && self.water.as_ref() == e.water()
            && self.cable.as_ref() == e.cable()
            && self.decal.as_ref() == e.decal()
            && self.vehicle.as_ref() == e.vehicle()
            && self.glow.as_ref() == e.visible_glow()
            && match (self.sprite.as_ref(), e.sprite()) {
                (Some(a), Some(b)) => sheets::same_picture(a, b),
                (None, None) => true,
                _ => false,
            }
            && match (self.tilemap.as_ref(), e.tile_map()) {
                (Some(a), Some(b)) => sheets::same_head(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.load == drawn_load(e)
            && (walks || self.pose == Some((e.position, e.orientation())))
    }
}

/// What the scene's geometry was built from; a sync with the same skips the rebuild. The
/// height field is derived from the terrain recipe, so the recipe and the field's shape stand
/// for its samples (comparing millions of samples every frame would not be cheap).
struct GeometryKey {
    terrain: Option<Terrain>,
    heights: Option<FieldShape>,
    /// The ground a tool moved (`World::soil`, `docs/design/soil.md`): the layer is sparse,
    /// so it is compared as it is; another layer is another ground (the chunks, the roads).
    soil: Option<gamecraft_world::SoilLayer>,
    /// The world's soils: a soil that comes, goes or wears another layer repaints the moved
    /// ground, without the layer changing.
    soils: std::collections::BTreeMap<String, gamecraft_world::SoilEntry>,
    entities: Vec<DrawnEntity>,
    /// The world's sheets ([`Scene::sheets`]): another cut or image of a sheet redraws every
    /// sprite and tile map that shows it, and no entity changes.
    sheets: BTreeMap<String, Sheet>,
    /// [`WorldRenderer::provide_asset`] calls so far: a new file rebuilds.
    assets: u64,
}

/// The grid of a height field, without its samples.
#[derive(Clone, Copy, PartialEq)]
struct FieldShape {
    cols: usize,
    rows: usize,
    cell_m: f64,
    min: [f64; 2],
    layers: usize,
}

impl FieldShape {
    fn of(h: &HeightField) -> FieldShape {
        FieldShape {
            cols: h.cols(),
            rows: h.rows(),
            cell_m: h.cell_m(),
            min: h.min(),
            layers: h.layer_count(),
        }
    }
}

impl GeometryKey {
    fn of(world: &World, heights: Option<&HeightField>, assets: u64) -> GeometryKey {
        GeometryKey::of_shape(world, heights.map(FieldShape::of), assets)
    }

    /// [`Self::of`] with the height field's grid as it was stood for it.
    fn of_shape(world: &World, heights: Option<FieldShape>, assets: u64) -> GeometryKey {
        GeometryKey {
            terrain: world.terrain.clone(),
            heights,
            soil: world.soil.clone(),
            soils: world.soils.clone(),
            entities: {
                // Where a body the simulation moves stands is not of the key: its instances
                // follow it ([`GeometryKey::matches_changed`], [`WorldRenderer::move_shapes`]).
                let moved = moved_by_the_simulation(world);
                world
                    .entities()
                    .filter_map(|e| {
                        let mut drawn = DrawnEntity::of(e)?;
                        if rolls(e, &moved) {
                            drawn.pose = None;
                        }
                        Some(drawn)
                    })
                    .collect()
            },
            sheets: world.sheets.clone(),
            assets,
        }
    }

    /// Whether the terrain, the height field, the moved ground, the sheets and the assets are
    /// those the key was made from.
    fn same_inputs(&self, world: &World, heights: Option<&HeightField>, assets: u64) -> bool {
        self.same_scene_inputs(world, heights, assets)
            && self.soil == world.soil
            && self.soils == world.soils
    }

    /// [`Self::same_inputs`] without the moved ground: the terrain's recipe, the height
    /// field's shape, the sheets and the assets. True while only the soil layer or the soils
    /// table changed, which redraw the chunks they touched alone (`renderer/ground.rs`).
    fn same_scene_inputs(&self, world: &World, heights: Option<&HeightField>, assets: u64) -> bool {
        self.terrain == world.terrain
            && self.heights == heights.map(FieldShape::of)
            && self.sheets == world.sheets
            && self.assets == assets
    }

    /// Whether `world` draws what the key says, looking at `changed` only: the entities of
    /// `world` that differ from a world every other entity of which the key already matched
    /// (`World::changed_entities_since`). Work in proportion to `changed`, not to the world.
    fn matches_changed(
        &self,
        world: &World,
        heights: Option<&HeightField>,
        assets: u64,
        changed: &[EntityId],
    ) -> bool {
        self.same_inputs(world, heights, assets)
            && changed.iter().all(|&id| {
                let kept = self.entities.binary_search_by_key(&id, |k| k.id).ok();
                same_drawn(kept.and_then(|i| self.entities.get(i)), world.entity(id))
            })
    }

    /// What [`Self::matches_changed`] says of `world` for a key made of `before` with the
    /// height field's grid `shape` and the same assets, without making the key: the inputs
    /// are compared world with world, and of `before` only the `changed` entities are looked
    /// at, each as the key would have kept it ([`Self::of_shape`]). Work in proportion to
    /// `changed`, where the key costs a walk over the world and a copy of all it draws.
    fn same_but_for(
        before: &World,
        shape: Option<FieldShape>,
        world: &World,
        heights: Option<&HeightField>,
        changed: &[EntityId],
    ) -> bool {
        before.terrain == world.terrain
            && shape == heights.map(FieldShape::of)
            && before.sheets == world.sheets
            && before.soil == world.soil
            && before.soils == world.soils
            && changed.iter().all(|&id| {
                let kept = before.entity(id).and_then(|e| {
                    let mut drawn = DrawnEntity::of(e)?;
                    if rolls_when_moved(e) && moved_one(before, e) {
                        drawn.pose = None;
                    }
                    Some(drawn)
                });
                same_drawn(kept.as_ref(), world.entity(id))
            })
    }

    /// Whether `world` draws what the key says, looking at every entity.
    fn matches(&self, world: &World, heights: Option<&HeightField>, assets: u64) -> bool {
        if !self.same_inputs(world, heights, assets) {
            return false;
        }
        let mut drawn = world.entities().filter(|e| draws(e));
        self.entities
            .iter()
            .all(|k| drawn.next().is_some_and(|e| k.is(e)))
            && drawn.next().is_none()
    }
}

/// Whether the entity a key kept as `kept` (`None`: it drew nothing, or was not there) and
/// the entity `now` of another world (`None`: it is gone) draw the same.
fn same_drawn(kept: Option<&DrawnEntity>, now: Option<&Entity>) -> bool {
    match (kept, now) {
        (Some(k), Some(e)) => draws(e) && k.is(e),
        (None, Some(e)) => !draws(e),
        (Some(_), None) => false,
        (None, None) => true,
    }
}

/// Brings the ids of the vehicles up to date with `world` ([`WorldRenderer::vehicles`]): for
/// the `changed` entities only, or from every entity when there is no change list or no set
/// yet.
fn update_vehicles(
    set: &mut Option<BTreeSet<EntityId>>,
    world: &World,
    changed: Option<&[EntityId]>,
) {
    match (set.as_mut(), changed) {
        (Some(set), Some(changed)) => {
            for &id in changed {
                if world.entity(id).is_some_and(|e| e.vehicle().is_some()) {
                    set.insert(id);
                } else {
                    set.remove(&id);
                }
            }
        }
        _ => {
            *set = Some(
                world
                    .entities()
                    .filter(|e| e.vehicle().is_some())
                    .map(|e| e.id)
                    .collect(),
            );
        }
    }
}

/// Brings the lights kept per entity up to date with `world`: for the `changed` entities only,
/// or from every entity when there is no change list or no map yet. Whether the lights differ.
fn update_spots(
    map: &mut Option<BTreeMap<EntityId, light::Spot>>,
    world: &World,
    changed: Option<&[EntityId]>,
    lamps: &BTreeMap<EntityId, light::Lamp>,
    look: Option<(EntityId, [f64; 3])>,
) -> bool {
    let spot_of = |e: &gamecraft_world::Entity| {
        light::spot_of(
            e,
            lamps.get(&e.id),
            look.filter(|(id, _)| *id == e.id).map(|(_, v)| v),
        )
    };
    match (map.as_mut(), changed) {
        (Some(map), Some(changed)) => {
            let mut any = false;
            for &id in changed {
                match world.entity(id).and_then(spot_of) {
                    Some(spot) => any |= map.insert(id, spot.clone()).as_ref() != Some(&spot),
                    None => any |= map.remove(&id).is_some(),
                }
            }
            any
        }
        _ => {
            *map = Some(
                world
                    .entities()
                    .filter_map(|e| Some((e.id, spot_of(e)?)))
                    .collect(),
            );
            true
        }
    }
}

/// Minutes of game time the picture's environment follows the clock in: a world with a running
/// clock changes its time of day every tick, and the sun, the sky and the water are set again
/// once per step of this length, not once per frame (the sun moves a quarter of a degree in a
/// minute; `design/clock.md`).
const PICTURE_TIME_STEP_MIN: f64 = 1.0;

/// The environment as the picture's caches compare it: everything as it is, except the time of
/// day, which counts in steps of [`PICTURE_TIME_STEP_MIN`], and the wetness of the ground,
/// which the picture does not read (a drying ground changes it every tick, and would set the
/// sun, the sky and the water again every frame for nothing). A time that is not a number
/// reads as midnight.
/// The turbidity of a world that sets none: the renderer's clear day.
const DEFAULT_TURBIDITY: f64 = 2.5;

fn picture_key(env: &Environment) -> Environment {
    let mut key = env.clone();
    let minutes = (env.time_of_day_h * 60.0 / PICTURE_TIME_STEP_MIN).floor();
    key.time_of_day_h = if minutes.is_finite() {
        minutes * PICTURE_TIME_STEP_MIN / 60.0
    } else {
        0.0
    };
    key.wetness = None;
    key
}

/// Whether the water surface must be planned again: the environment is not the one it was
/// planned under ([`picture_key`]), or a `changed` entity has (or had, in `before`) a water
/// component; without a change list, always.
fn water_dirty(
    planned_under: Option<&Environment>,
    world: &World,
    before: Option<&World>,
    changed: Option<&[EntityId]>,
) -> bool {
    planned_under.map(picture_key).as_ref() != Some(&picture_key(&world.environment))
        || match (changed, before) {
            (Some(changed), Some(before)) => changed.iter().any(|&id| {
                let has_water = |w: &World| w.entity(id).is_some_and(|e| e.water().is_some());
                has_water(world) || has_water(before)
            }),
            _ => true,
        }
}

/// A species' uploaded textures.
#[derive(Clone, Copy)]
struct PlantTextures {
    atlas: vc::TextureId,
    atlas_normal: Option<vc::TextureId>,
    bark: vc::TextureId,
    bark_normal: vc::TextureId,
}

/// Draws GameCraft worlds with VisionCraft's renderer on one wgpu device.
///
/// [`WorldRenderer::sync`] makes the renderer's scene match a world; [`WorldRenderer::render`]
/// draws it offscreen and reads the pixels back; [`WorldRenderer::draw`] records a live frame
/// into a window's surface (after [`WorldRenderer::resize`] and
/// [`WorldRenderer::set_quality`]).
pub struct WorldRenderer {
    renderer: vc::Renderer,
    device: wgpu::Device,
    /// The queue the device's textures are written with (the sprites' images).
    queue: wgpu::Queue,
    blit: Blit,
    /// The pipeline of the sprites drawn over a frame (a held view's overlay and face,
    /// [`crate::sprites`]).
    sprites: Sprites,
    /// The images the sprites show, decoded and uploaded once.
    sprite_textures: SpriteTextures,
    /// What to draw of a held item's view over every live frame and picture
    /// ([`WorldRenderer::set_held_view`]).
    held_view: Option<HeldViewFrame>,
    /// What the HUD shows, drawn over the world and the held view ([`WorldRenderer::set_hud`]).
    hud: Option<crate::hud::HudFrame>,
    /// The loading screen, drawn over everything while loading ([`WorldRenderer::set_loading`]).
    loading: Option<crate::loading::LoadingFrame>,
    /// The inventory screen, drawn over everything in the HUD's place while it is open
    /// ([`WorldRenderer::set_inventory`]).
    inventory: Option<crate::inventory::InventoryFrame>,
    /// The menu, drawn over everything while it is open ([`WorldRenderer::set_menu`]).
    menu: Option<crate::menu::MenuFrame>,
    /// Panels beside the world, drawn over the HUD ([`WorldRenderer::set_panels`]).
    panels: Option<crate::panel::PanelFrame>,
    /// What is drawn over the world at world anchors: the game master's badges and the
    /// mode's lines ([`WorldRenderer::set_overlay`]).
    overlay: Option<crate::overlay::OverlayFrame>,
    /// The palette and the text size of the interface ([`WorldRenderer::set_ui`]).
    theme: crate::theme::Theme,
    /// How the engine's own words of the screens become text, in the language in use
    /// ([`WorldRenderer::set_ui`]).
    texts: Arc<dyn Translate + Send + Sync>,
    /// The interface layer: egui's context and painters and the pack images it shows.
    ui: crate::ui::Ui,
    /// What could not be drawn of the held view in the last frame, as a sentence; `None` when
    /// everything was.
    held_view_problem: Option<String>,
    /// What the interface of the last frame or picture left out or could not draw, one
    /// sentence each (a menu's, the HUD's, a layer that was not painted); its first is
    /// `held_view_problem` when nothing else was.
    ui_problems: Vec<String>,
    /// The map screen over every live frame and picture ([`WorldRenderer::set_map`]).
    map: map_screen::MapScreen,
    /// The live targets' size, pixels.
    size: (u32, u32),
    /// Streaming cells near the viewer (`docs/design/streaming.md`;
    /// [`WorldRenderer::set_streaming`]): the rule that decides which cells are resident, or
    /// `None` when the whole world is, as it always was.
    streaming: Option<Streamer>,
    /// The resident cells' view of the world the scene was built from at the last sync
    /// ([`WorldRenderer::sync`], [`WorldRenderer::restream`]): the view, and the cells and
    /// the characters it was made for. `None` while streaming is off, and from a frame that
    /// found the view among other cells until the sync that builds for them.
    stream_view: Option<StreamView>,
    /// What the last build kept of the world for the streamer's sake, and left out.
    stream_counts: StreamingCounts,
    /// What the last change of the resident cells cost
    /// ([`gamecraft_project::streaming::StreamCost`]), for the report
    /// ([`WorldRenderer::streaming`]); `None` before any.
    stream_cost: Option<StreamCost>,
    /// Whether the streamer's cells changed by a live frame's budgets and the change was not
    /// built yet: the next build says so in its cost ([`StreamCost::budgeted`]).
    stream_budgeted: bool,
    /// The scene in parts, while cells are streamed ([`WorldRenderer::rebuild_parts`]):
    /// `None` while the whole world is drawn from one build, before the streamer's first
    /// update and when streaming is off.
    stream_parts: Option<StreamParts>,
    /// The near meshes of plant recipes, kept from one part of the scene to the next
    /// ([`crate::stream_scene::PlantMeshes`]).
    plant_meshes: PlantMeshes,
    /// What the scene's builds uploaded since the renderer was made (AGENTS.md rule 18): a
    /// count for tests and measurements ([`WorldRenderer::terrain_chunk_uploads`]).
    uploads: UploadCounts,
    /// What the last whole build drew for the ground, by chunk: what a change of the moved
    /// ground replaces where it stands (`renderer/ground.rs`).
    ground_drawn: GroundDrawn,
    /// How many times a change of the moved ground rebuilt the chunks it touched alone
    /// ([`WorldRenderer::rebuild_ground`]): the partial builds, apart from
    /// [`WorldRenderer::rebuild_count`].
    ground_rebuilds: u64,
    /// How many instance lists were given to the renderer whole since it was made
    /// ([`give_instances`], [`WorldRenderer::instance_lists`]): each is a scene change
    /// to it, so a count for tests and measurements (AGENTS.md rule 18). Shared with the
    /// methods that borrow the renderer and the scene apart.
    /// With it, how many instances that follow the simulation were written in their place,
    /// where a whole list would have been given ([`move_models::place_list`],
    /// [`WorldRenderer::instance_writes`]).
    instance_lists: Arc<ListCounts>,
    /// How many times the pose of a body that has fallen was made again for a picture
    /// ([`collapse_pose::of_own`], [`collapse_pose::of_clip`]): a count for tests and
    /// measurements, no clock. A body that lies still needs it made once, not per picture.
    fallen_posed: std::cell::Cell<u64>,
    /// How many character groups [`WorldRenderer::place_fallen`] looked at again for a picture
    /// between two syncs: a count for tests and measurements.
    fallen_placed: std::cell::Cell<u64>,
    /// The bodies the character lists were last made for otherwise than the document alone
    /// places them, by entity ([`WorldRenderer::placements_in`]): a sync ends with what its own
    /// placing saw, and a picture in which the bodies say the same places them again for
    /// nothing, and is skipped ([`WorldRenderer::place_fallen`]).
    placed_for: Option<BTreeMap<EntityId, PlacedFor>>,
    /// The entities of the mounted world that are vehicles, kept level with it by every sync
    /// from the entities that changed, as the lights are ([`update_vehicles`]): what a frame
    /// places the wheels and the mounts of ([`WorldRenderer::place_wheels`]) without walking
    /// the world. `None` before the first sync.
    vehicles: Option<BTreeSet<EntityId>>,
    /// The environment and whether lamps shone at the last sync: unchanged, nothing is set.
    environment: Option<(Environment, bool)>,
    /// The lights handed to the renderer at the last sync.
    spots: Vec<light::Spot>,
    /// Lights the renderer had to leave out at the last change of the lights, as a sentence.
    light_problem: Option<String>,
    /// The character left out of the picture (a first-person view's own body).
    hidden: Option<EntityId>,
    /// How that character's weapon is held this frame, when the view is through its eyes
    /// ([`WorldRenderer::set_held`]); `None`, its attachments stay where its body would be.
    held: Option<Held>,
    /// What the hidden character carries (its weapon, how it is held, its sight), worked out
    /// at the last sync ([`held::carried`]).
    carried: Option<Carried>,
    /// The eyepiece of a telescopic or a magnified sight the eye looks through, as the last
    /// placing of the held weapon left it ([`crate::scope`]); `None` when it looks at anything
    /// else, and cleared before every placing, so it belongs to the last frame or picture
    /// alone (a view that holds nothing, or is not through a character's eyes, leaves none).
    scope: Option<ScopeFrame>,
    /// The optic looked through, where it would be drawn if it were (its group, its place in
    /// the group's list, its matrix), as the last [`Self::place_held`] left it: the model is
    /// out of the picture, but its dot is drawn from there, on the sight's line.
    held_lens_frame: Option<(usize, usize, Mat4)>,
    /// What the hidden character shows on its weapon that the last [`Self::place_held`] left
    /// out of the picture ([`crate::scope::left_out`]): the optic looked through, and through
    /// a magnified one everything on the held frame ([`crate::scope::ScopeFrame::magnified`]).
    /// Each as its group and its place in the group's list ([`Self::held_groups`]). No dot is
    /// drawn of them but the optic's.
    held_out: Vec<(usize, usize)>,
    /// For every model shown on the hidden character's weapon, its frame relative to the
    /// weapon's own ([`attachments::relative`]), by mount, at the last sync: the weapon itself
    /// at the identity, and what is mounted on it. A slot's model has nothing mounted on it.
    held_frames: Vec<(Mount, DMat4)>,
    /// The weapons each character has in its hands while the world plays, by entity, as the
    /// host handed them over ([`Self::set_hands`]): a character not named here is on its
    /// document's `active` slot, switching nothing.
    hands: BTreeMap<EntityId, Hands>,
    /// The character group and listed instance pairs [`Self::place_held`] put on the held
    /// frame for the frame being drawn (their frames include the kick of a shot): the
    /// dots of their optics ([`Self::reticle_dots`]) are taken from there. Empty when nothing
    /// is held.
    held_groups: Vec<(usize, usize)>,
    /// The muzzle of the held weapon in the world at the last frame placed: where its flash
    /// shows; `None` when nothing is held or its muzzle is not known, and the flash of the
    /// hidden character then has no quad.
    held_muzzle: Option<[f64; 3]>,
    /// The frame of the held weapon at the last frame or picture placed: world space from the
    /// weapon's own axes, where what it carries is held ([`Self::place_held`], with the kick
    /// of its latest shot); `None` when nothing was placed on the held frame. Through a
    /// magnified sight the picture leaves the weapon out ([`crate::scope::ScopeFrame::magnified`])
    /// and the frame is where it is held all the same: its flash shows at its muzzle and the
    /// loose parts of the hidden character are handed over from its sockets
    /// ([`Self::held_frame`]).
    held_frame: Option<DMat4>,
    /// Where the eye of the view was at the last frame or picture placed, world space
    /// ([`Self::place_held`]): the viewer's own body is moved so that its right eye is it
    /// (`hold::Skeleton::hold_given`).
    view_eye: DVec3,
    /// How far up that view looked, degrees ([`Self::place_held`]): as it looks down the
    /// viewer's own body goes under its eye ([`crate::eye_follow`]).
    view_pitch_deg: f32,
    /// The handover of each loose part of the hidden character, by the simulation's number of
    /// the part ([`parts::Handover`]): taken at the first frame the part is seen with its
    /// weapon held, kept until the part goes.
    handovers: BTreeMap<u64, parts::Handover>,
    /// The loose parts as the last frame or picture drew them ([`Self::drawn_loose_parts`]).
    drawn: Vec<parts::DrawnPart>,
    /// The box of everything with a place that the last build draws, the models' own boxes
    /// included; the near and far planes of a camera outside it come from it.
    scene: Option<(DVec3, DVec3)>,
    /// The height of the endless ground at the last build, when there is one.
    ground: Option<f64>,
    /// The height of the sea at the last sync, when there is one.
    sea_level: Option<f64>,
    /// How many times the scene's geometry was built.
    rebuilds: u64,
    /// How many instances of models followed the bodies the simulation moves, placed again
    /// between builds ([`WorldRenderer::move_models`]).
    model_moves: u64,
    units: Option<UnitMeshes>,
    /// The unit wheel ([`mesh::wheel`]) on the GPU, when it could be uploaded: without it the
    /// wheels of a vehicle that have no node of their own are not drawn.
    wheel_meshes: Option<WheelUnit>,
    /// What the simulation says of the wheels of each vehicle, set by the host
    /// ([`WorldRenderer::set_wheels`]); a vehicle not in it shows its wheels as the document
    /// has them, at rest.
    wheels: BTreeMap<EntityId, Vec<WheelPose>>,
    /// What the simulation says of the ring mounts of each vehicle, set by the host
    /// ([`WorldRenderer::set_mounts`]); a vehicle not in it shows its mounts as the document
    /// has them, at rest.
    mounts: BTreeMap<EntityId, Vec<MountPose>>,
    /// The ruts the wheels of the run left in soft ground, as the host last handed them
    /// ([`WorldRenderer::set_ruts`]) and as they are drawn.
    ruts: RutDrawn,
    /// The tracks the wheels compacted into the soil layer of the world, as the last build or
    /// ground change drew them ([`crate::tracks`]).
    tracks: TrackDrawn,
    /// The water on the ground of the run ([`WorldRenderer::set_runoff`]).
    runoff: RunoffDrawn,
    /// The height field of the last build when the host gave none (the renderer built the
    /// ground itself): what the ruts are laid on between rebuilds.
    own_field: Option<std::sync::Arc<HeightField>>,
    /// Terrain chunks are shaded by the layers; the renderer still wants a material per item.
    terrain_material: vc::MaterialId,
    /// The material of every pond ([`crate::water::pond_material`]), kept for the renderer's life.
    pond_material: vc::MaterialId,
    /// The sea's entity and name at the last sync, for the statistics; `None` without a sea.
    sea_of: Option<(EntityId, String)>,
    /// How many water areas the world held at the last sync, drawn or not.
    water_areas: usize,
    /// The painted layers handed to the renderer (empty: the built-in grass, earth and rock).
    layers: gamecraft_world::Shared<TerrainLayer>,
    /// The images of the layers' materials on the GPU, by the images they were read from: one
    /// upload per distinct pair, however many layers show it ([`terrain_surface`]).
    layer_details: LayerDetails,
    /// Whether the layers are to be handed to the renderer again at the next build although
    /// the document's did not change: a file of a layer's images came, or one that could not
    /// be made yet may now be able to.
    layers_stale: bool,
    built: Built,
    /// The items of the holes and the dust of impact marks ([`crate::marks`]), kept for the
    /// renderer's life, when the shape meshes could be uploaded.
    mark_items: Option<MarkItems>,
    /// The holes' instances now, so an unchanged frame uploads nothing.
    hole_instances: Vec<Mat4>,
    /// The scuffs' instances now, as the holes'.
    scuff_instances: Vec<Mat4>,
    /// How many of the marks the last frame or picture drew stay on what they hit
    /// ([`Self::followed_drawn`]).
    marks_followed: usize,
    /// The dust's instances now, by item ([`MarkItems::dust_slot`]).
    dust_instances: Vec<Vec<Mat4>>,
    /// The effects' overlay lines now.
    tracer_lines: Vec<vc::LineVertex>,
    /// The effects last handed over ([`Self::set_effects`]): the streaks of the view's own
    /// projectiles are drawn from them once the frame has placed the weapon.
    effects: Effects,
    /// The particles of the effects' runs ([`crate::particles`]), stepped to the clock of the
    /// last [`Self::set_particles`].
    particles: crate::particles::Stepper,
    particle_scratch: Vec<vc::Particle>,
    /// What VisionCraft changed of the emitters of the last [`Self::set_particles`].
    particle_problems: Vec<String>,
    /// The dots of the reticles in view, as last placed for a frame or a picture.
    reticle_lines: Vec<vc::LineVertex>,
    /// The overlay lines tested against the scene (the tracers' and the reticles'), as last
    /// handed to the renderer; an unchanged set uploads nothing.
    tested_lines: Vec<vc::LineVertex>,
    top_lines: Vec<vc::LineVertex>,
    debug_draw: crate::debug_draw::DebugDraw,
    /// Whether the live frames carry a crosshair.
    crosshair: bool,
    synced: Option<GeometryKey>,
    /// The world of the last sync (a copy shares its entities): the next sync looks only at
    /// the entities that differ from it. `None` before the first sync.
    last_world: Option<World>,
    /// The world the last sync or the last [`Self::foretell`] was told of, and its height
    /// field's grid: what a foretelling compares the next world with.
    foretold: Option<World>,
    foretold_shape: Option<FieldShape>,
    /// The lights of the world by entity, kept between syncs and updated for the entities
    /// that changed; `None` until a sync walked the world once.
    light_spots: Option<BTreeMap<EntityId, light::Spot>>,
    /// The lamps the running simulation switched against the document's word (with the look
    /// handed over for one of them), as the last sync had them
    /// ([`WorldRenderer::set_lamps`], [`WorldRenderer::set_lamp_look`]); the entities whose
    /// lamp or look changed since wait for the next sync.
    lamps: BTreeMap<EntityId, light::Lamp>,
    lamp_look: Option<(EntityId, [f64; 3])>,
    lamps_changed: Vec<EntityId>,
    /// The surfaces the echoes of sounds found ([`WorldRenderer::set_reveals`]) as they were
    /// last handed over, and at what tick; what the last sync made of them is `echoed`.
    reveals: Vec<gamecraft_sim::sound::Reveal>,
    reveal_tick: u64,
    /// The lights the surfaces an echo found made at the last sync, empty without any.
    echoed: Vec<light::Spot>,
    /// The environment the water surface was last planned under: with the water entities
    /// unchanged and this environment unchanged, the plan stands.
    water_env: Option<Environment>,
    problems: Vec<String>,
    /// Problems of setting the renderer up, repeated with every sync.
    setup_problems: Vec<String>,
    /// What the simulation has of the characters' bodies, by entity ([`Self::set_bodies`]).
    bodies: BTreeMap<EntityId, BodyMotion>,
    /// The ground under the characters' feet, by entity ([`Self::set_feet_ground`]).
    feet_ground: BTreeMap<EntityId, FootGround>,
    /// The ground under the support elbow of a body that lies, by entity
    /// ([`Self::set_elbow_ground`]).
    elbow_ground: BTreeMap<EntityId, ElbowGround>,
    /// Where the support elbow of a body that lies stood in the last frame or picture, world
    /// axes, by entity ([`Self::support_elbow`]).
    elbows: BTreeMap<EntityId, Vec3>,
    /// Where the support wrist of each lying viewer stood, world axes ([`Self::support_wrist`]).
    wrists: BTreeMap<EntityId, Vec3>,
    /// The bodies whose upper body the first person left out in the last frame or picture,
    /// as they were posed lying ([`hold::lying_hidden_now`]): a rigid item on a joint of the
    /// set is left out with it from the next frame on.
    lying_hidden: BTreeMap<EntityId, bool>,
    /// How far each character that holds a weapon has raised it, 0 at the hip to 1 at the
    /// shoulder, by entity: eased towards what its input says ([`hold::raise`]).
    raised: BTreeMap<EntityId, f32>,
    /// What each character carried in its hands last and how far the carry pose is blended
    /// in, by entity ([`crate::carry`]): the last carry stays while the pose blends out.
    carrying: BTreeMap<EntityId, (gamecraft_sim::Carry, f32)>,
    /// What each character dragged last and how far the drag pose is blended in, by entity
    /// ([`crate::drag`]): the last drag stays while the pose blends out.
    dragging: BTreeMap<EntityId, (gamecraft_sim::Dragging, f32)>,
    /// The reloads under way, by entity ([`Self::set_reloads`]).
    reloads: BTreeMap<EntityId, ReloadPose>,
    /// The reload each body plays by a clip of its own, or played last, by entity
    /// ([`crate::reload_clip`]).
    recent_reloads: BTreeMap<EntityId, Option<reload_clip::Recent>>,
    /// What the clips of the last frame or picture did to the weapons, by entity.
    reloaded: BTreeMap<EntityId, reload_clip::Reloaded>,
    /// The clip each character plays by name, by entity ([`Self::set_plays`]).
    plays: BTreeMap<EntityId, plays::ClipPlay>,
    /// What the water drew of each character in the frames before, so that a change of pose
    /// in it is eased ([`crate::swim`]).
    waters: BTreeMap<EntityId, crate::swim::WaterState>,
    /// How each character moved tick by tick, for a host without frames, and the clock of
    /// the last of those ticks ([`Self::set_gaits`]); `None` for a window.
    gaits: Option<(f64, BTreeMap<EntityId, gamecraft_engine::GaitTrack>)>,
    /// What those ticks left of a body, by entity and model ([`crate::gait`]): worked out
    /// once for the poses of a picture.
    eased: BTreeMap<(EntityId, String), crate::gait::Eased>,
    /// How far each character's weapon is down, by entity ([`Self::set_down`]).
    downs: BTreeMap<EntityId, hold::Down>,
    /// The pose each character down and alive was last drawn lying in, by entity: what it
    /// gets up from once it is up again ([`crate::downpose`], *Getting up*).
    lying: BTreeMap<EntityId, crate::downpose::Lying>,
    /// The pose of each body that lies still, kept from the picture that made it: the record,
    /// the scale and what came of them ([`collapse_pose::Placed`]). A body dead at rest is made
    /// once, not per picture; one that breathes is made every picture, and breathes over it
    /// (`docs/design/death.md`, *Cost*).
    fallen_poses: BTreeMap<EntityId, FallenPose>,
    /// The characters that got up from lying in the frame or picture before, by entity: the
    /// first frame of getting up restarts a character's locomotion in its stance
    /// ([`LocomotionState::restart`]), the ones after step it as ever ([`crate::downpose`]).
    rising: BTreeMap<EntityId, crate::getup::Rising>,
    /// What the last frame moved of a weapon's nodes for a reload played by hand, by entity
    /// and node ([`Self::reload_offsets`]).
    reload_offsets: BTreeMap<(EntityId, String), Vec3>,
    /// What the last frame or picture did for the characters that hold a weapon in the right
    /// hand, by entity ([`WorldRenderer::hold_of`]).
    holds: BTreeMap<EntityId, HeldPose>,
    /// Where each rigid item a character wears was drawn, by entity and item of its `wears`
    /// ([`WorldRenderer::worn_frame_of`]).
    gear: BTreeMap<(EntityId, usize), Mat4>,
    /// Where the last frame or picture put each socket of a posed body's model, by entity
    /// and socket ([`WorldRenderer::socket_frame_of`]).
    socket_frames: BTreeMap<(EntityId, String), Mat4>,
    /// Where the last frame or picture drew each rigid item that follows a joint of a posed
    /// body, by its group and its place in the group's list: the lists have it at its socket's
    /// place at rest again after the draw ([`WorldRenderer::character_item_instances`]).
    bone_drawn: BTreeMap<(usize, usize), Mat4>,
    /// The parts each launcher's model holds at a state, by entity
    /// ([`Self::set_held_parts`]).
    held_parts: BTreeMap<EntityId, Vec<parts::HeldPart>>,
    /// The separable nodes of the launchers of the items characters hold, by their model's
    /// asset, as the last sync found them ([`crate::held_item::separable`]): the scene's world
    /// has those items mounted on their holders, not as entities of their own.
    held_separable: Vec<(String, Vec<String>)>,
    /// The loose parts in the world, in the order the simulation lists them
    /// ([`Self::set_loose_parts`]).
    loose: Vec<parts::LoosePart>,
    /// The nodes of each launcher's model that are out in the world, by entity and base
    /// name ([`Self::set_out_nodes`]).
    out: BTreeMap<EntityId, Vec<String>>,
    /// The item that draws the loose parts of one node of a model, per (asset, node): made
    /// the first time a part of it is loose, freed with the scene at the next build
    /// ([`Self::place_loose`]).
    loose_items: Vec<NodeItem>,
    /// The nodes that came loose of a model that was resident without them as parts of their
    /// own ([`Self::bring_part`]), as `held_separable` lists them.
    loose_separable: Vec<(String, Vec<String>)>,
    /// The clock of the picture before, for how far a character's clips ran.
    last_time_s: Option<f64>,
    /// The moon of the last environment set ([`light::moon_light`]): `None` below the horizon.
    moon: Option<light::MoonLight>,
    /// The exposure (EV100) the live frames are adapted to, with the clock they were drawn at
    /// ([`WorldRenderer::draw`]): an eye's, it follows the light slowly. `None` before the
    /// first frame. A picture takes its target at once and leaves this alone.
    adapted: Option<(f64, f64)>,
    /// Asset files the host handed over, by path inside a pack's `assets/` folder.
    asset_files: BTreeMap<String, Vec<u8>>,
    /// What the model files handed over can make the scene draw, all of them together
    /// ([`WorldRenderer::pipelines_ahead`]).
    file_needs: pipelines::FileNeeds,
    /// The fonts of the interface the host named ([`WorldRenderer::set_fonts`]): the body's
    /// and the titles', by path inside a pack's `assets/` folder.
    fonts: Option<(String, Option<String>)>,
    /// The fonts last asked for and seen to ([`WorldRenderer::sync_fonts`], whatever came of
    /// it), and at which [`WorldRenderer::assets_revision`]: a file handed over since is
    /// looked at again.
    fonts_installed: Option<(String, Option<String>)>,
    fonts_at: u64,
    /// Why the fonts named could not be installed (a file that is no font, or not handed
    /// over), as sentences; the engine's fonts are used then.
    font_problems: Vec<String>,
    /// The characters the frames drew that the pack's fonts lacked, each once.
    font_notes: Vec<String>,
    /// The cooked far levels of the open project ([`far_cache`]): the host's folder when it
    /// has one, and what became of the levels.
    far_cache: far_cache::FarCache,
    /// The plants made ahead of a build, and what became of their files ([`plant_files`]).
    plant_files: plant_files::PlantFiles,
    /// Where the host keeps the plants when that is not with the far levels
    /// ([`WorldRenderer::set_plant_files`]).
    plant_host: Option<Box<dyn far_cache::FarLevelFiles>>,
    /// [`WorldRenderer::provide_asset`] calls so far.
    assets_revision: u64,
    /// The models uploaded, by asset path, kept from one rebuild to the next; or why one
    /// cannot be drawn.
    models: BTreeMap<String, Result<ResidentModel, FailedModel>>,
    /// The road materials uploaded, by what they look like, kept from one rebuild to the
    /// next; or why one could not be made.
    surfaces: BTreeMap<crate::roads::RoadSurface, Result<ResidentSurface, FailedSurface>>,
    /// Model uploads so far: one per asset (and again after its files change).
    model_uploads: u64,
    /// The models a host read ahead of the frames ([`WorldRenderer::provide_model_ahead`]).
    models_ahead: ModelsAhead,
    /// The images a host decoded ahead of the frames
    /// ([`WorldRenderer::provide_decoded_ahead`]): what the builds would decode on theirs.
    images_ahead: ImagesAhead,
    /// The variants of the models a host's threads read ahead of the frames
    /// ([`WorldRenderer::provide_variants_ahead`]): what the builds would read on theirs.
    variants_ahead: VariantsAhead,
    /// The room the last build asked the renderer for before it uploaded the models' meshes
    /// ([`missing_room`], [`WorldRenderer::reserved_meshes`]): `None` when that build uploaded
    /// none (a count of work for tests).
    reserved_meshes: Option<MeshRoom>,
    /// The textures of the models on the GPU, shared by every model that shows the same
    /// image ([`TextureCache`]).
    model_textures: TextureCache,
    /// The character the camera follows (a third-person or first-person view): its model is
    /// never culled by distance.
    followed: Option<EntityId>,
    /// The live frames' quality, to apply a shadow filter over it again.
    quality: Quality,
    /// The live frames' shadow filter over the preset's; `None` the preset's own.
    shadow_filter: Option<ShadowFilter>,
    /// What the player lays over the live quality.
    tuning: LiveTuning,
    /// The world's word on ambient occlusion (`Environment::ambient_occlusion`) at the last
    /// sync, over the live quality's own; `None` the quality's. A picture without the
    /// occlusion is the only still VisionCraft draws with a quality of its own (`still`).
    ambient_occlusion: Option<bool>,
    /// The counts of the last live frame, kept here: the renderer's own statistics are also
    /// written by a picture, which is drawn through the same frame path.
    live_stats: Option<FrameStats>,
    /// What the last sync and the last live frame took, in parts
    /// ([`WorldRenderer::last_timings`]).
    timings: FrameTimings,
    /// The last picture's pose and its drawing with the read of its pixels, milliseconds
    /// ([`Self::last_picture_ms`]).
    picture_ms: (f64, f64),
    /// Where the time of the last whole build went ([`Self::last_build_timings`]).
    build_timings: BuildTimings,
    /// Where the time of the last live frame's pose went ([`Self::last_pose_timings`]).
    pose_timings: PoseTimings,
    /// A whole build being prepared in slices ([`prepare`]): the plants still to make.
    preparation: Option<prepare::Preparation>,
    /// The far levels made ahead of the next build, without their items, and what the uploads
    /// of their models had to say (`renderer/far_ahead.rs`).
    levels_ahead: BTreeMap<Cell, HlodBuilt>,
    problems_ahead: Vec<String>,
    /// The materials of plain colours (a shape's, near or far; a character's body; the
    /// stand-in of a model that cannot be drawn), by the colour's bits: one per colour for
    /// the whole world, made the first time a build asks for it and kept while anything shows
    /// it ([`WorldRenderer::rebuild`] lets go of the others).
    colour_materials: BTreeMap<[u32; 3], ColourMaterial>,
    /// The variants of models' materials that the far levels draw a part with where the
    /// entities it merged glowed with an `emissive` override ([`GlowKey`]), by what names
    /// them: made the first time a build asks and kept while a far level shows them, as the
    /// colours' are.
    glow_materials: BTreeMap<GlowKey, GlowMaterial>,
    /// Every species' textures and the materials of its plant parts, by species: the
    /// world's, like a colour's material, made the first time a build asks for the species
    /// (the plants' own items or a far level) and kept while anything shows it.
    plant_species: BTreeMap<String, PlantMaterials>,
    /// The farthest levels of the world's plants, by (species, seed, growth): what the far
    /// levels merge ([`plants::Coarsest`]).
    coarsest: plants::Coarsest,
    /// How many far levels were built so far, one per cell: a count of work for tests.
    hlod_builds: u64,
    /// What the last plan of the far levels found to say (a cell too dense for a merged
    /// mesh): repeated with every sync, like the setup problems.
    hlod_notes: Vec<String>,
    /// What the renderer divides the distances of the levels by in a live frame: the live
    /// quality's share (40 % low, 50 % medium, 100 % high), as for everything it draws. A
    /// picture is always drawn at the highest quality, where it is 1. The field of the view
    /// scales it further for what the renderer chooses itself ([`Self::view_field_scale`]).
    lod_scale: f32,
    /// The water areas of the last sync that are not drawn, as sentences, repeated with every
    /// sync while they last.
    water_problems: Vec<String>,
    /// The cables of the last sync that are not drawn, as sentences, repeated with every sync
    /// while they last.
    cable_problems: Vec<String>,
    /// The decal images uploaded, by path inside a pack's `assets/` folder, kept from one
    /// rebuild to the next; or why one cannot be drawn ([`FailedImage`]).
    decal_images: BTreeMap<String, Result<ResidentImage, FailedImage>>,
    /// The terrain's own height field under the ground of the last sync
    /// ([`Self::set_natural_heights`]): what the retaining walls of the roads are read from.
    natural: Option<std::sync::Arc<HeightField>>,
    /// The images the world's sheets show, by path, kept from one rebuild to the next; or why
    /// one cannot be drawn ([`Scene::sheets`]).
    sheet_images: BTreeMap<String, Result<ResidentImage, FailedImage>>,
    /// Why the last frame left sprites out ([`WorldRenderer::animate_sprites`]), while it does.
    sprite_problem: Option<String>,
    /// The atlases of the rooms behind glows ([`crate::interior`]): one per room, uploaded the
    /// first time a build draws it and kept for the renderer's life.
    room_atlases: RoomAtlases,
    /// The sun's shadow cascades of the last frame drawn or picture made, live frames and
    /// pictures alike: a far level made since is told at once from which cascade it casts, and
    /// when they change every far item is told again ([`WorldRenderer::aim`]).
    cascades: Option<shadows::Cascades>,
    /// What plays on the models: clips started by a shot, the kicks and the muzzle flashes.
    playback: Playback,
    /// Every instance a play or a kick moved at the last frame, with where its item's list
    /// has it: put back before the next frame poses again ([`WorldRenderer::pose`]).
    posed: Vec<(vc::ItemId, u32, Mat4)>,
    /// What the renderer holds of the parts posed from what the simulation says of the
    /// vehicles: their wheels, hubs, rings and cradles, written where their place changed
    /// and nowhere else ([`part_poses`]).
    part_poses: part_poses::PartPoses<vc::ItemId>,
    /// The item of the flashes' glowing quads and its material, when the quad could be
    /// uploaded (kept for the renderer's life).
    flash_quad: Option<(vc::ItemId, vc::MaterialId)>,
    /// The lights handed to the renderer at the last frame, the flashes' included: set again
    /// only when they change.
    lights_set: Vec<vc::Light>,
    /// The glowing quads of the last frame's flashes, as last handed to the renderer.
    flash_instances: Vec<Mat4>,
}

/// What the scene kept of the world for the streamer's sake and left out: entities (plants
/// are entities) and terrain chunks. They are two counts with two owners. The entities are
/// the resident cells' view's, said when the view is made or brought level
/// ([`WorldRenderer::restream`]): no build changes them, a whole one the least, since it
/// builds that same view. The chunks are a build's, said when they are made ([
/// `Scene::terrain`], [`WorldRenderer::stream_chunks`]), and none is held from the moment the
/// parts are freed ([`WorldRenderer::free_parts`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StreamingCounts {
    entities: usize,
    entities_left_out: usize,
    chunks: usize,
    chunks_left_out: usize,
}

impl StreamingCounts {
    /// As a picture's statistics tell them: nothing while streaming is off.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn stats(self, on: bool) -> StreamingStats {
        StreamingStats {
            on,
            entities: self.entities,
            entities_left_out: self.entities_left_out,
            chunks: self.chunks,
            chunks_left_out: self.chunks_left_out,
        }
    }

    fn reset(&mut self) {
        *self = StreamingCounts::default();
    }

    /// The terrain chunks went, with the parts that held them ([`WorldRenderer::free_parts`]):
    /// nothing holds a chunk until a build makes them again. The entities are the view's,
    /// which stays, so their count stays said: clearing them here read 0 in `view.streaming`
    /// and in a picture's `stats.streaming` after every whole build of the parts, until the
    /// cells changed (found 2026-12-16).
    fn free_chunks(&mut self) {
        self.chunks = 0;
        self.chunks_left_out = 0;
    }
}

/// The item that draws one node of a model apart from its row, and the instances it had at
/// the last frame: the loose parts of the node ([`crate::parts::LoosePart`]). Made the first
/// time it is needed, with the node's mesh at every level of detail the model draws, and freed with
/// the scene at the next build ([`WorldRenderer::node_item`]).
struct NodeItem {
    asset: String,
    node: String,
    /// World space from the node's own axes, as the model rests: an instance is the loose
    /// part's frame ([`crate::parts::LoosePart::frame`]) after it.
    from_node: DMat4,
    /// What the node is scaled by, as the model rests.
    scale: DVec3,
    item: vc::ItemId,
    instances: Vec<Mat4>,
}

/// The nodes of a vehicle's model that the simulation moves, and what hangs under each: read
/// once per build, so that a frame places a vehicle's parts without a look at the file's nodes.
struct Carrier {
    asset: String,
    /// The nodes the model's vehicles name that the file has.
    nodes: Vec<CarrierNode>,
    /// By the node a row's item moves with ([`RowItem::mover`]): the nodes (indices into
    /// `nodes`) it is or hangs under, at any depth, the nearest first.
    under: BTreeMap<usize, Vec<usize>>,
}

/// One node of a [`Carrier`].
struct CarrierNode {
    /// Its base name, as the vehicle names it.
    name: String,
    /// The node's own frame from model space, as the model rests.
    from_node: DMat4,
    /// The node's rest turn: its rest matrix with its place left out
    /// ([`crate::wheels::node_frame`]).
    axes: DMat4,
}

impl Carrier {
    /// The nodes `names` of the model `asset`, by base name. Of the nodes of one name (a node
    /// and its levels of detail) the outermost is the one that moves.
    fn of(asset: String, names: &BTreeSet<String>, animation: &model::Animation) -> Carrier {
        let base = |i: usize| animation.names.get(i).map(|name| parts::base_name(name));
        let space = animation.rig.rest_space();
        let mut nodes: Vec<CarrierNode> = Vec::new();
        for at in 0..animation.names.len() {
            let Some(name) = base(at).filter(|name| names.contains(*name)) else {
                continue;
            };
            if nodes.iter().any(|node| node.name == name)
                || animation.up_from(at).skip(1).any(|i| base(i) == Some(name))
            {
                continue;
            }
            let rest = space.get(at).copied().unwrap_or(Mat4::IDENTITY);
            let rest = DMat4::from_cols_array(&rest.to_cols_array().map(f64::from));
            nodes.push(CarrierNode {
                name: name.to_owned(),
                from_node: rest.inverse(),
                axes: rest_axes(rest),
            });
        }
        let mut under = BTreeMap::new();
        for &mover in animation.animated.union(&animation.separable) {
            let mut over: Vec<usize> = animation
                .up_from(mover)
                .filter_map(|i| {
                    let name = base(i)?;
                    nodes.iter().position(|node| node.name == name)
                })
                .collect();
            // A node and its level are one name.
            over.dedup();
            if !over.is_empty() {
                under.insert(mover, over);
            }
        }
        Carrier {
            asset,
            nodes,
            under,
        }
    }

    /// The node `name` (a base name) and its place among [`Self::nodes`].
    fn node(&self, name: &str) -> Option<(usize, &CarrierNode)> {
        self.nodes
            .iter()
            .enumerate()
            .find(|(_, node)| node.name == name)
    }
}

/// The asset of the weapon `entity` carries at `mount` ([`Mount`]): its own model's, the
/// attachment its path ends at, or the model of the slot. `None` for a slot without a model,
/// a path the model does not have, or an entity without a model.
fn weapon_asset<'a>(entity: &'a Entity, mount: &Mount) -> Option<&'a str> {
    match mount {
        Mount::Own => entity.model().map(|m| m.asset.as_str()),
        Mount::Slot(index, path) => {
            let slot = entity.weapons()?.slots.get(*index)?;
            if path.is_empty() {
                return slot.model.as_deref();
            }
            gamecraft_world::attachments::walk_in(&slot.attachments, path)
                .and_then(|chain| chain.last().map(|a| a.asset.as_str()))
        }
        Mount::Worn(_) => None,
        Mount::Attached(path) => {
            let asset = gamecraft_world::attachments::walk(entity.model()?, path)?
                .last()?
                .asset
                .as_str();
            Some(asset)
        }
    }
}

/// A unit quaternion, whatever its length was; the identity when it has none.
fn normalised_turn(q: DQuat) -> DQuat {
    let length_sq = q.length_squared();
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return DQuat::IDENTITY;
    }
    q * (1.0 / length_sq.sqrt())
}

/// A model that could not be read or uploaded: why, and the asset files it was being read
/// from (a new version of one of them tries again, as for a model that was drawn).
#[derive(Clone)]
pub(crate) struct FailedModel {
    pub(crate) why: String,
    pub(crate) files: Vec<String>,
}

/// A model on the GPU: its levels of detail, and everything to free with it.
struct ResidentModel {
    /// The asset, by its path inside a pack's `assets/` folder.
    asset: String,
    /// The bytes the model uploaded as: its meshes and its textures, each texture as the
    /// renderer holds it. What a host that streams cells counts for the cell that brought
    /// the model in ([`WorldRenderer::streaming_cell_cost`]).
    bytes: u64,
    /// The separable nodes the file was read with ([`model::Animation::separable`]), by base
    /// name: a variant of the model is read with the same.
    separable: Vec<String>,
    /// One entry per level of detail, finest first. A model without any has one.
    levels: Vec<ResidentLevel>,
    /// The box of every level's vertices, the model's own axes (the box the renderer
    /// culls by, of the meshes as uploaded).
    bounds: (Vec3, Vec3),
    /// The extent of the model across, metres: the size the rule from the file follows.
    size_m: f64,
    /// The coarsest level's parts on the CPU, for the far levels of cells.
    coarsest: Vec<CpuPart>,
    /// The levels of the file: the ones that draw (in the order of `levels`), what the file
    /// says of the distances, and the sentences about a broken set (said once per build that
    /// draws the model).
    read: Levels,
    /// The parts that move with the file's node animations, by animated node.
    movers: Vec<Mover>,
    /// The file's animation (its nodes and clips); `None` when it has none that could be read.
    animation: Option<model::Animation>,
    /// The skins of its file that were read ([`model::SkinData`]): what its skinned prims are
    /// bound by. Empty for a model without skins.
    skins: Vec<model::SkinData>,
    /// The rig of a character's model ([`rig::CharacterRig`]): `None` when its skin is not the
    /// canonical humanoid's or it has no stance clips, and it is drawn in its bind pose; said
    /// when a character shows the model ([`Scene::models`]), with why.
    rig: Option<CharacterRig>,
    /// Why the model has no rig ([`model::ModelData::rig_missing`]).
    rig_missing: Option<String>,
    /// Gear worn on the canonical skeleton ([`model::ModelData::wearable`]): a character's
    /// attachment in it is drawn in the wearer's frame with the wearer's palette.
    wearable: bool,
    /// The nodes of the wearer the model hides while worn
    /// ([`model::ModelData::gear_hides`]).
    gear_hides: Vec<String>,
    /// What a character wearing it is drawn as, by the check of its skins against the
    /// canonical skeleton ([`model::ModelData::rig_verdict`]), and what that check says is
    /// wrong: a refused rig is the magenta box on a character, never drawn twisted.
    rig_verdict: gamecraft_project::rig_check::Verdict,
    rig_problems: Vec<String>,
    /// The reticles its nodes declare ([`crate::reticle`]), each with its lens's frame in the
    /// model's own axes. Empty for a model without.
    reticles: Vec<gamecraft_project::Reticle>,
    /// What could not be read of the animation or of a reticle, as sentences.
    warnings: Vec<String>,
    meshes: Vec<vc::MeshId>,
    materials: Vec<vc::MaterialId>,
    /// The textures it took in use, each once, to release with it ([`TextureCache::release`]).
    textures: Vec<vc::TextureId>,
    /// The same materials as they were given to the renderer, in the same order: what an
    /// entity's emissive override varies ([`Scene::glowing`]).
    cpu_materials: Vec<vc::Material>,
    /// The asset files it was read from (a new version of one uploads it again).
    files: Vec<String>,
    /// Textures that could not be decoded, as a sentence; the model is drawn without them.
    note: Option<String>,
    /// The renderer's material of each prim of the file, by the glTF material and the set of
    /// levels that draw it: what the model draws with when some of its nodes are hidden.
    prim_materials: BTreeMap<(usize, u8), vc::MaterialId>,
    /// How the model is drawn with the nodes hidden by the mounts on it
    /// ([`ResidentModel::shown`]), by the names: built the first time a sync needs it, kept
    /// with the model; or why they could not be hidden.
    variants: BTreeMap<Vec<String>, Result<Variant, String>>,
    /// How the model is drawn with nodes hidden **and** the triangles of some body regions
    /// left out ([`ResidentModel::shown_with`]): what a character's gear covers of its body
    /// and of the layers worn under it (`gamecraft_world::gear`), by the names and the
    /// regions. Built the first time a sync needs it, as `variants` is.
    covered: BTreeMap<Regions, BTreeMap<Vec<String>, Result<Variant, String>>>,
}

/// A model with some of its nodes hidden ([`hidden_nodes`]) and, since 2026-12-08, the
/// triangles of some body regions left out ([`build_variant`]): the same levels of detail,
/// drawn with the model's own materials by meshes that leave those out; and its coarsest
/// level on the CPU, for the far levels of cells.
struct Variant {
    levels: Vec<ResidentLevel>,
    coarsest: Vec<CpuPart>,
    /// The bytes the variant's meshes uploaded as ([`ResidentModel::bytes`]).
    bytes: u64,
    /// The parts that move with the file's animation among the nodes that are left.
    movers: Vec<Mover>,
    /// Per level of detail, the triangles a skinned prim of the level leaves out because a
    /// layer worn over it covers their region: what `view.render` counts. Zeros for a variant
    /// that leaves nodes out only.
    covered: Vec<u64>,
}

/// One level of detail of a model on the GPU: the meshes it draws (one per material and set
/// of levels that share them) and their triangles. A mesh every level draws is in each.
/// `triangles` counts every triangle of the level, the parts at rest's, the moving ones'
/// ([`ResidentModel::movers`]) and the skinned ones'; `parts` holds the parts at rest only,
/// and `skinned` the skinned prims ([`model::Prim::skin`]): a static model draws those in its
/// bind pose as any part of its item, and a character's through a skinned item of their own,
/// posed by a palette per instance (the finest level's only: a skinned item has one level).
struct ResidentLevel {
    parts: Vec<(vc::MeshId, vc::MaterialId)>,
    /// The skinned prims that draw at this level: a mesh, its material and its skin among
    /// the model's ([`ResidentModel::skins`]).
    skinned: Vec<(vc::MeshId, vc::MaterialId, usize)>,
    triangles: u64,
}

/// The parts of a model that move together with an animated node of its file: a clip that
/// moves the node (or an animated node above it) moves them. One item of every row of the
/// model draws them ([`RowItem`]).
struct Mover {
    /// The animated node, an index into the animation's rig.
    node: usize,
    /// The animated nodes from the outermost to this one whose play moves the parts.
    chain: Vec<usize>,
    /// The inverse of each of their model-space rest matrices, as `chain` orders them.
    rest: Vec<Mat4>,
    /// What the mover draws per level of detail, as [`ResidentModel::levels`].
    levels: Vec<ResidentLevel>,
}

/// One item of a row of a model: the parts at rest, those of one mover, or one skinned prim;
/// every item of a row has the row's instances.
struct RowItem {
    item: vc::ItemId,
    /// The animated node the item's parts move with; `None` for the parts at rest.
    mover: Option<usize>,
    /// Where `set_instances` put each instance of the list ([`vc::Renderer::instance_order`]).
    order: Vec<u32>,
    /// A skinned item ([`vc::Renderer::add_skinned_item`]): its mesh's palette and the skin of
    /// the model it is bound by; `None` for a plain item.
    skin: Option<SkinItem>,
}

/// What a skinned item needs to pose its instances: the size of its mesh's palette (its skin's
/// joint count in the file), and which skin of the resident model it is (whose joint names
/// order the palette the host computes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SkinItem {
    /// How many matrices a palette of the item has.
    joints: usize,
    /// The skin among [`ResidentModel::skins`].
    skin: usize,
    /// The level of detail it draws, among the levels drawn ([`crate::skinned_lod`]): each
    /// level of a skinned model is an item of its own, and a character's instance is in the
    /// item of its level only.
    level: usize,
}

impl ResidentModel {
    /// How the model is drawn with the nodes `hidden` left out: its levels, its coarsest
    /// geometry and the parts that move with the file's animation. For no names the model's
    /// own; for names whose variant could not be built the model's own too (the nodes are
    /// drawn, and the sync that tried said why).
    fn shown(&self, hidden: &[String]) -> (&[ResidentLevel], &[CpuPart], &[Mover]) {
        match self.variants.get(hidden) {
            Some(Ok(variant)) if !hidden.is_empty() => {
                (&variant.levels, &variant.coarsest, &variant.movers)
            }
            _ => (&self.levels, &self.coarsest, &self.movers),
        }
    }

    /// [`Self::shown`] with the triangles of the body regions `regions` left out too: the
    /// variant built for both ([`build_variant`]), with how many triangles each level leaves
    /// out; for no region, a set that is not built or one that could not be, as `hidden`
    /// alone draws and nothing covered.
    fn shown_with(
        &self,
        hidden: &[String],
        regions: Regions,
    ) -> (&[ResidentLevel], &[CpuPart], &[Mover], &[u64]) {
        if !regions.is_empty()
            && let Some(variant) = self
                .covered
                .get(&regions)
                .and_then(|sets| sets.get(hidden))
                .and_then(|made| made.as_ref().ok())
        {
            return (
                &variant.levels,
                &variant.coarsest,
                &variant.movers,
                &variant.covered,
            );
        }
        let (levels, coarsest, movers) = self.shown(hidden);
        (levels, coarsest, movers, &[])
    }
}

/// What the items of a row of a model are made of, besides its instances ([`Scene::add_model_item`]).
struct RowSource<'a> {
    /// The entity of each instance.
    ids: &'a [EntityId],
    /// The parts at rest: a mesh, its material and where its level ends, with the nodes a
    /// mount hides left out and an emissive override applied.
    parts: &'a [(vc::MeshId, vc::MaterialId, f32)],
    /// The levels drawn, as the variant shown has them.
    levels: &'a [ResidentLevel],
    /// The parts that move with the file's animation, among the levels drawn.
    movers: &'a [Mover],
    /// The skinned prims of every level drawn, each its own skinned item ([`RowItem::skin`]):
    /// a mesh, its material, its skin among the model's and its level. The finest level's
    /// items start with the row's instances, the others with none
    /// ([`crate::skinned_lod`]).
    skinned: &'a [(vc::MeshId, vc::MaterialId, usize, usize)],
    /// Where each level ends: by what decides the levels, and by the component, the file and
    /// the rule alone.
    ends: (Vec<f64>, Vec<f64>),
    /// Whose merged mesh draws in its place ([`ModelItem::stand_in`]).
    stand_in: Option<vc::StandIn>,
    /// An emissive override for the moving parts, with a slot per material of the asset for
    /// the variants it makes ([`Scene::glowing`]).
    glow: Option<(&'a Emissive, &'a mut [Option<vc::MaterialId>])>,
    /// Per level drawn, the triangles a skinned prim leaves out because a layer worn over the
    /// model covers their region ([`Variant::covered`]); empty when none do.
    covered: &'a [u64],
}

/// The vertex arrays of one uploaded mesh, kept on the CPU for the far levels of cells.
type CpuMesh = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>);

/// The shape groups of a build, by (kind, colour, the take-over distance of the cell): the
/// instances and how far the item draws.
type ShapeGroups =
    BTreeMap<(u8, [u32; 3], u64, Option<vc::StandIn>), (ShapeKind, Vec<Mat4>, Vec<EntityId>, f64)>;

/// One shape item: the entity of each of its instances, in the list's order, and the list as
/// last handed to the renderer ([`WorldRenderer::move_shapes`]).
struct ShapeGroup {
    item: vc::ItemId,
    ids: Vec<EntityId>,
    instances: Vec<Mat4>,
}

/// The heap a load of soil draws as, one item: its carrier, and where it was last placed.
struct Heap {
    item: vc::ItemId,
    mesh: vc::MeshId,
    material: vc::MaterialId,
    carrier: EntityId,
    at: Mat4,
}

/// One part of a model's coarsest level on the CPU, to merge into the far level of a cell.
#[derive(Clone, Debug)]
struct CpuPart {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    /// The part's material on the GPU.
    material: vc::MaterialId,
}

impl ResidentModel {
    /// Frees its meshes and materials, and gives its textures back: one no other model uses
    /// is removed from the renderer.
    fn free(self, r: &mut vc::Renderer, textures: &mut TextureCache) {
        for id in self.meshes {
            r.remove_mesh(id);
        }
        for id in self.materials {
            r.remove_material(id);
        }
        for id in self.textures {
            textures.release(r, id);
        }
    }
}

/// A live frame's camera and clock are as a frame needs them: the camera is one the
/// renderer can look through, and `time_s` a finite number of seconds.
fn check_frame(camera_view: &CameraView, time_s: f64) -> Result<(), RenderError> {
    camera_view.camera.validate()?;
    if !time_s.is_finite() {
        return Err(RenderError::BadRequest(format!(
            "time_s {time_s} is not a finite number of seconds; use for example 0"
        )));
    }
    Ok(())
}

impl WorldRenderer {
    /// A renderer on `device`, with the physical sky, the three terrain layers and the unit
    /// shapes uploaded, and the default environment. No pipeline is compiled here: each is when
    /// a frame first uses it, or ahead ([`WorldRenderer::pipelines_ahead`]).
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> WorldRenderer {
        Self::start(device, queue, vc::Quality::LOW)
    }

    /// A renderer that draws live frames at `quality` with the sun's shadow filter
    /// `shadow_filter` over the quality's own (`None`: the quality's), as a window does: the
    /// same as [`WorldRenderer::new`] followed by [`WorldRenderer::set_quality`] and
    /// [`WorldRenderer::set_shadow_filter`], with the scene's pipelines made once, for the
    /// shaders and the sample count the live frames are drawn with. A live frame uses the
    /// full shaders at every quality (`live_quality`) and `new` makes the pipelines of the
    /// fast ones, so a renderer made with `new` and then told its quality compiled every
    /// pipeline of the scene a second time and kept both sets
    /// ([`WorldRenderer::pipeline_families`] says 2 there and 1 here).
    pub fn new_live(
        device: wgpu::Device,
        queue: wgpu::Queue,
        quality: Quality,
        shadow_filter: Option<ShadowFilter>,
    ) -> WorldRenderer {
        let mut renderer = Self::start(device, queue, live_quality(quality, shadow_filter, None));
        renderer.quality = quality;
        renderer.shadow_filter = shadow_filter;
        renderer.apply_quality();
        renderer
    }

    /// A renderer that only makes pictures, as the CLI's `serve` and the picture tests: the
    /// same as [`WorldRenderer::new`], with the scene's pipelines made for the quality a
    /// picture is drawn at. A picture is always drawn at the highest quality, and a renderer
    /// that lives at another quality (one made with `new`, before or without a live frame)
    /// compiles the still's pipelines again at every picture: VisionCraft builds them when a
    /// still's quality differs from the renderer's and keeps none, which is 45 to 100 s per
    /// picture on a software adapter, nearly all of what a picture test cost (2026-12-07).
    /// Here a picture is about a second. A live frame at another quality compiles its own set
    /// then, as the first frame of a window does for a renderer that started at another
    /// quality; two sets then, close to 700 MB more for as long as the renderer lives
    /// (`docs/decisions.md`, 2026-12-03).
    pub fn new_for_stills(device: wgpu::Device, queue: wgpu::Queue) -> WorldRenderer {
        Self::start(device, queue, vc::Quality::HIGH)
    }

    /// [`WorldRenderer::new`] with the scene's pipelines made for `start`.
    fn start(device: wgpu::Device, queue: wgpu::Queue, start: vc::Quality) -> WorldRenderer {
        let _timer = picture_log::scope("renderer", None);
        // The scene's pipelines are made for the quality the renderer starts with. Made for
        // another one, a change of quality makes that set beside it and keeps this one for a
        // change back: every pipeline twice, for as long as the renderer lives (close to
        // 700 MB a set on the software adapter; `docs/decisions.md`, 2026-12-03).
        // The pipelines come from the device's handle: compiled by the first renderer that
        // needs them, found by every one after it. A device with no handle (`pipeline_share`
        // says which) has a renderer that compiles for itself.
        let mut renderer = match crate::pipeline_share::of(&device) {
            Some(share) => vc::Renderer::with_shared(&device, &queue, OUTPUT_FORMAT, start, &share),
            None => vc::Renderer::with_quality(&device, &queue, OUTPUT_FORMAT, start),
        };
        renderer.resize(LIVE_SIZE.0, LIVE_SIZE.1);
        // The images and the variants read ahead wait in one budget, until a host that has
        // threads gives the renderer theirs ([`WorldRenderer::set_decode_budget`]).
        let images_ahead = ImagesAhead::default();
        let variants_ahead = VariantsAhead::over(images_ahead.budget().clone());
        let blit = Blit::new(&device);
        renderer.set_quality(start);
        let mut setup_problems = Vec::new();
        if let Err(e) = renderer.set_sky(&vc::Sky::Physical) {
            setup_problems.push(format!("The physical sky could not be set up: {e}."));
        }
        if let Err(e) = renderer.set_terrain_layers(&default_layers()) {
            setup_problems.push(format!("The terrain layers could not be set up: {e}."));
        }
        let instance_lists = Arc::new(ListCounts::default());
        let mut unit = |m: MeshData| upload_mesh(&mut renderer, &m);
        let units = match (
            unit(mesh::unit_box()),
            unit(mesh::unit_sphere()),
            unit(mesh::unit_cylinder()),
            unit(mesh::unit_tube()),
        ) {
            (Ok(cube), Ok(sphere), Ok(cylinder), Ok(tube)) => Some(UnitMeshes {
                cube,
                sphere,
                cylinder,
                tube,
            }),
            (a, b, c, d) => {
                let why: Vec<String> = [a, b, c, d].into_iter().filter_map(Result::err).collect();
                setup_problems.push(format!(
                    "The shape meshes could not be uploaded, so shapes and cables are not \
                     drawn: {}.",
                    why.join("; ")
                ));
                None
            }
        };
        let wheel = mesh::wheel();
        let wheel_meshes = match (unit(wheel.tyre), unit(wheel.spokes)) {
            (Ok(tyre), Ok(spokes)) => Some(WheelUnit { tyre, spokes }),
            (a, b) => {
                let why: Vec<String> = [a, b].into_iter().filter_map(Result::err).collect();
                setup_problems.push(format!(
                    "The wheel meshes could not be uploaded, so the wheels of a vehicle that \
                     have no node of their own are not drawn: {}.",
                    why.join("; ")
                ));
                None
            }
        };
        let terrain_material = renderer.add_material(&vc::Material::default());
        let pond_material = renderer.add_material(&crate::water::pond_material());
        let mark_items = units.map(|u| {
            let matte = |rgb: [f32; 3]| vc::Material {
                base_color: [rgb[0], rgb[1], rgb[2], 1.0],
                roughness: 1.0,
                ..Default::default()
            };
            let hole_material = renderer.add_material(&matte(marks::HOLE_RGB));
            // The dust is blended, which casts no shadow and takes no occlusion: an opaque
            // puff darkened the wall under it. A hole is too thin to cast one either.
            let hole = door::add_lod_item(
                &mut renderer,
                &instance_lists,
                &[(u.cylinder, hole_material, f32::INFINITY)],
                &[],
            );
            renderer.set_item_shadow_cascades(hole, u8::MAX);
            // A scuff is the same flat mesh in its own lighter colour, as thin and as shadowless.
            let scuff_material = renderer.add_material(&matte(marks::SCUFF_RGB));
            let scuff = door::add_lod_item(
                &mut renderer,
                &instance_lists,
                &[(u.cylinder, scuff_material, f32::INFINITY)],
                &[],
            );
            renderer.set_item_shadow_cascades(scuff, u8::MAX);
            // The dust is blended, which casts no shadow and takes no occlusion; its image
            // is a soft radial falloff, so a puff has no edge. A blended material has one
            // opacity, so the fade is a set of items, one per step.
            let mut dust = Vec::new();
            let quad = upload_mesh(&mut renderer, &mesh::decal_quad()).ok();
            let image = renderer
                .add_texture(&vc::TextureDesc {
                    width: marks::PUFF_IMAGE_PX,
                    height: marks::PUFF_IMAGE_PX,
                    rgba8: &marks::puff_image(),
                    color_space: vc::ColorSpace::Srgb,
                    repeat: false,
                })
                .ok();
            if let (Some(quad), Some(image)) = (quad, image) {
                for surface in marks::Surface::ALL {
                    let [r, g, b] = surface.dust_rgb();
                    for step in 0..marks::FADE_STEPS {
                        let material = renderer.add_material(&vc::Material {
                            base_color: [r, g, b, marks::step_alpha(step)],
                            base_color_map: Some(image),
                            roughness: 1.0,
                            projection: vc::Projection::Uv,
                            alpha_mode: vc::AlphaMode::Blend,
                            double_sided: true,
                            ..Default::default()
                        });
                        dust.push(door::add_lod_item(
                            &mut renderer,
                            &instance_lists,
                            &[(quad, material, f32::INFINITY)],
                            &[],
                        ));
                    }
                }
            }
            MarkItems { hole, scuff, dust }
        });
        // A muzzle flash's glowing quad: one in the model's own XY plane, turned to the camera
        // by its instance; it casts no shadow. It shows the flash's image
        // ([`playback::flash_image`]: a hot core and tongues of flame, its corners clear),
        // blended over what is behind it; without the image, the plain glowing quad.
        let flash_image = renderer
            .add_texture(&vc::TextureDesc {
                width: playback::FLASH_IMAGE_PX,
                height: playback::FLASH_IMAGE_PX,
                rgba8: &playback::flash_image(),
                color_space: vc::ColorSpace::Srgb,
                repeat: false,
            })
            .ok();
        let flash_quad = upload_mesh(&mut renderer, &mesh::decal_quad())
            .ok()
            .map(|mesh| {
                let material = renderer.add_material(&match flash_image {
                    Some(image) => vc::Material {
                        base_color: [0.0, 0.0, 0.0, 1.0],
                        base_color_map: Some(image),
                        emissive: playback::FLASH_COLOR,
                        emissive_strength: FLASH_SPRITE_EMISSIVE_STRENGTH,
                        emissive_map: Some(image),
                        projection: vc::Projection::Uv,
                        alpha_mode: vc::AlphaMode::Blend,
                        double_sided: true,
                        ..Default::default()
                    },
                    None => vc::Material {
                        emissive: playback::FLASH_COLOR,
                        emissive_strength: FLASH_EMISSIVE_STRENGTH,
                        double_sided: true,
                        ..Default::default()
                    },
                });
                let item = door::add_lod_item(
                    &mut renderer,
                    &instance_lists,
                    &[(mesh, material, f32::INFINITY)],
                    &[],
                );
                renderer.set_item_shadow_cascades(item, u8::MAX);
                (item, material)
            });
        // A camera sees the sun's glare and the air's own colour far off (VisionCraft's
        // studio sets both for every picture).
        renderer.set_sun_glare(1.0);
        renderer.set_aerial_perspective(true);
        let (power, saturation) = light::NATURAL_GRADE;
        renderer.set_grade(power, saturation);
        let mut world_renderer = WorldRenderer {
            sprites: Sprites::new(&device),
            sprite_textures: SpriteTextures::default(),
            held_view: None,
            hud: None,
            loading: None,
            ui: crate::ui::Ui::new(),
            inventory: None,
            menu: None,
            panels: None,
            theme: crate::theme::Theme::default(),
            texts: Arc::new(gamecraft_project::locale::CatalogTexts::default()),
            held_view_problem: None,
            ui_problems: Vec::new(),
            map: Default::default(),
            renderer,
            device,
            queue,
            blit,
            size: LIVE_SIZE,
            environment: None,
            spots: Vec::new(),
            light_problem: None,
            hidden: None,
            held: None,
            carried: None,
            scope: None,
            held_lens_frame: None,
            held_frames: Vec::new(),
            hands: BTreeMap::new(),
            held_groups: Vec::new(),
            held_out: Vec::new(),
            held_muzzle: None,
            scene: None,
            ground: None,
            sea_level: None,
            rebuilds: 0,
            model_moves: 0,
            quality: Quality::Low,
            shadow_filter: None,
            tuning: LiveTuning::default(),
            ambient_occlusion: None,
            units,
            wheel_meshes,
            wheels: BTreeMap::new(),
            mounts: BTreeMap::new(),
            ruts: RutDrawn::default(),
            tracks: TrackDrawn::default(),
            runoff: RunoffDrawn::default(),
            own_field: None,
            terrain_material,
            pond_material,
            sea_of: None,
            water_areas: 0,
            layers: Vec::new().into(),
            layer_details: LayerDetails::new(),
            layers_stale: false,
            built: Built::default(),
            mark_items,
            hole_instances: Vec::new(),
            scuff_instances: Vec::new(),
            marks_followed: 0,
            dust_instances: vec![Vec::new(); marks::SURFACES * marks::FADE_STEPS],
            tracer_lines: Vec::new(),
            effects: Effects::default(),
            particles: crate::particles::Stepper::new(),
            particle_scratch: Vec::new(),
            particle_problems: Vec::new(),
            reticle_lines: Vec::new(),
            tested_lines: Vec::new(),
            top_lines: Vec::new(),
            overlay: None,
            debug_draw: crate::debug_draw::DebugDraw::default(),
            crosshair: false,
            streaming: None,
            stream_view: None,
            stream_counts: StreamingCounts::default(),
            stream_cost: None,
            stream_budgeted: false,
            synced: None,
            last_world: None,
            foretold: None,
            foretold_shape: None,
            light_spots: None,
            lamps: BTreeMap::new(),
            lamp_look: None,
            lamps_changed: Vec::new(),
            water_env: None,
            problems: setup_problems.clone(),
            setup_problems,
            bodies: BTreeMap::new(),
            feet_ground: BTreeMap::new(),
            elbow_ground: BTreeMap::new(),
            elbows: BTreeMap::new(),
            wrists: BTreeMap::new(),
            lying_hidden: BTreeMap::new(),
            raised: BTreeMap::new(),
            carrying: BTreeMap::new(),
            dragging: BTreeMap::new(),
            reloads: BTreeMap::new(),
            recent_reloads: BTreeMap::new(),
            reloaded: BTreeMap::new(),
            plays: BTreeMap::new(),
            waters: BTreeMap::new(),
            gaits: None,
            eased: BTreeMap::new(),
            fallen_poses: BTreeMap::new(),
            placed_for: None,
            downs: BTreeMap::new(),
            lying: BTreeMap::new(),
            rising: BTreeMap::new(),
            reload_offsets: BTreeMap::new(),
            holds: BTreeMap::new(),
            gear: BTreeMap::new(),
            socket_frames: BTreeMap::new(),
            bone_drawn: BTreeMap::new(),
            held_parts: BTreeMap::new(),
            held_separable: Vec::new(),
            loose: Vec::new(),
            out: BTreeMap::new(),
            loose_items: Vec::new(),
            loose_separable: Vec::new(),
            held_frame: None,
            view_eye: DVec3::ZERO,
            view_pitch_deg: 0.0,
            handovers: BTreeMap::new(),
            drawn: Vec::new(),
            last_time_s: None,
            moon: None,
            adapted: None,
            timings: FrameTimings::default(),
            picture_ms: (0.0, 0.0),
            build_timings: BuildTimings::default(),
            pose_timings: PoseTimings::default(),
            preparation: None,
            levels_ahead: BTreeMap::new(),
            problems_ahead: Vec::new(),
            asset_files: BTreeMap::new(),
            file_needs: pipelines::FileNeeds::default(),
            fonts: None,
            fonts_installed: None,
            fonts_at: 0,
            font_problems: Vec::new(),
            font_notes: Vec::new(),
            far_cache: far_cache::FarCache::new(),
            plant_files: plant_files::PlantFiles::default(),
            plant_host: None,
            assets_revision: 0,
            models: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            model_uploads: 0,
            models_ahead: ModelsAhead::default(),
            images_ahead,
            variants_ahead,
            reserved_meshes: None,
            model_textures: TextureCache::default(),
            followed: None,
            live_stats: None,
            colour_materials: BTreeMap::new(),
            glow_materials: BTreeMap::new(),
            plant_species: BTreeMap::new(),
            coarsest: plants::Coarsest::default(),
            stream_parts: None,
            plant_meshes: PlantMeshes::default(),
            uploads: UploadCounts::default(),
            instance_lists,
            fallen_posed: std::cell::Cell::new(0),
            fallen_placed: std::cell::Cell::new(0),
            vehicles: None,
            ground_rebuilds: 0,
            ground_drawn: GroundDrawn::default(),
            hlod_builds: 0,
            hlod_notes: Vec::new(),
            lod_scale: quality_lod_scale(&vc::Quality::LOW),
            water_problems: Vec::new(),
            cable_problems: Vec::new(),
            decal_images: BTreeMap::new(),
            natural: None,
            sheet_images: BTreeMap::new(),
            sprite_problem: None,
            room_atlases: RoomAtlases::default(),
            cascades: None,
            playback: Playback::default(),
            posed: Vec::new(),
            part_poses: part_poses::PartPoses::default(),
            flash_quad,
            lights_set: Vec::new(),
            flash_instances: Vec::new(),
            reveals: Vec::new(),
            reveal_tick: 0,
            echoed: Vec::new(),
        };
        world_renderer.apply_environment(&Environment::default(), false);
        world_renderer
    }

    /// Makes the renderer's scene match `world`. Returns problems an agent can act on (an
    /// unknown plant species with the nearest known id, a mesh that could not be uploaded);
    /// they also come back with every picture until the next sync.
    ///
    /// `heights` is the world's height field when the caller has it; without it the terrain
    /// recipe is built here. The environment and the lights (every `light` component that is
    /// on) follow the world on every call. The geometry is rebuilt only when the terrain or
    /// what an entity draws changed, and everything the previous build added is freed first;
    /// a character that only walks or turns moves its instance, cheap enough for every frame,
    /// and a cable follows the entities its ends hang on the same way.
    pub fn sync(&mut self, world: &World, heights: Option<&HeightField>) -> Vec<String> {
        let _timer = picture_log::scope("sync", None);
        let sync_clock = Instant::now();
        // An item in a slot has no place in the world: it is not drawn. The scene is made of
        // the world without them (borrowed as it is when no item sits in a slot), with the
        // item a character holds mounted on its hand ([`crate::held_item`]).
        self.held_separable = crate::held_item::separable(world);
        self.held_separable
            .extend(self.loose_separable.iter().cloned());
        let mounted = &*crate::held_item::mounted(world, world.without_stowed());
        // What differs from the last synced world, listed without visiting the entities the two
        // share: in a normal frame the characters that moved. `None` when every entity has to
        // be looked at (the first sync, an entity removed, another world).
        let before = self.last_world.take();
        let changed = before
            .as_ref()
            .and_then(|before| mounted.changed_entities_since(before));
        // While cells are streamed the scene is the resident cells' view of the world
        // (`WorldRenderer::restream`); when the view was made again, for other cells or
        // another followed character, everything is looked at.
        let (world, changed) = if self.streaming.is_some() {
            let (view, remade) = self.restream(mounted, before.as_ref());
            (Cow::Owned(view), if remade { None } else { changed })
        } else {
            (Cow::Borrowed(mounted), changed)
        };
        let problems = self.sync_with(
            mounted,
            &world,
            heights,
            before.as_ref(),
            changed.as_deref(),
            false,
        );
        self.last_world = Some(mounted.clone());
        // A foretelling after this sync compares the next world with this one.
        self.foretold = Some(mounted.clone());
        self.foretold_shape = heights.map(FieldShape::of);
        // The build finished: what was decoded ahead and not taken is one build older, and
        // what has seen enough builds is let go of, its room back to the threads.
        self.images_ahead.end_of_sync();
        self.variants_ahead.end_of_sync();
        self.timings.sync_ms = elapsed_ms(sync_clock);
        problems
    }

    /// What the next [`Self::sync`] of `world` with `heights` would build, and the entities
    /// whose change makes it the scene whole: the sync's own looking over
    /// ([`Self::sync_with`]) for a scene drawn from one build (no cells streamed), without
    /// building. The world is kept for the next foretelling as the sync keeps it for the next
    /// sync, and a sync keeps it too, so the two stay level. Without a height field a change
    /// of the moved ground is said a scene build (the sync would build the ground here to
    /// find the chunks). For a measurement that counts a playthrough's builds without paying
    /// for them (AGENTS.md rule 18).
    pub fn foretell(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
    ) -> (Build, Vec<EntityId>) {
        let mounted = crate::held_item::mounted(world, world.without_stowed());
        let mut culprits = Vec::new();
        let build = match self.foretold.as_ref() {
            None => Build::Scene,
            Some(before) => {
                let changed = mounted.changed_entities_since(before);
                // The key of the world before is made only when every entity has to be
                // looked at; a frame of play looks at the entities that changed.
                let unchanged = match changed.as_deref() {
                    Some(list) => GeometryKey::same_but_for(
                        before,
                        self.foretold_shape,
                        &mounted,
                        heights,
                        list,
                    ),
                    None => {
                        GeometryKey::of_shape(before, self.foretold_shape, self.assets_revision)
                            .matches(&mounted, heights, self.assets_revision)
                    }
                };
                if unchanged {
                    Build::Nothing
                } else {
                    // As the sync decides it ([`Self::ground_change`]): the chunks of the
                    // moved ground, else the scene whole.
                    let moved = moved_by_the_simulation(&mounted);
                    culprits = changed
                        .as_deref()
                        .unwrap_or(&[])
                        .iter()
                        .copied()
                        .filter(|&id| {
                            Self::standing_changed_of(&mounted, Some(before), &moved, &[id])
                        })
                        .collect();
                    match self.ground_change(
                        &mounted,
                        Some(before),
                        heights,
                        false,
                        changed.as_deref(),
                    ) {
                        Some(_) => {
                            culprits.clear();
                            Build::Ground
                        }
                        None => Build::Scene,
                    }
                }
            }
        };
        self.foretold = Some(mounted.into_owned());
        self.foretold_shape = heights.map(FieldShape::of);
        (build, culprits)
    }

    /// How many plants were generated since the renderer was made: a count for tests (a
    /// build after a change of what stands generates none again). The middle level, which
    /// the plants' own items draw; one read from the host's files is not generated.
    pub fn plants_generated(&self) -> u64 {
        self.plant_meshes.generated()
    }

    /// How many plants were generated at their farthest level, which the far levels of
    /// cells merge, since the renderer was made: a count for tests and measurements. One
    /// read from the host's files is not generated.
    pub fn far_plants_generated(&self) -> u64 {
        self.coarsest.generated()
    }

    /// What became of the plants made ahead of the builds since the host named its folder
    /// ([`WorldRenderer::set_far_level_cache`]): read from their files, generated, kept.
    pub fn plant_cache_stats(&self) -> plant_files::PlantCacheStats {
        self.plant_files.stats
    }

    /// Where the time of the last whole build of the scene went ([`BuildTimings`]): for a
    /// measurement. Zeros before any.
    pub fn last_build_timings(&self) -> BuildTimings {
        self.build_timings
    }

    /// The resident cells' view of the mounted world `source` ([`WorldRenderer::sync`],
    /// [`crate::streaming_view`]): the entities that stand in a resident cell, a cable only
    /// when both its ends do, and the followed and the hidden character wherever they stand.
    /// `before` is the mounted world of the sync before, which the view of the sync before
    /// was last brought level with: that view is brought level with the world for the
    /// entities that changed, without walking it. The view is made again when the resident
    /// cells or the followed or the hidden character changed, when there was no sync before,
    /// or when the world cannot be compared with what it was. Says whether it was made again.
    /// The renderer keeps the view ([`WorldRenderer::stream_view`]) for the next sync, and
    /// counts what it kept.
    fn restream(&mut self, source: &World, before: Option<&World>) -> (World, bool) {
        let kept = [self.followed, self.hidden];
        let Some(streamer) = self.streaming.as_ref() else {
            return (source.clone(), true);
        };
        let cached = self
            .stream_view
            .take()
            .filter(|cached| cached.is_for(streamer.resident(), kept));
        let (view, remade) = match (cached, before) {
            (Some(mut cached), Some(before)) => {
                match cached.refresh(source, before, streamer, kept) {
                    Some(_) => (cached, false),
                    None => (StreamView::make(source, streamer, kept), true),
                }
            }
            _ => (StreamView::make(source, streamer, kept), true),
        };
        self.stream_counts.entities = view.entity_count();
        self.stream_counts.entities_left_out =
            source.entity_count().saturating_sub(view.entity_count());
        let world = view.view().clone();
        self.stream_view = Some(view);
        (world, remade)
    }

    /// [`WorldRenderer::sync`] of the scene `world` (with streaming on, the resident cells'
    /// view of the mounted world `source`; without, `source` itself), given what changed
    /// since `before` (`None`: look at everything). The environment, the lights and the sea
    /// are the mounted world's, the whole world's; what is drawn is the view's. `budgeted`:
    /// a live frame brought the resident cells in by its budgets, for the cost of the change
    /// ([`WorldRenderer::stream_cost`]).
    fn sync_with(
        &mut self,
        source: &World,
        world: &World,
        heights: Option<&HeightField>,
        before: Option<&World>,
        changed: Option<&[EntityId]>,
        budgeted: bool,
    ) -> Vec<String> {
        update_vehicles(&mut self.vehicles, source, changed);
        let mut spot_map = self.light_spots.take();
        let spots_changed = match changed {
            Some(changed) if !self.lamps_changed.is_empty() => {
                let mut ids: Vec<EntityId> = changed.to_vec();
                for id in self.lamps_changed.drain(..) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
                let ids = ids.into_boxed_slice();
                update_spots(
                    &mut spot_map,
                    source,
                    Some(&ids),
                    &self.lamps,
                    self.lamp_look,
                )
            }
            _ => {
                self.lamps_changed.clear();
                update_spots(&mut spot_map, source, changed, &self.lamps, self.lamp_look)
            }
        };
        let spots: Vec<light::Spot> = if spots_changed {
            spot_map.iter().flat_map(|m| m.values().cloned()).collect()
        } else {
            self.spots.clone()
        };
        self.light_spots = spot_map;
        // The surfaces an echo found, as lights that fade ([`WorldRenderer::set_reveals`]),
        // over the world's lights in what the GPU draws; the exposure meters the world's only.
        let echoed: Vec<light::Spot> = light::merge_echoes(
            self.reveals
                .iter()
                .map(|r| light::echo_spot(*r, self.reveal_tick))
                .collect(),
        );
        if spots != self.spots || echoed != self.echoed {
            let mut lights: Vec<vc::Light> = spots.iter().map(vc_light).collect();
            lights.extend(echoed.iter().map(vc_light));
            let dropped = self.renderer.set_lights(&lights);
            self.light_problem = (dropped > 0).then(|| {
                format!(
                    "{dropped} lights were left out where too many shine on one spot; spread \
                     the lights out or turn some off."
                )
            });
            self.spots = spots;
            self.echoed = echoed;
        }
        let lamps = !self.spots.is_empty();
        // The sun, the sky and the water follow the clock in steps of a minute of game time
        // (`picture_key`): a running clock does not set them again every frame.
        let environment_changed = self.environment.as_ref().is_none_or(|(env, l)| {
            picture_key(env) != picture_key(&world.environment) || *l != lamps
        });
        if environment_changed {
            self.apply_environment(&world.environment, lamps);
        } else if let Some((set, _)) = self.environment.as_mut() {
            // The sun, the moon and the water wait for the next step of the clock; the stars
            // and the exposure, set every frame, take the time as it is.
            *set = world.environment.clone();
        }
        // The sea and its waves follow the world's water and the environment; the renderer
        // keeps a surface that did not change, and plans it again only when the water or the
        // environment changed. The ponds are items of the scene, built again when a `water`
        // component changes ([`Scene::ponds`]).
        // The sea and the water areas are the whole world's, never a view's.
        let water_changed = water_dirty(self.water_env.as_ref(), source, before, changed);
        if water_changed {
            let water = crate::water::plan(source, &source.environment);
            self.sea_level = water.sea.as_ref().map(|sea| f64::from(sea.level));
            self.renderer.set_sea(water.sea);
            self.sea_of = water.sea_of;
            self.water_areas = water.areas;
            self.water_problems = water.problems;
            self.water_env = Some(world.environment.clone());
        }
        let unchanged = self.synced.as_ref().is_some_and(|key| match changed {
            Some(changed) => key.matches_changed(world, heights, self.assets_revision, changed),
            None => key.matches(world, heights, self.assets_revision),
        });
        // What this sync builds: nothing yet, and nothing in a sync that finds no change (the
        // last build's time stood here until the next build, in every frame between).
        self.timings.build_ms = 0.0;
        self.timings.plants_ms = 0.0;
        if unchanged {
            self.move_characters(world);
            self.move_cables(world);
            // Of the mounted world (`source`), which is what the renderer keeps
            // ([`Self::last_world`]): the view of a streamed scene has not every entity.
            self.placed_for = Some(self.placements_in(source));
        } else {
            // While cells are streamed and a view has placed them, the scene is in parts
            // (`renderer/stream_parts.rs`): a whole build makes them, and a change of the
            // resident cells with the world as it was adds the parts of the cells that came
            // in and drops those of the cells that left.
            // What plays of each character's locomotion goes on over the build: only the items
            // that draw it are new. (Until 2026-12-23 each build put every gait back at the
            // start of its stride.)
            let playing = self.take_locomotion();
            // The cells a live frame brought in by its budgets, built by the sync after the
            // frame ([`Self::stream_at`]): its change is the frame's.
            let budgeted = budgeted || self.stream_budgeted;
            let in_parts = self.in_parts();
            let standing = before.and_then(|b| source.changed_entities_since(b));
            let stale = in_parts && (self.stream_parts.is_none() || self.stale_models(source));
            // The terrain, the ground's grid, the sheets or the assets changed: what stands
            // was built from other ground (the chunks, the roads, the tile maps).
            let scene_inputs = self
                .synced
                .as_ref()
                .is_some_and(|key| key.same_scene_inputs(source, heights, self.assets_revision));
            let inputs = !scene_inputs
                || self
                    .synced
                    .as_ref()
                    .is_none_or(|key| !key.same_inputs(source, heights, self.assets_revision));
            let whole = stale
                || inputs
                || standing
                    .as_deref()
                    .is_none_or(|list| Self::standing_changed(source, before, list));
            // What the build took, apart from the looking over that found it due.
            let build_clock = Instant::now();
            // A change of the moved ground alone redraws the chunks it touched, where they
            // stand (`renderer/ground.rs`); any other change builds the scene as before.
            let ground = scene_inputs
                .then(|| self.ground_change(source, before, heights, stale, standing.as_deref()))
                .flatten();
            let partial = match (&ground, in_parts) {
                (Some(dirty), false) => self.rebuild_ground(world, heights, dirty),
                (Some(dirty), true) => self.restream_ground(source, world, heights, dirty),
                (None, false) => {
                    self.rebuild(world, heights);
                    false
                }
                (None, true) if whole => {
                    self.rebuild_parts(source, world, heights);
                    false
                }
                (None, true) => {
                    self.restream_cells(
                        source,
                        world,
                        heights,
                        standing.as_deref().unwrap_or(&[]),
                        budgeted,
                    );
                    false
                }
            };
            if partial && let (Some(before), Some(changed)) = (before, standing.as_deref()) {
                self.reheap(world, before, changed);
            }
            self.timings.build_ms = elapsed_ms(build_clock);
            if partial {
                self.ground_rebuilds += 1;
            } else {
                self.rebuilds += 1;
            }
            self.stream_budgeted = false;
            self.give_locomotion(playing);
            self.synced = Some(GeometryKey::of(world, heights, self.assets_revision));
            self.move_characters(world);
            self.move_cables(world);
            self.placed_for = Some(self.placements_in(source));
        }
        if unchanged {
            // The tiles a command changed: the heads were the same, so nothing was rebuilt.
            self.refresh_tiles(world, changed);
        }
        self.move_shapes(source);
        self.move_models(source, changed);
        self.move_decals(world);
        self.move_glows(world);
        self.move_sprites(world);
        // The water the document keeps is drawn where the host handed no layer of a running
        // world: a pour where nobody played, a run a session kept.
        if self.runoff.seen.is_none() && self.runoff.follow.is_none() {
            let kept = crate::runoff::document_view(source);
            let same = match (&self.runoff.document, &kept) {
                (Some(a), Some(b)) => a.revision == b.revision,
                (None, None) => true,
                _ => false,
            };
            if !same {
                self.runoff.document = kept;
                self.runoff.dirty = true;
            }
        }
        if self.ruts.dirty || self.runoff.wants_work() {
            let mut problems = std::mem::take(&mut self.problems);
            let own = self.own_field.clone();
            let field = heights.or(own.as_deref());
            self.place_ruts(field, &mut problems);
            // The water after the ruts: a tile made again is drawn over them.
            self.place_runoff(source, field, &mut problems);
            self.problems = problems;
        }
        self.problems()
    }

    /// Lets go of the world the last sync kept (a copy that shares its entities, so it keeps
    /// them alive) and of what was worked out from it: call it when the world is closed. The
    /// next [`WorldRenderer::sync`] looks at everything again and rebuilds the scene.
    pub fn release_world(&mut self) {
        self.last_world = None;
        self.placed_for = None;
        self.preparation = None;
        self.foretold = None;
        self.foretold_shape = None;
        self.loose_separable.clear();
        self.light_spots = None;
        self.vehicles = None;
        self.lamps.clear();
        self.lamp_look = None;
        self.lamps_changed.clear();
        self.water_env = None;
        self.synced = None;
        // The view of its resident cells goes with the world; the streamer's rule stays.
        self.stream_view = None;
        self.stream_counts.reset();
        // Nothing plays in a world that is closed: another opened starts at rest.
        self.playback.clear();
        self.posed.clear();
        self.part_poses.clear();
        self.take_locomotion();
        self.gaits = None;
        self.eased.clear();
        self.recent_reloads.clear();
        self.reloaded.clear();
    }

    /// What plays of each character's locomotion, by entity and model, out of the groups that
    /// draw them, which are left with new ones ([`Self::give_locomotion`]).
    fn take_locomotion(&mut self) -> BTreeMap<(EntityId, String), LocomotionState> {
        let models = &self.built.models;
        let mut playing = BTreeMap::new();
        for group in &mut self.built.characters {
            let Some(row) = group.model.and_then(|i| models.get(i)) else {
                continue;
            };
            for (id, state) in group.ids.iter().zip(&mut group.locomotion) {
                let state = std::mem::take(state);
                if state.state().is_some() {
                    playing.entry((*id, row.asset.clone())).or_insert(state);
                }
            }
        }
        playing
    }

    /// Hands what [`Self::take_locomotion`] took to the groups that draw those characters on
    /// that model now. A model that was read again has other clips: its locomotion starts anew
    /// at the next step, as with any other machine.
    fn give_locomotion(&mut self, mut playing: BTreeMap<(EntityId, String), LocomotionState>) {
        // What was worked out from the ticks may be of clips that were read again.
        self.eased.clear();
        let models = &self.built.models;
        for group in &mut self.built.characters {
            let Some(row) = group.model.and_then(|i| models.get(i)) else {
                continue;
            };
            for (id, state) in group.ids.iter().zip(&mut group.locomotion) {
                if let Some(played) = playing.remove(&(*id, row.asset.clone())) {
                    *state = played;
                }
            }
        }
    }

    /// Streams cells near the viewer from now on (`docs/design/streaming.md`): the scene
    /// keeps the entities, plants and terrain chunks of the cells within
    /// [`StreamingSettings::radius_m`] of the view uploaded, and nothing of the cells beyond
    /// `radius_m + band_m`; between the two a cell stays as it was. The followed and the
    /// hidden character stay drawn wherever they stand, and the environment, the lights, the
    /// sea and the endless ground are the whole world's, as they always were. The rule starts
    /// where the one before stood ([`Self::set_view_point`], a frame, a picture); before any
    /// view was given, the whole world is resident. The scene is built again at the next
    /// sync, and again whenever a frame or a picture finds the view among other cells: a
    /// live frame brings in [`StreamingSettings::cells_per_frame`] cells at the most, a
    /// picture every one within the radius. An invalid setting is an error naming the
    /// parameter, and nothing changes.
    pub fn set_streaming(&mut self, settings: StreamingSettings) -> Result<(), String> {
        let point = self.streaming.as_ref().and_then(Streamer::point);
        let mut streamer = Streamer::new(settings).map_err(|e| e.to_string())?;
        // What a memory budget was told of the cells is the cells', not the settings': a new
        // rule with a budget starts knowing what the one before did.
        if let (Some(before), Some(after)) = (
            self.streaming
                .as_mut()
                .and_then(Streamer::memory_budget_mut),
            streamer.memory_budget_mut(),
        ) {
            after.remember(before);
        }
        // Where the camera looks is the camera's, not the settings', and where the lowest
        // ground lies is the scene's.
        if let Some(look) = self.streaming.as_ref().and_then(Streamer::looking) {
            let _ = streamer.look(Some(look));
        }
        if streamer.ground(self.lowest_ground()).is_err() {
            let _ = streamer.ground(None);
        }
        if let Some(point) = point {
            streamer.update(point, None);
        }
        self.streaming = Some(streamer);
        // The scene is the resident cells' from the next sync on.
        self.stream_view = None;
        self.synced = None;
        self.stream_cost = None;
        Ok(())
    }

    /// The whole world is resident again, as it always was without streaming. The scene is
    /// built again at the next sync.
    pub fn stop_streaming(&mut self) {
        if self.streaming.take().is_some() {
            self.stream_view = None;
            self.stream_counts.reset();
            self.synced = None;
            self.stream_cost = None;
        }
    }

    /// Where the view stands from now on, world metres: with cells streamed, every cell
    /// within the radius of this place is resident from the next sync on, whatever a live
    /// frame's budget. A host that knows where its next picture is looked from calls it
    /// before the sync (as the command line does), so the scene is built once, for those
    /// cells; a frame or a picture finds the eye itself. A point that is not a number
    /// changes nothing.
    pub fn set_view_point(&mut self, eye: [f64; 3]) {
        if let Some(streamer) = self.streaming.as_mut()
            && streamer.update(eye, None)
        {
            self.stream_budgeted = false;
        }
    }

    /// Whether cells are streamed: [`Self::streaming`] says how, and costs a look at each.
    pub fn is_streaming(&self) -> bool {
        self.streaming.is_some()
    }

    /// The view stands at `eye` and the cells within `near_m` of it that are not resident come
    /// in at the next sync, whatever a live frame's budget; the others as frames bring them
    /// ([`Streamer::update_near`]). Says whether any came in.
    pub fn bring_near(&mut self, eye: [f64; 3], near_m: f64) -> bool {
        let brought = self
            .streaming
            .as_mut()
            .is_some_and(|streamer| streamer.update_near(eye, near_m));
        if brought {
            self.stream_budgeted = false;
        }
        brought
    }

    /// What the streamer keeps and waits for, and what the last build kept of the world and
    /// left out for its sake ([`gamecraft_project::streaming::StreamingReport`]); `None`
    /// while streaming is off.
    pub fn streaming(&self) -> Option<StreamingReport> {
        let streamer = self.streaming.as_ref()?;
        let mut report = streamer.report();
        report.entities = self.stream_counts.entities;
        report.entities_left_out = self.stream_counts.entities_left_out;
        report.chunks = self.stream_counts.chunks;
        report.chunks_left_out = self.stream_counts.chunks_left_out;
        report.resident_bytes = self.resident_bytes();
        report.last_change = self.stream_cost;
        Some(report)
    }

    /// What the resident cells hold on the GPU, counted: the uploaded bytes of every resident
    /// cell's part and of every terrain chunk a resident cell touches (the apron of the
    /// terrain's border with them, when the whole field is resident). What a cell's leaving
    /// frees; what is whole over the view and the models' files, kept from one build to the
    /// next, are not in it. 0 while the scene is not in parts.
    pub fn resident_bytes(&self) -> u64 {
        let Some(parts) = self.stream_parts.as_ref() else {
            return 0;
        };
        let mut bytes = parts
            .cells
            .values()
            .fold(0_u64, |sum, part| sum.saturating_add(part.built.uploaded));
        bytes = parts
            .chunks
            .values()
            .fold(bytes, |sum, chunk| sum.saturating_add(chunk.bytes));
        parts
            .apron
            .as_ref()
            .map_or(bytes, |apron| bytes.saturating_add(apron.bytes))
    }

    /// The height of the lowest ground of the last build, metres: the bottom of the scene's
    /// box, which holds the terrain's lowest sample and every entity's base; `None` before
    /// any. What the streamer takes the footprint of a camera that looks steeply down against
    /// ([`Streamer::ground`]).
    fn lowest_ground(&self) -> Option<f64> {
        self.scene
            .and_then(|(lo, _)| lo.y.is_finite().then_some(lo.y))
    }

    /// Whether the scene is not the resident cells' as the streamer has them now: streaming
    /// is on and no view was made for its cells and the followed and the hidden character
    /// ([`Self::stream_view`]).
    fn stream_outdated(&self) -> bool {
        let Some(streamer) = self.streaming.as_ref() else {
            return false;
        };
        self.stream_view
            .as_ref()
            .is_none_or(|view| !view.is_for(streamer.resident(), [self.followed, self.hidden]))
    }

    /// A frame or a picture from `eye` finds the cells round it: the streamer's resident set
    /// changes, a live frame (`settled` false) by a frame's budget of cells
    /// ([`StreamingSettings::cells_per_frame`]) and a picture by every cell within the
    /// radius. Says whether the scene was built again for them, over the height field the
    /// host hands: a picture's host does ([`Self::render_view_over`]); a live frame has
    /// none, and the scene stays as it was built until the sync of the next frame builds it
    /// for the new cells ([`Self::stream_outdated`]).
    ///
    /// `look` is where the camera looks, for the cells its frustum meets
    /// ([`StreamingSettings::frustum_far_m`]); `None` (a camera without a perspective, or one
    /// that looks at its own eye) keeps the round alone.
    fn stream_at(
        &mut self,
        eye: [f64; 3],
        look: Option<ViewLook>,
        settled: bool,
        field: Option<&HeightField>,
    ) -> bool {
        // The lowest ground of the last build, for the footprint of a camera that looks
        // steeply down ([`Self::lowest_ground`]).
        let ground = self.lowest_ground();
        if let Some(streamer) = self.streaming.as_mut() {
            // A look that is not whole is no look: the round alone.
            if streamer.look(look).is_err() {
                let _ = streamer.look(None);
            }
            // The ground is finite whenever there is a scene; without one nothing is said.
            if streamer.ground(ground).is_err() {
                let _ = streamer.ground(None);
            }
            if settled {
                if streamer.update(eye, None) {
                    self.stream_budgeted = false;
                }
            } else {
                // A live frame: by both budgets, counting what each cell would upload before
                // anything is.
                let cells = streamer.settings().cells_per_frame;
                let bytes = streamer.settings().budget_bytes;
                let Self {
                    last_world,
                    stream_parts,
                    plant_meshes,
                    models,
                    decal_images,
                    room_atlases,
                    ..
                } = self;
                if streamer.update_budgeted(eye, cells, bytes, &mut |cell| {
                    cell_cost_of(
                        last_world.as_ref(),
                        stream_parts.as_ref(),
                        plant_meshes,
                        models,
                        decal_images,
                        room_atlases,
                        cell,
                    )
                }) {
                    self.stream_budgeted = true;
                }
            }
        }
        if !self.stream_outdated() {
            return false;
        }
        let (Some(field), Some(source)) = (field, self.last_world.clone()) else {
            self.stream_view = None;
            return false;
        };
        // The cells changed, not the world: what is drawn is built for the new cells.
        let (view, _) = self.restream(&source, Some(&source));
        let _ = self.sync_with(&source, &view, Some(field), Some(&source), None, !settled);
        true
    }

    /// The problems of the last sync, the lights', the held view's and the map's included.
    fn problems(&self) -> Vec<String> {
        let mut problems = self.problems.clone();
        if let Some(first) = &self.held_view_problem
            && !self.ui_problems.contains(first)
        {
            // A problem of the interface is among its sentences below, all of them; any
            // other first problem (the held view's, a layer that was not painted) is this one.
            problems.push(first.clone());
        }
        problems.extend(self.ui_problems.iter().cloned());
        problems.extend(self.map.problems.iter().cloned());
        problems.extend(self.light_problem.iter().cloned());
        problems.extend(self.water_problems.iter().cloned());
        problems.extend(self.cable_problems.iter().cloned());
        problems.extend(self.far_cache.notes());
        problems.extend(self.plant_files.notes());
        problems.extend(self.font_problems.iter().cloned());
        problems.extend(self.font_notes.iter().cloned());
        problems.extend(self.particle_problems.iter().cloned());
        problems.extend(self.sprite_problem.iter().cloned());
        // The door's refusals ([`door`]): counted since the renderer was made, said once.
        if self.instance_lists.refused.load(Ordering::Relaxed) > 0 {
            problems.push(door::REFUSED_LINE.to_string());
        }
        problems
    }

    /// The fonts of the interface, from now on: the body's and the titles', by path inside a
    /// pack's `assets/` folder (`fonts/round.ttf`; `docs/design/ui.md`, *Fonts*), their bytes
    /// handed over like any asset ([`WorldRenderer::provide_asset`]). Until a file arrives the
    /// engine's fonts are used and the frames say so; a file that is no font a screen can be
    /// written in is refused, with the reason, and the engine's fonts stay. A pack's font is
    /// drawn in front of the engine's in the HUD, the inventory and the menus; a character it
    /// lacks is drawn by the engine's font and noted ([`WorldRenderer::font_notes`]); a
    /// character no font has is drawn as a box and noted as such. `None` for both is the
    /// engine's fonts again.
    pub fn set_fonts(&mut self, body: Option<&str>, title: Option<&str>) {
        let next = body.map(|body| {
            (
                resolve_uri("", body).unwrap_or_else(|_| body.to_string()),
                title.map(|title| resolve_uri("", title).unwrap_or_else(|_| title.to_string())),
            )
        });
        if next != self.fonts {
            self.fonts = next;
            self.sync_fonts();
        }
    }

    /// The egui context of the interface, with the fonts in use: the window measures a menu's
    /// rows with it, as the picture lays them out.
    pub fn ui_context(&self) -> egui::Context {
        self.ui.context()
    }

    /// The characters the frames drew that the pack's fonts lacked, each once, as sentences
    /// (what fell back to the engine's font, and what was drawn as a box).
    pub fn font_notes(&self) -> &[String] {
        &self.font_notes
    }

    /// Why the fonts named could not be installed: a file not handed over, or one that is no
    /// font a screen can be written in (with the reason). The engine's fonts are used then.
    pub fn font_problems(&self) -> &[String] {
        &self.font_problems
    }

    /// What the last frame could not draw of the interface: the HUD, a screen, or the loading
    /// screen ([`WorldRenderer::draw_loading`]).
    pub fn ui_problems(&self) -> &[String] {
        &self.ui_problems
    }

    /// Gives the interface the fonts named ([`WorldRenderer::set_fonts`]) from the files
    /// handed over so far: the outcome's problems are the frames'. Called when the names
    /// change and when an asset file arrives.
    fn sync_fonts(&mut self) {
        if self.fonts == self.fonts_installed && self.fonts_at == self.assets_revision {
            return;
        }
        let mut problems = Vec::new();
        if let Some((body_path, title_path)) = self.fonts.clone() {
            let files = &self.asset_files;
            match files.get(&body_path) {
                None => {
                    problems.push(format!(
                        "The font `{body_path}` of the interface was not handed over: the \
                         engine's font is used until its file is"
                    ));
                    let _ = self.ui.set_pack_fonts(None, None);
                }
                Some(body) => {
                    // The titles' font: its own file, or (none named, or not handed over
                    // yet) the body's.
                    let mut title = None;
                    if let Some(title_path) = &title_path {
                        match files.get(title_path) {
                            Some(bytes) => title = Some((title_path.as_str(), bytes.as_slice())),
                            None => problems.push(format!(
                                "The title font `{title_path}` was not handed over: the body's \
                                 font is used for the titles until its file is"
                            )),
                        }
                    }
                    // The notes name a font by its id (`aileron-bold`), as its pack does.
                    let id =
                        |path: &str| gamecraft_project::font_id(path).unwrap_or(path).to_string();
                    let title_id = title.as_ref().map(|(path, bytes)| (id(path), *bytes));
                    let title = title_id.as_ref().map(|(id, bytes)| (id.as_str(), *bytes));
                    let body_id = id(&body_path);
                    if let Err(why) = self
                        .ui
                        .set_pack_fonts(Some((body_id.as_str(), body.as_slice())), title)
                    {
                        problems.push(why);
                    }
                }
            }
        } else {
            let _ = self.ui.set_pack_fonts(None, None);
        }
        self.fonts_installed = self.fonts.clone();
        self.fonts_at = self.assets_revision;
        self.font_problems = problems;
        self.font_notes.clear();
    }

    /// What to draw of the HUD over every live frame ([`WorldRenderer::draw`]) and every
    /// picture ([`WorldRenderer::render`]) from now on, or `None` to draw nothing: the widgets
    /// of a profile with what each shows ([`crate::hud`]), after the world and the held view.
    /// An image whose file was not handed over ([`WorldRenderer::provide_asset`]) is not drawn
    /// and is a problem of the frames ([`WorldRenderer::held_view_problem`]).
    pub fn set_hud(&mut self, frame: Option<crate::hud::HudFrame>) {
        self.hud = frame;
    }

    /// The loading screen to draw over every live frame and picture from now on, or `None`
    /// for none (`docs/design/hud.md`, *Loading screens*): its background, its widgets and,
    /// when loading failed, the sentence and the Back button ([`crate::loading`]), over
    /// everything else. A window draws it alone ([`WorldRenderer::draw_loading`]) while the
    /// scene is prepared; a picture of it alone is [`WorldRenderer::loading_still`].
    pub fn set_loading(&mut self, frame: Option<crate::loading::LoadingFrame>) {
        self.loading = frame;
    }

    /// Draws the loading screen ([`WorldRenderer::set_loading`]) alone into `target` (a view in
    /// its texture's own format): no world, no held view, nothing but the screen. Without a
    /// loading screen set, the background is a plain dark one. Errors name what is wrong.
    pub fn draw_loading(
        &mut self,
        target: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        let format = Blit::check_target(&self.device, target)?;
        let (width, height) = self.size;
        // The sheet of the game's map is read and uploaded meanwhile ([`Self::expect_map`]).
        self.advance_map(Pace::Frame { slice: true });
        let built = self.loading_ui(width, height);
        // The screen's own background covers the target; without a screen it is cleared.
        if built.is_none() {
            let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gamecraft loading clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            return Ok(());
        }
        if let Some((frame, problems)) = built {
            self.ui_problems = problems;
            self.ui
                .paint(&self.device, &self.queue, encoder, target, format, frame)
                .map_err(|why| RenderError::Failed(format!("the loading screen: {why}")))?;
        }
        Ok(())
    }

    /// A picture of the loading screen alone, `width` x `height` pixels: what
    /// [`WorldRenderer::draw_loading`] draws, read back, for `view.render {loading}` and a
    /// test. No world is synced or drawn. Native only.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn loading_still(&mut self, width: u32, height: u32) -> Result<Picture, RenderError> {
        for (name, value, max) in [
            ("width", width, PICTURE_MAX_WIDTH),
            ("height", height, PICTURE_MAX_HEIGHT),
        ] {
            if !(PICTURE_MIN_SIDE..=max).contains(&value) {
                return Err(RenderError::BadRequest(format!(
                    "{name} {value} is outside {PICTURE_MIN_SIDE} to {max} pixels; use a value \
                     in that range"
                )));
            }
        }
        let background = self
            .loading
            .as_ref()
            .map_or([0.0, 0.0, 0.0, 1.0], |f| f.screen.background.color);
        let byte = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        let pixel = [
            byte(background[0]),
            byte(background[1]),
            byte(background[2]),
            255,
        ];
        let count = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| RenderError::BadRequest("the picture is too large".into()))?;
        let mut rgba: Vec<u8> = Vec::with_capacity(count.saturating_mul(4));
        for _ in 0..count {
            rgba.extend_from_slice(&pixel);
        }
        let mut problems = Vec::new();
        if let Some((frame, ui_problems)) = self.loading_ui(width, height) {
            problems = ui_problems;
            let mut built = Some(frame);
            let mut paint_error: Option<String> = None;
            let (device, queue) = (&self.device, &self.queue);
            let ui = &mut self.ui;
            let mut over = |encoder: &mut wgpu::CommandEncoder,
                            view: &wgpu::TextureView,
                            format: wgpu::TextureFormat| {
                if let Some(frame) = built.take()
                    && let Err(why) = ui.paint(device, queue, encoder, view, format, frame)
                {
                    paint_error = Some(why);
                }
            };
            sprites::composite_still(
                (&self.device, &self.queue),
                &mut self.sprites,
                (width, height),
                &mut rgba,
                &[],
                Some(&mut over),
            )
            .map_err(|e| RenderError::Failed(format!("the loading screen: {e}")))?;
            if let Some(why) = paint_error {
                return Err(RenderError::Failed(format!("the loading screen: {why}")));
            }
        }
        Ok(Picture {
            width,
            height,
            rgba,
            stats: PictureStats::default(),
            problems,
        })
    }

    /// The loading screen built as a frame of interface for `width` x `height` pixels, with
    /// the sentences of what it could not draw; `None` without a loading screen.
    fn loading_ui(&mut self, width: u32, height: u32) -> Option<(crate::ui::UiFrame, Vec<String>)> {
        let frame = self.loading.clone()?;
        let theme = self.theme;
        let found = self.ui_images(frame.images());
        let mut problems = Vec::new();
        let built = self.ui.run([width.max(1), height.max(1)], |_, painter| {
            problems = crate::loading::paint(
                painter,
                &frame,
                [width.max(1) as f32, height.max(1) as f32],
                &mut |path| found.get(path).copied(),
                &theme,
            );
        });
        Some((built, problems))
    }

    /// The inventory screen to draw over every live frame and picture from now on, or `None`
    /// for none (`docs/design/ui.md`): its panes, laid out by the pack's layout
    /// ([`crate::inventory`]), in the place of the HUD's widgets (its screen effects stay
    /// under it). An image whose file was not handed over is not drawn and is a problem of the
    /// frames ([`WorldRenderer::held_view_problem`]).
    pub fn set_inventory(&mut self, frame: Option<crate::inventory::InventoryFrame>) {
        self.inventory = frame;
    }

    /// The menu to draw over every live frame and picture from now on, or `None` for none
    /// (`docs/design/ui.md`): what it shows comes from the engine and the host (`ui.state`),
    /// laid out by [`crate::menu`] in the place of the HUD's widgets (its screen effects stay
    /// under it). A window hands the pointer's place for the rows to light. A picture says in
    /// its `problems` what the layout could not draw of it (a line that does not fit).
    pub fn set_menu(&mut self, frame: Option<crate::menu::MenuFrame>) {
        self.menu = frame;
    }

    /// The panels to draw beside the world over every live frame and picture from now on, or
    /// `None` for none ([`crate::panel`]): rows laid out by whoever shows them (the game
    /// master's mode of the window), drawn over the HUD's widgets. A menu or the inventory
    /// screen, while open, is drawn instead of them.
    pub fn set_panels(&mut self, frame: Option<crate::panel::PanelFrame>) {
        self.panels = frame.filter(|f| !f.panels.is_empty());
    }

    /// What is drawn over the world at world anchors over every live frame and picture from
    /// now on, or `None` for none ([`crate::overlay`]): the game master's badges, placed in
    /// pixels by the mode and painted with the interface's fonts over the HUD's widgets and
    /// under the panels, and the mode's lines in the world or over it, drawn with the overlay
    /// lines. A menu or the inventory screen, while open, is drawn instead of its badges.
    pub fn set_overlay(&mut self, frame: Option<crate::overlay::OverlayFrame>) {
        self.overlay = frame.filter(|f| !f.is_empty());
    }

    /// How the interface looks and speaks beyond the packs, from now on: the colour palette
    /// and the text size (`theme`, the player's settings, `docs/design/locale.md`) and the
    /// language the engine's own words of the screens are read in (`texts`: the session's
    /// catalog and language, [`gamecraft_engine::Session::catalog_texts`]).
    pub fn set_ui(&mut self, theme: crate::theme::Theme, texts: Arc<dyn Translate + Send + Sync>) {
        self.theme = theme;
        self.texts = texts;
    }

    /// The palette and the text size in use.
    pub fn theme(&self) -> &crate::theme::Theme {
        &self.theme
    }

    /// The egui textures of `paths` that the files handed over have, by path.
    fn ui_images(&mut self, paths: Vec<String>) -> BTreeMap<String, (egui::TextureId, [f32; 2])> {
        let mut found = BTreeMap::new();
        for path in paths {
            if self
                .sprite_textures
                .size_of(&path, &self.asset_files, &mut self.images_ahead)
                .is_none()
            {
                continue;
            }
            if let Some(pixels) = self.sprite_textures.pixels(&path) {
                found.insert(path.clone(), self.ui.image(&path, pixels));
            }
        }
        found
    }

    /// What to draw of a held item's view over every live frame ([`WorldRenderer::draw`]) and
    /// every picture ([`WorldRenderer::render`]) from now on, or `None` to draw nothing: the
    /// overlay over the whole target and the item's compass face
    /// ([`crate::held_view`]), after the world and before anything else. The field of view is
    /// the caller's to narrow ([`crate::held_view::fov_deg`]): a picture's camera is given,
    /// and the window narrows its own. An image whose file was not handed over
    /// ([`WorldRenderer::provide_asset`]) is not drawn and is a problem of the frames
    /// ([`WorldRenderer::held_view_problem`]).
    pub fn set_held_view(&mut self, frame: Option<HeldViewFrame>) {
        self.held_view = frame;
    }

    /// What could not be drawn of the held view in the last frame, as a sentence; `None` when
    /// everything was, or nothing was to be drawn.
    pub fn held_view_problem(&self) -> Option<&str> {
        self.held_view_problem.as_deref()
    }

    /// The bytes of an asset file handed over ([`WorldRenderer::provide_asset`]), by its
    /// resolved path, or `None` when none were: what a window hands a renderer of its own
    /// before it draws with them.
    pub fn asset(&self, path: &str) -> Option<&[u8]> {
        self.asset_files.get(path).map(Vec::as_slice)
    }

    /// Keeps the pixels of an image that is no pack's file under `path`: a tile's picture the
    /// window drew itself ([`crate::panel::PanelRowKind::Tile`]). The panels may name it from
    /// now on; it is drawn until it is kept again under the same path.
    pub fn set_tile_image(&mut self, path: &str, pixels: &crate::model::Rgba) {
        self.sprite_textures.keep(path, pixels.clone());
        self.ui.forget(path);
    }

    /// The held view and then the map on a picture of `width` x `height` pixels (in the order
    /// to draw them) and, from the images' side, what of the held view cannot be drawn. The
    /// map's own images are taken along at `pace` first.
    fn overlays_on(
        &mut self,
        width: u32,
        height: u32,
        pace: Pace,
    ) -> (Vec<Arc<sprites::Batch>>, Vec<String>) {
        let (mut quads, mut held_problems) = self.held_view_on(width, height);
        // A telescopic sight the eye looks through: its reticle image and its eyepiece, under
        // everything else.
        if let Some(frame) = self.scope.clone() {
            let (scope_quads, problems) = {
                let files = &self.asset_files;
                let textures = &mut self.sprite_textures;
                let decoded = &mut self.images_ahead;
                let mut size_of = |image: &str| textures.size_of(image, files, decoded);
                frame.quads(width.max(1), height.max(1), &mut size_of)
            };
            let unreadable = scope_quads
                .iter()
                .find_map(|quad| self.sprite_textures.problem(&quad.image));
            quads.splice(..0, scope_quads);
            held_problems.extend(problems);
            held_problems.extend(unreadable);
        }
        // The HUD's screen effects, under its widgets (`ui_frame_on` paints those). Over the
        // map, with the hit markers that one paints: a hit is seen while the map is open
        // (2026-12-31); the effects would be hidden under the sheet.
        let map_open = self.map.frame.is_some();
        if !map_open && let Some(frame) = &self.hud {
            quads.extend(crate::hud::effect_quads(
                frame,
                [f64::from(width.max(1)), f64::from(height.max(1))],
                &self.theme,
            ));
        }
        let mut batches = Vec::new();
        if !quads.is_empty() {
            batches.push(Arc::new(sprites::batch_of(
                &quads,
                width,
                height,
                &sprites::Gpu {
                    device: &self.device,
                    queue: &self.queue,
                    files: &self.asset_files,
                },
                &self.sprites,
                &mut self.sprite_textures,
            )));
        }
        self.advance_map(pace);
        batches.extend(self.map_on(width, height));
        if map_open && let Some(frame) = &self.hud {
            let over = crate::hud::effect_quads(
                frame,
                [f64::from(width.max(1)), f64::from(height.max(1))],
                &self.theme,
            );
            if !over.is_empty() {
                batches.push(Arc::new(sprites::batch_of(
                    &over,
                    width,
                    height,
                    &sprites::Gpu {
                        device: &self.device,
                        queue: &self.queue,
                        files: &self.asset_files,
                    },
                    &self.sprites,
                    &mut self.sprite_textures,
                )));
            }
        }
        (batches, held_problems)
    }

    /// The HUD's widgets built as a frame of interface for a picture of `width` x `height`
    /// pixels, with the sentences of the images that cannot be shown; `None` when there is
    /// nothing to paint (no HUD, only screen effects, or the map screen is open).
    fn ui_frame_on(
        &mut self,
        width: u32,
        height: u32,
    ) -> Option<(crate::ui::UiFrame, Vec<String>)> {
        let (built, problems) = self.ui_frame_built(width, height)?;
        // The characters of this frame the pack's fonts lacked, each once.
        self.font_notes.extend(built.notes.iter().cloned());
        Some((built, problems))
    }

    /// [`WorldRenderer::ui_frame_on`] without the fonts' notes.
    fn ui_frame_built(
        &mut self,
        width: u32,
        height: u32,
    ) -> Option<(crate::ui::UiFrame, Vec<String>)> {
        if self.loading.is_some() {
            return self.loading_ui(width, height);
        }
        // The map screen takes the HUD's place, but the signs of a hit are drawn over it
        // (2026-12-31): a hit is seen while the map is open, as it is over any screen.
        if self.map.frame.is_some() {
            let frame = self.hud.clone().filter(crate::hud::has_markers)?;
            let found = self.ui_images(crate::hud::marker_images(&frame));
            let theme = self.theme;
            let mut problems = Vec::new();
            let built = self.ui.run([width.max(1), height.max(1)], |_, painter| {
                problems = crate::hud::paint_markers(
                    painter,
                    &frame,
                    [width.max(1) as f32, height.max(1) as f32],
                    &mut |path| found.get(path).copied(),
                    &theme,
                );
            });
            return Some((built, problems));
        }
        let theme = self.theme;
        let texts = self.texts.clone();
        if let Some(menu) = self.menu.clone() {
            // The pack's images the screen draws (the marks of its scores), handed over first.
            let found = self.ui_images(crate::menu::images(&menu.view));
            let mut problems = Vec::new();
            let built = self.ui.run([width.max(1), height.max(1)], |_, painter| {
                problems = crate::menu::paint(
                    painter,
                    &menu,
                    [width.max(1) as f32, height.max(1) as f32],
                    &theme,
                    &|path| found.get(path).copied(),
                );
            });
            return Some((built, problems));
        }
        if let Some(screen) = self.inventory.clone() {
            let found = self.ui_images(screen.images());
            let mut problems = Vec::new();
            let built = self.ui.run([width.max(1), height.max(1)], |_, painter| {
                problems = crate::inventory::paint(
                    painter,
                    &screen,
                    [width.max(1) as f32, height.max(1) as f32],
                    &mut |path| found.get(path).copied(),
                    &theme,
                    texts.as_ref(),
                );
            });
            return Some((built, problems));
        }
        let panels = self.panels.clone();
        let overlay = self.overlay.clone();
        let frame = self.hud.clone().filter(crate::hud::has_widgets);
        if frame.is_none() && panels.is_none() && overlay.is_none() {
            return None;
        }
        let found = match &frame {
            Some(frame) => self.ui_images(crate::hud::images(frame)),
            None => Default::default(),
        };
        // The pictures of the catalog's tiles, as textures of the interface.
        let tile_images = match &panels {
            Some(panels) => self.ui_images(panels.images()),
            None => Default::default(),
        };
        let mut problems = Vec::new();
        let built = self.ui.run([width.max(1), height.max(1)], |_, painter| {
            if let Some(frame) = &frame {
                problems = crate::hud::paint(
                    painter,
                    frame,
                    [width.max(1) as f32, height.max(1) as f32],
                    &mut |path| found.get(path).copied(),
                    &theme,
                );
            }
            if let Some(overlay) = &overlay {
                crate::overlay::paint(painter, overlay, &theme);
            }
            if let Some(panels) = &panels {
                crate::panel::paint(painter, panels, &theme, &|path| {
                    tile_images.get(path).map(|(texture, _)| *texture)
                });
            }
        });
        Some((built, problems))
    }

    /// The quads of the held view on a picture of `width` x `height` pixels and, from the
    /// images' side, what of them cannot be drawn (the first thing).
    fn held_view_on(&mut self, width: u32, height: u32) -> (Vec<SpriteQuad>, Vec<String>) {
        let Some(frame) = self.held_view.clone() else {
            return (Vec::new(), Vec::new());
        };
        let files = &self.asset_files;
        let textures = &mut self.sprite_textures;
        let decoded = &mut self.images_ahead;
        let mut size_of = |image: &str| textures.size_of(image, files, decoded);
        let (quads, problems) = held_view_quads(
            &frame,
            f64::from(width.max(1)),
            f64::from(height.max(1)),
            &mut size_of,
        );
        let unreadable = quads
            .iter()
            .find_map(|quad| self.sprite_textures.problem(&quad.image));
        (quads, problems.into_iter().chain(unreadable).collect())
    }

    /// Draws the held view's and the map's sprites over `target` (of `format`), on top of the
    /// frame.
    fn draw_sprites(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) {
        let (width, height) = self.size;
        // While the map is open the player waits for its sheet: a page works at it.
        let slice = self.map.frame.is_some();
        let (batches, problems) = self.overlays_on(width, height, Pace::Frame { slice });
        self.sprites
            .record(&self.device, encoder, target, format, &batches);
        let mut problems = problems;
        self.ui_problems.clear();
        if let Some((built, ui_problems)) = self.ui_frame_on(width, height) {
            problems.extend(ui_problems.iter().cloned());
            self.ui_problems.extend(ui_problems);
            if let Err(why) =
                self.ui
                    .paint(&self.device, &self.queue, encoder, target, format, built)
            {
                let sentence = format!("The HUD was not drawn: {why}.");
                problems.push(sentence.clone());
                self.ui_problems.push(sentence);
            }
        }
        self.held_view_problem = problems.into_iter().next();
    }

    /// The held view's and the map's sprites composited onto the pixels of a still (native
    /// only).
    #[cfg(not(target_arch = "wasm32"))]
    fn composite_sprites(&mut self, width: u32, height: u32, rgba: &mut [u8]) {
        let (batches, mut problems) = self.overlays_on(width, height, Pace::Whole);
        let ui = self.ui_frame_on(width, height);
        let mut built = None;
        self.ui_problems.clear();
        if let Some((frame, ui_problems)) = ui {
            problems.extend(ui_problems.iter().cloned());
            self.ui_problems.extend(ui_problems);
            built = Some(frame);
        }
        let problem = if batches.is_empty() && built.is_none() {
            problems.into_iter().next()
        } else {
            let mut paint_error: Option<String> = None;
            let (device, queue) = (&self.device, &self.queue);
            let ui = &mut self.ui;
            let mut over = |encoder: &mut wgpu::CommandEncoder,
                            view: &wgpu::TextureView,
                            format: wgpu::TextureFormat| {
                if let Some(frame) = built.take()
                    && let Err(why) = ui.paint(device, queue, encoder, view, format, frame)
                {
                    paint_error = Some(why);
                }
            };
            let result = sprites::composite_still(
                (&self.device, &self.queue),
                &mut self.sprites,
                (width, height),
                rgba,
                &batches,
                Some(&mut over),
            );
            match (result, paint_error) {
                (Err(e), _) => Some(format!(
                    "The sprites over the picture (the held view's, the map's, the HUD's) were \
                     not drawn: {e}."
                )),
                (Ok(()), Some(why)) => Some(format!("The HUD was not drawn: {why}.")),
                (Ok(()), None) => problems.into_iter().next(),
            }
        };
        self.held_view_problem = problem;
    }

    /// Leaves character `id` out of the picture from the next [`WorldRenderer::sync`] on (a
    /// first-person view's own body, which would fill the view from inside), or none. Its
    /// light still shines. No rebuild.
    pub fn set_hidden_character(&mut self, id: Option<EntityId>) {
        self.hidden = id;
    }

    /// The character the picture leaves out ([`Self::set_hidden_character`]): the one whose
    /// eyes a first-person view looks through.
    pub fn hidden_character(&self) -> Option<EntityId> {
        self.hidden
    }

    /// The surfaces the echoes of commanded sounds found ([`gamecraft_sim::Sim::reveals`], at
    /// the simulation's tick): from the next [`WorldRenderer::sync`] on each is a light where
    /// the sound met it, in the colour the sound named, fading straight out over the time the
    /// sound asked for ([`gamecraft_sim::sound::Reveal::share`]). They are drawn, not metered:
    /// the exposure follows the world's lamps, so an echo brightens the walls and not the
    /// whole picture. A world that is not played hands over nothing.
    pub fn set_reveals(
        &mut self,
        reveals: impl IntoIterator<Item = gamecraft_sim::sound::Reveal>,
        tick: u64,
    ) {
        self.reveals = reveals.into_iter().collect();
        self.reveal_tick = tick;
    }

    /// The lamps the running simulation switched on or off against the document's word, by
    /// entity ([`gamecraft_sim::Sim::lamps_switched`]): a `light` of one of them shines as the
    /// simulation says from the next [`WorldRenderer::sync`] on; a light of no entry as its
    /// component says. An empty map is the document's word everywhere. A world that is not
    /// played hands over nothing. A look handed over ([`WorldRenderer::set_lamp_look`]) stays.
    pub fn set_lamps(&mut self, lamps: &BTreeMap<EntityId, bool>) {
        let mut next: BTreeMap<EntityId, light::Lamp> = BTreeMap::new();
        for (id, on) in lamps {
            let look = self.lamps.get(id).and_then(|l| l.look);
            next.insert(
                *id,
                light::Lamp {
                    on: Some(*on),
                    look,
                },
            );
        }
        // A character whose look was handed over and that the map no longer names keeps the
        // look and goes back to its component's word: the map is the simulation's switched
        // lamps, the look is the host's.
        for (id, lamp) in &self.lamps {
            if let Some(look) = lamp.look
                && !next.contains_key(id)
            {
                next.insert(
                    *id,
                    light::Lamp {
                        on: None,
                        look: Some(look),
                    },
                );
            }
        }
        for (id, lamp) in &next {
            if self.lamps.get(id) != Some(lamp) {
                self.lamps_changed.push(*id);
            }
        }
        self.lamps = next;
    }

    /// Where the character `id` looks while the world plays (a unit vector): the spot it
    /// carries points that way from the next [`WorldRenderer::sync`] on, where a character's
    /// spot otherwise points along its facing, level. The host knows the look (the camera
    /// the picture is taken through); `None` forgets it.
    pub fn set_lamp_look(&mut self, look: Option<(EntityId, [f64; 3])>) {
        let clean = look.filter(|(_, v)| v.iter().all(|c| c.is_finite()));
        if clean != self.lamp_look {
            let ids: Vec<EntityId> = clean
                .iter()
                .chain(self.lamp_look.iter())
                .map(|(id, _)| *id)
                .collect();
            self.lamps_changed.extend(ids);
            if let Some((id, v)) = clean {
                let lamp = self.lamps.entry(id).or_insert(light::Lamp {
                    on: None,
                    look: None,
                });
                lamp.look = Some(v);
            } else if let Some((id, _)) = self.lamp_look
                && let Some(lamp) = self.lamps.get_mut(&id)
                && lamp.on.is_none()
            {
                // Forgotten, and the simulation has no word for it: nothing is kept.
                self.lamps.remove(&id);
            } else if let Some((id, _)) = self.lamp_look
                && let Some(lamp) = self.lamps.get_mut(&id)
            {
                lamp.look = None;
            }
            self.lamp_look = clean;
        }
    }

    /// Names the character the camera follows from the next [`WorldRenderer::sync`] on (a
    /// first-person or third-person view), or none. Its model is drawn at every distance: the
    /// draw distance that culls the other models never takes it away, though its levels change
    /// as those of any model. The scene is built again when the character changes.
    pub fn set_followed_character(&mut self, id: Option<EntityId>) {
        if self.followed != id {
            self.followed = id;
            self.synced = None;
        }
    }

    /// Says how the hidden character holds what it carries this frame: `Some` while the view
    /// is through that character's eyes, and what it carries is then drawn relative to the
    /// eye, turned with the look, at the hip or aimed ([`held`]); `None` (the default, and
    /// for every other view) leaves its attachments where its body would be. Nothing of the
    /// simulation changes: a shot leaves along the look.
    pub fn set_held(&mut self, held: Option<Held>) {
        self.held = held;
    }

    /// Hands the renderer the weapons each character has in its hands while the world plays
    /// (`gamecraft_sim::Carried`, as [`Hands`] and [`held::Switch`]): the characters whose slot
    /// in the hands the simulation moved off the document's `active`, and those whose switch
    /// runs. A character left out is on its document's word. A slot's model is drawn at its
    /// `held_socket` while it is the slot in the hands and at its `stowed_socket` otherwise, so
    /// a switch moves instances and never rebuilds; over a switch the model in the hands is
    /// lowered ([`held::Switch::lowered`]). With a world already synced, what the characters
    /// carry is placed again at once, so the next frame or picture shows it whatever the order
    /// of the calls. Without `weapons` in the world it changes nothing.
    pub fn set_hands(&mut self, hands: BTreeMap<EntityId, Hands>) {
        if self.hands == hands {
            return;
        }
        self.hands = hands;
        if let Some(world) = self.last_world.take() {
            self.move_characters(&world);
            self.placed_for = Some(self.placements_in(&world));
            self.last_world = Some(world);
        }
    }

    /// Says how the simulation has each vehicle's wheels, for the next frame or picture: per
    /// entity, one [`WheelPose`] per wheel of its `vehicle` component, in its order (the
    /// simulation's `vehicle.inspect` gives them). A vehicle left out, or a wheel beyond
    /// what was given for it, shows as the document has it: its spring at its rest length,
    /// straight, unrolled. Nothing is rebuilt: the wheels follow between syncs, as a cable's
    /// ends do ([`Self::place_wheels`]).
    pub fn set_wheels(&mut self, wheels: BTreeMap<EntityId, Vec<WheelPose>>) {
        if self.wheels != wheels {
            self.wheels = wheels;
        }
    }

    /// What was last said of the vehicles' wheels ([`Self::set_wheels`]); empty before a host
    /// said anything.
    pub fn wheel_poses(&self) -> &BTreeMap<EntityId, Vec<WheelPose>> {
        &self.wheels
    }

    /// Says how the simulation has each vehicle's ring mounts, for the next frame or
    /// picture: per entity, one [`MountPose`] per seat of its `vehicle` component that has a
    /// `mount`, in the seats' order (`vehicle.inspect` gives them). A vehicle left out, or a
    /// mount beyond what was given for it, shows as the document has it: the ring at its
    /// rest, the cradle level. Nothing is rebuilt: the mounts follow between syncs, as the
    /// wheels do ([`Self::place_wheels`]).
    pub fn set_mounts(&mut self, mounts: BTreeMap<EntityId, Vec<MountPose>>) {
        if self.mounts != mounts {
            self.mounts = mounts;
        }
    }

    /// What was last said of the vehicles' ring mounts ([`Self::set_mounts`]); empty before a
    /// host said anything.
    pub fn mount_poses(&self) -> &BTreeMap<EntityId, Vec<MountPose>> {
        &self.mounts
    }

    /// The terrain's own height field under the ground handed to [`Self::sync`]: while roads
    /// with a `wall` flatten the ground, their retaining walls stand between that field and
    /// the levelled one, so the host that has both hands the terrain's own over here before
    /// every sync ([`gamecraft_world::Ground::natural`]). Without it no wall is drawn.
    pub fn set_natural_heights(&mut self, natural: Option<&std::sync::Arc<HeightField>>) {
        self.natural = natural.cloned();
    }

    /// Says where the wheels of the run left ruts in soft ground, for the next frame or
    /// picture: the simulation's deformation layer ([`gamecraft_sim::Sim::ruts`]) as it
    /// stands at `tick`, or `None` when nothing plays. The cells are read again only when the
    /// layer moved; then the ruts are made again as one mesh per depth band lying on the
    /// height field, at the next sync ([`crate::ruts`]). A rebuild makes them again too, and
    /// frees the ones before.
    pub fn set_ruts(&mut self, ruts: Option<(&gamecraft_sim::Ruts, u64)>) {
        let Some((ruts, tick)) = ruts else {
            if self.ruts.seen.take().is_some() || !self.ruts.cells.is_empty() {
                self.ruts.cells.clear();
                self.ruts.dirty = true;
            }
            return;
        };
        // The same layer at the same revision; another layer at that number (a game begun
        // again, a save loaded, a simulation put back) is read.
        let same = self.ruts.seen.as_ref().is_some_and(|(origin, revision)| {
            origin.is(ruts.origin()) && *revision == ruts.revision()
        });
        if same {
            return;
        }
        self.ruts.seen = Some((ruts.origin().shared(), ruts.revision()));
        self.ruts.cells = ruts.read(tick).map(|rut| (rut.cell, rut.depth_m)).collect();
        self.ruts.dirty = true;
    }

    /// How many rut cells the items of the last sync draw.
    pub fn rut_cells_drawn(&self) -> usize {
        self.ruts.drawn
    }

    /// How many items draw the ruts: one per depth band that has a cell.
    pub fn rut_items(&self) -> usize {
        self.ruts.items.len()
    }

    /// How many compacted samples of the soil layer the item of the tracks draws
    /// ([`crate::tracks`]).
    pub fn track_samples_drawn(&self) -> usize {
        self.tracks.drawn
    }

    /// How many items draw the tracks: one while a sample of the soil layer is compacted.
    pub fn track_items(&self) -> usize {
        usize::from(self.tracks.item.is_some())
    }

    /// Removes the item of the tracks, its mesh and its material: before a rebuild frees the
    /// scene, and before the tracks are made again.
    fn clear_tracks(&mut self) {
        if let Some((item, mesh, material)) = self.tracks.item.take() {
            self.renderer.remove_item(item);
            self.renderer.remove_mesh(mesh);
            self.renderer.remove_material(material);
        }
        self.tracks.drawn = 0;
    }

    /// Makes the item of the tracks over `field` from the soil layer of `world`, and nothing
    /// else (`crate::tracks`): the samples a wheel compacted, each as a quad lying on the
    /// ground. What stood goes first; without a height field nothing is drawn until a sync
    /// brings one.
    fn place_tracks(
        &mut self,
        world: &World,
        field: Option<&HeightField>,
        problems: &mut Vec<String>,
    ) {
        self.clear_tracks();
        let Some(field) = field else {
            return;
        };
        let empty = gamecraft_world::SoilLayer::default();
        let layer = world.soil.as_ref().unwrap_or(&empty);
        let Some((mesh, drawn)) = crate::tracks::mesh(layer, field) else {
            return;
        };
        self.tracks.drawn = drawn;
        match upload_mesh(&mut self.renderer, &mesh) {
            Ok(id) => {
                let material = self.renderer.add_material(&crate::tracks::material());
                let item = door::add_lod_item(
                    &mut self.renderer,
                    &self.instance_lists,
                    &[(id, material, f32::INFINITY)],
                    &[Mat4::IDENTITY],
                );
                self.tracks.item = Some((item, id, material));
            }
            Err(e) => problems.push(format!(
                "The track the wheels compacted could not be uploaded, so it is not drawn: {e}."
            )),
        }
    }

    /// Removes the items of the ruts, their meshes and their materials: before a rebuild
    /// frees the scene, and before the ruts are made again.
    fn clear_ruts(&mut self) {
        for (item, mesh, material) in self.ruts.items.drain(..) {
            self.renderer.remove_item(item);
            self.renderer.remove_mesh(mesh);
            self.renderer.remove_material(material);
        }
        self.ruts.drawn = 0;
        // To be made again as a field comes: a rebuild frees the scene under them.
        self.ruts.dirty = !self.ruts.cells.is_empty();
    }

    /// Makes the items of the ruts when they are out of date and `field` is a height field
    /// to lay them on; else they stay out of date until a sync brings one.
    fn place_ruts(&mut self, field: Option<&HeightField>, problems: &mut Vec<String>) {
        if !self.ruts.dirty {
            return;
        }
        self.clear_ruts();
        // The water is drawn after the ruts: its tiles are made again, after these.
        self.unsettle_runoff();
        let Some(field) = field else {
            return;
        };
        self.ruts.dirty = false;
        if self.ruts.cells.is_empty() {
            return;
        }
        let meshes = crate::ruts::meshes(self.ruts.cells.iter().copied(), field);
        self.ruts.drawn = meshes.cells;
        for (band, mesh) in meshes.bands.into_iter().enumerate() {
            if mesh.indices.is_empty() {
                continue;
            }
            match upload_mesh(&mut self.renderer, &mesh) {
                Ok(id) => {
                    let material = self.renderer.add_material(&crate::ruts::material(band));
                    let item = door::add_lod_item(
                        &mut self.renderer,
                        &self.instance_lists,
                        &[(id, material, f32::INFINITY)],
                        &[Mat4::IDENTITY],
                    );
                    self.ruts.items.push((item, id, material));
                }
                Err(e) => problems.push(format!(
                    "The ruts of depth band {band} could not be uploaded, so they are not \
                         drawn: {e}."
                )),
            }
        }
    }

    /// The muzzle of the held weapon in the world at the last frame one was placed: where
    /// its flash shows, drawn back and raised as the weapon was ([`held::root_frame`]). It
    /// is `None` again once nothing is held: the muzzle of the frame before is forgotten
    /// before a frame is placed, so no flash of this frame shows
    /// there. `None` until one was placed, or when its muzzle is not known.
    pub fn held_muzzle(&self) -> Option<[f64; 3]> {
        self.held_muzzle
    }

    /// Steps the particles of the effects to `time_s` on the simulation's clock with the runs
    /// the engine lists ([`gamecraft_engine::Session::effect_runs`], or
    /// [`gamecraft_engine::effects::document_effects`] for a document that is not played),
    /// and hands the ones alive to VisionCraft's renderer, which draws them in the next frame
    /// or picture. The same runs at the same clock give the same particles, so a window and an
    /// offscreen picture agree. `wind` is the air's velocity
    /// ([`crate::particles::wind_vector`]). Replaces the last particles; no runs clears them.
    pub fn set_particles(
        &mut self,
        runs: &[gamecraft_engine::effects::EffectRun],
        time_s: f64,
        wind: [f32; 3],
    ) {
        self.particles.set(runs, time_s, wind);
        self.particle_problems = self
            .particles
            .take_notes()
            .into_iter()
            .map(|note| format!("An effect's emitter was changed to be drawn: {note}."))
            .collect();
        self.particles.particles(&mut self.particle_scratch);
        self.renderer.set_particles(&self.particle_scratch);
    }

    /// How many particles are alive after the last [`Self::set_particles`]: a count for tests.
    pub fn particles_alive(&self) -> usize {
        self.particles.count()
    }

    /// Where the particles of the last [`Self::set_particles`] are drawn, for tests.
    pub fn particle_positions(&self) -> Vec<[f32; 3]> {
        self.particle_scratch.iter().map(|p| p.position).collect()
    }

    /// How wide the particles of the last [`Self::set_particles`] are drawn, metres, for
    /// tests: the same particles as [`Self::particle_positions`], in its order.
    pub fn particle_sizes(&self) -> Vec<f32> {
        self.particle_scratch.iter().map(|p| p.size_m).collect()
    }

    /// Hands the renderer what is in flight and what just hit: tracers become thin bright
    /// streaks (overlay lines, hidden behind terrain and shapes, as the reticles' dots are)
    /// and impacts marks on what they hit ([`crate::marks`]); the burst of a hit is a run of
    /// particles ([`Self::set_particles`]). Replaces the last effects; empty ones clear them.
    /// Cheap enough for every frame; no rebuild.
    pub fn set_effects(&mut self, effects: &Effects) {
        self.effects = effects.clone();
    }

    /// The dust of the marks of the last effects: every puff a quad facing the camera (`view`
    /// is the view's matrix: its inverse holds the camera's right and up as its axes), in the
    /// item of its surface and the step of its fade. An unchanged set uploads nothing. The
    /// holes are placed with the view too ([`Self::place_holes`]).
    fn place_dust(&mut self, view: Mat4) {
        let Some(items) = &self.mark_items else {
            return;
        };
        if items.dust.is_empty() {
            return;
        }
        let axes = view.inverse();
        let (right, up) = (
            axes.x_axis.truncate().as_dvec3(),
            axes.y_axis.truncate().as_dvec3(),
        );
        let mut dust: Vec<Vec<Mat4>> = vec![Vec::new(); items.dust.len()];
        if right.is_finite() && up.is_finite() {
            for mark in &self.effects.marks {
                let surface = mark.surface();
                for puff in marks::dust_puffs(mark) {
                    let slot = MarkItems::dust_slot(surface, marks::fade_step(puff.fade));
                    if let (Some(list), Some(m)) =
                        (dust.get_mut(slot), marks::billboard(&puff, right, up))
                    {
                        list.push(m);
                    }
                }
            }
        }
        for ((item, now), new) in items
            .dust
            .iter()
            .zip(self.dust_instances.iter_mut())
            .zip(dust)
        {
            if *now != new {
                give_instances(&self.instance_lists, &mut self.renderer, *item, &new);
                *now = new;
            }
        }
    }

    /// How many holes and puffs of dust the last frame or picture drew ([`crate::marks`]): a
    /// count for pictures' answers and tests. A hole too far to draw is not counted.
    pub fn marks_drawn(&self) -> (usize, usize) {
        (
            self.hole_instances.len(),
            self.dust_instances.iter().map(Vec::len).sum(),
        )
    }

    /// How many scuffs, the marks of rounds that glanced off, the last frame or picture drew
    /// ([`marks::scuff_matrix`]); one too far to draw is not counted.
    pub fn scuffs_drawn(&self) -> usize {
        self.scuff_instances.len()
    }

    /// How many of the marks the last frame or picture drew stay on what they hit and move or
    /// turn with it ([`marks::Mark::follows`]: a character's body, a rigid body, an entity a
    /// command moves); one too far to draw is not counted.
    pub fn followed_drawn(&self) -> usize {
        self.marks_followed
    }

    /// Lifts the holes and the scuffs of the marks of the last effects off their surfaces by
    /// what the depth buffer resolves at the camera's distance ([`decals::lift_m`], as the
    /// decals are). Before every frame and picture.
    fn place_holes(&mut self, eye: DVec3) {
        self.marks_followed = 0;
        let Some(items) = &self.mark_items else {
            return;
        };
        let (mut holes, mut scuffs) = (Vec::new(), Vec::new());
        for mark in &self.effects.marks {
            let at = DVec3::from_array(mark.point);
            let Some(lift) = decals::lift_m((at - eye).length(), decals::largest_coordinate(at))
            else {
                continue;
            };
            let drew = if mark.is_scuff() {
                marks::scuff_matrix(mark, lift).inspect(|m| scuffs.push(*m))
            } else {
                marks::hole_matrix(mark, lift).inspect(|m| holes.push(*m))
            };
            self.marks_followed += usize::from(drew.is_some() && mark.follows);
        }
        if holes != self.hole_instances {
            give_instances(&self.instance_lists, &mut self.renderer, items.hole, &holes);
            self.hole_instances = holes;
        }
        if scuffs != self.scuff_instances {
            give_instances(
                &self.instance_lists,
                &mut self.renderer,
                items.scuff,
                &scuffs,
            );
            self.scuff_instances = scuffs;
        }
    }

    /// Whether live frames ([`WorldRenderer::draw`]) carry a crosshair at the centre: a small
    /// plus with a gap, drawn over everything. Off by default; pictures never carry one.
    pub fn set_crosshair(&mut self, on: bool) {
        self.crosshair = on;
    }

    /// Replaces the session annotations shown in subsequent frames and pictures.
    pub fn set_debug_shapes(
        &mut self,
        shapes: std::sync::Arc<[gamecraft_world::debug_draw::Shape]>,
    ) {
        self.debug_draw.set(shapes);
    }

    /// Draws the tracers of the last effects: those of the view's own projectiles
    /// ([`Effects::own_tracers`]) from the muzzle of the weapon as drawn this frame, coming
    /// onto their true path ([`effects::converge`]), those that left a weapon another
    /// character holds ([`Effects::launches`]) from that one's ([`Self::drawn_muzzle`]) alike,
    /// the rest where the simulation has them. With no weapon drawn there is no drawn muzzle,
    /// and the streak is the true one.
    fn place_tracers(&mut self, time_s: f64, seen: &effects::Seen) {
        let drawn = self.held_muzzle;
        let own = self.effects.own_tracers.iter().map(|o| match drawn {
            Some(muzzle) => effects::converge(o, muzzle),
            None => o.tracer,
        });
        let mut tracers = self.effects.tracers.clone();
        for launch in &self.effects.launches {
            if let Some(tracer) = tracers.get_mut(launch.tracer)
                && let Some(muzzle) = self.drawn_muzzle(launch.shooter, time_s)
            {
                let named = OwnTracer {
                    tracer: *tracer,
                    launch: launch.at,
                };
                *tracer = effects::converge(&named, muzzle);
            }
        }
        self.tracer_lines = tracers
            .into_iter()
            .chain(own)
            .flat_map(|t| {
                let plain = effects::tracer_segments(&t);
                let fire = effects::fire_segments(&t, seen);
                plain
                    .iter()
                    .flat_map(line_pair)
                    .chain(fire.iter().flat_map(fading_pair))
                    .collect::<Vec<_>>()
            })
            .collect();
    }

    /// Uploads changed overlay lines. Debug geometry shares the scene-depth pass with
    /// tracers and reticles, with a second queue for annotations drawn over occluders.
    fn place_overlay_lines(&mut self, view: Mat4, proj: Mat4, size: [u32; 2], sights: &[Segment]) {
        let (tested, top) = self.debug_draw.frame(view, proj, size);
        // The HUD's arcs go with the tested lines: whatever stands between hides them.
        let arcs = self.hud.as_ref().map_or_else(Vec::new, |frame| {
            crate::hud::arc_segments(frame, &self.theme, size[1])
        });
        // The game master's lines in the world go with the tested lines, and its lines over
        // the world with those on top.
        let overlay = self.overlay.clone();
        let on_ground: Vec<_> = overlay
            .iter()
            .flat_map(|f| f.segments(&self.theme, false))
            .collect();
        let over: Vec<_> = overlay
            .iter()
            .flat_map(|f| f.segments(&self.theme, true))
            .collect();
        let tested: Vec<_> = self
            .tracer_lines
            .iter()
            .chain(&self.reticle_lines)
            .copied()
            .chain(arcs.iter().flat_map(line_pair))
            .chain(on_ground.iter().flat_map(line_pair))
            .chain(tested.iter().flat_map(line_pair))
            .collect();
        if tested != self.tested_lines {
            self.renderer.set_overlay_lines(&tested);
            self.tested_lines = tested;
        }
        let top: Vec<_> = top
            .iter()
            .chain(sights)
            .chain(over.iter())
            .flat_map(line_pair)
            .collect();
        if top != self.top_lines {
            self.renderer.set_overlay_lines_on_top(&top);
            self.top_lines = top;
        }
    }

    /// Places the dots of the reticles the scene draws as `camera` sees them, a frame
    /// `height_px` pixels tall at `time_s`: one round point per optic the eye is within the
    /// lens of, where the sight's line meets the lens, so that whatever stands between the eye
    /// and the lens hides it ([`crate::reticle`]). A picture takes them as a frame does; a
    /// world without a reticle costs a frame nothing.
    fn place_reticle_dots(&mut self, view: &CameraView, aspect: f64, height_px: u32, time_s: f64) {
        // A collimated sight models rays through a single eye, so it has no dot in a plan or
        // elevation. Clear any dots left by the preceding perspective view.
        if view.orthographic_height().is_some() {
            self.reticle_lines.clear();
            return;
        }
        let camera = &view.camera;
        let near = view
            .clip_override()
            .unwrap_or_else(|| self.planes(camera))
            .near;
        self.reticle_lines = self
            .reticle_dots(camera, aspect, height_px, near, time_s)
            .iter()
            .flat_map(|dot| {
                let (core, outer) = reticle::drawn_radius_px(dot.radius_px);
                // The core is opaque whenever the sight is on; brightness controls the
                // alpha-blended halo, whose concentric discs approximate a soft falloff.
                [
                    (outer, 0.06),
                    (core + reticle::DOT_GLOW_PX * 0.66, 0.08),
                    (core + reticle::DOT_GLOW_PX * 0.33, 0.12),
                    (core + reticle::DOT_CORE_EDGE_PX, 1.0),
                ]
                .into_iter()
                .flat_map(|(radius, opacity)| {
                    let mut rgba = dot.rgba;
                    rgba[3] = if opacity == 1.0 && rgba[3] > 0 {
                        255
                    } else {
                        (f64::from(rgba[3]) * opacity).round() as u8
                    };
                    line_pair(&Segment {
                        from: dot.point,
                        to: dot.point,
                        rgba,
                        width_px: (2.0 * radius) as f32,
                    })
                })
            })
            .collect();
    }

    /// The dots of the reticles in view from `camera`, on the frames their items draw their
    /// optics with: a static one as its item's instance, a character's where the sync last
    /// moved it (on the frame of its body, at its socket, as the item draws it), each with the
    /// kick of the entity's latest shot as the item takes it ([`Self::pose`]); what the hidden
    /// character holds is taken from the lists [`Self::place_held`] wrote this frame, where
    /// the item draws it (the eye is within the lens when it aims). Only the rows whose asset
    /// declares a reticle are looked at ([`Built::reticles`]).
    pub fn reticle_dots(
        &self,
        camera: &Camera,
        aspect: f64,
        height_px: u32,
        near_m: f64,
        time_s: f64,
    ) -> Vec<reticle::Dot> {
        let Self {
            built,
            models,
            playback,
            last_world,
            hidden,
            held_groups,
            hands,
            ..
        } = self;
        let lens_frame = self.held_lens_frame;
        let held_out = &self.held_out;
        let eye = DVec3::from_array(camera.position);
        let kick_of = |entity: EntityId| -> Mat4 {
            playback
                .recoils()
                .find(|r| r.entity == entity)
                .map_or(Mat4::IDENTITY, |r| {
                    let (pitch, back) = playback::recoil_offset(time_s - r.start_s);
                    Mat4::from_rotation_x(deg_to_rad(pitch) as f32)
                        * Mat4::from_translation(Vec3::new(0.0, 0.0, back as f32))
                })
        };
        let mut out = Vec::new();
        for &row in &built.reticles {
            let Some(item) = built.models.get(row) else {
                continue;
            };
            let Some(Ok(m)) = models.get(&item.asset) else {
                continue;
            };
            if m.reticles.is_empty() {
                continue;
            }
            // The entity of each instance, with the frame its item draws it with and whether
            // that frame already has the kick of a shot. A character's row has no items of
            // its own (its group draws them) and moves its instances without a rebuild: they
            // are taken as the sync takes them, or, for what the hidden character holds, from
            // the lists as they were placed for this frame.
            let frames: Vec<(EntityId, Mat4, bool)> = if item.items.is_empty() {
                let (Some(world), Some((g, group))) = (
                    last_world.as_ref(),
                    built
                        .characters
                        .iter()
                        .enumerate()
                        .find(|(_, g)| g.model == Some(row)),
                ) else {
                    continue;
                };
                let mut frames = Vec::new();
                for (at, &id) in group.ids.iter().enumerate() {
                    let Some(mount) = group.mounts.get(at) else {
                        continue;
                    };
                    // The hidden character's own body is left out; what it holds is where the
                    // list has it (the weapon on the held frame, [`Self::place_held`]); a stowed
                    // slot's weapon is not looked through; an attachment stays where the body
                    // would carry it.
                    if *hidden == Some(id) {
                        if mount.is_own() || world.entity(id).is_some_and(|e| third_only(e, mount))
                        {
                            continue;
                        }
                        if let Some(listed) = group.listed_at(at)
                            && held_groups.contains(&(g, listed))
                        {
                            // Out of the picture ([`crate::scope::left_out`]): no dot of it,
                            // but the optic looked through has its dot where the optic would
                            // be.
                            if held_out.contains(&(g, listed)) {
                                if let Some((lg, la, plain)) = lens_frame
                                    && lg == g
                                    && la == listed
                                {
                                    frames.push((id, plain, true));
                                }
                                continue;
                            }
                            if let Some(&frame) = group.instances.get(listed) {
                                frames.push((id, frame, true));
                            }
                            continue;
                        }
                        if mount.slot().is_some() {
                            continue;
                        }
                    }
                    let Some(e) = world.entity(id) else {
                        continue;
                    };
                    // By the sockets' places at rest, as the list has it: an optic's group is
                    // posed by no skeleton, so on a body that fell it lies with the whole of it.
                    if let Some(frame) = mount_pose(world, e, mount, hands, || {
                        group.instance_of(e, self.bodies.get(&id))
                    }) {
                        frames.push((id, frame, false));
                    }
                }
                frames
            } else {
                item.ids
                    .iter()
                    .enumerate()
                    .filter_map(|(at, &id)| Some((id, *item.instances.get(at)?, false)))
                    .collect()
            };
            for (id, instance, kicked) in frames {
                let frame = if kicked {
                    instance.as_dmat4()
                } else {
                    (instance * kick_of(id)).as_dmat4()
                };
                for r in &m.reticles {
                    out.extend(reticle::dot(
                        r, frame, eye, camera, aspect, height_px, near_m,
                    ));
                }
            }
        }
        out
    }

    /// How many times [`WorldRenderer::sync`] built the scene's geometry: a count of work for
    /// tests and measurements.
    pub fn rebuild_count(&self) -> u64 {
        self.rebuilds
    }

    /// Names the folder where the host keeps the cooked far levels of the open project
    /// ([`far_cache`]): from then on a far level (a cell's at the sync, a block's the first
    /// frame it takes over) is loaded from its file when that matches the level, and merged
    /// and kept otherwise. `None` (the default, and the browser) merges every level and keeps
    /// nothing. The asset files handed over so far are the assets a file is keyed by, and the
    /// counts of [`WorldRenderer::far_level_cache_stats`] start again.
    ///
    /// The plants of the world are kept in the same folder ([`plant_files`]): a file per
    /// recipe and level, read instead of generated at the next open. The counts of
    /// [`WorldRenderer::plant_cache_stats`] start again too.
    pub fn set_far_level_cache(&mut self, files: Option<Box<dyn far_cache::FarLevelFiles>>) {
        self.far_cache.attach(files, &self.asset_files);
        self.plant_files.reset();
    }

    /// Names where the host keeps the world's plants alone, over the folder of the far levels
    /// ([`WorldRenderer::set_far_level_cache`]): the same files, asked for and handed over the
    /// same way. A page keeps its plants in the browser and merges its far levels. The counts
    /// of [`WorldRenderer::plant_cache_stats`] start again.
    pub fn set_plant_files(&mut self, files: Option<Box<dyn far_cache::FarLevelFiles>>) {
        self.plant_host = files;
        self.plant_files.reset();
    }

    /// What became of the cooked far levels since the host named its folder.
    pub fn far_level_cache_stats(&self) -> far_cache::FarCacheStats {
        self.far_cache.stats
    }

    /// Hands over the bytes of an asset file, by its path inside a pack's `assets/` folder
    /// (`models/crate.glb`; a `.gltf`'s buffers under their own paths beside it; the textures
    /// of the pack's store as `textures/<content-hash>.<ext>`, whatever model refers to them;
    /// the images a road's material, a decal or a terrain layer's material names under their
    /// own). A path with `..` in it is resolved first (`models/../textures/x.png` is
    /// `textures/x.png`). A model whose file this replaces, or that refers to it, is read and
    /// uploaded again at the next [`WorldRenderer::sync`], as are a road's surface or a
    /// terrain layer's images that read it. The host reads the files (the CLI
    /// and the window from the open project, the browser by fetching them). A state machine
    /// graph of the open project is handed over the same way, by its path in a pack
    /// (`graphs/<id>.json`, `docs/design/state-machines.md`): a model whose
    /// `asset.extras.gamecraft.locomotion_graph` names it runs its locomotion on it.
    pub fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        let plain = resolve_uri("", path).unwrap_or_else(|_| path.to_string());
        let path = plain.as_str();
        if self.asset_files.get(path) == Some(&bytes) {
            return;
        }
        self.file_needs.add(pipelines::FileNeeds::of(path, &bytes));
        let changed = self.asset_files.insert(path.to_string(), bytes).is_some();
        if let Some(bytes) = self.asset_files.get(path) {
            self.far_cache.file(path, bytes);
        }
        self.assets_revision += 1;
        // A font file of the interface: the fonts are looked at again.
        if self
            .fonts
            .as_ref()
            .is_some_and(|(body, title)| body == path || title.as_deref() == Some(path))
        {
            self.sync_fonts();
        }
        let stale: Vec<String> = self
            .models
            .iter()
            .filter(|(asset, m)| {
                *asset == path
                    || m.as_ref().is_ok_and(|m| m.files.iter().any(|f| f == path))
                    || m.as_ref().is_err_and(|f| f.files.iter().any(|f| f == path))
            })
            .map(|(asset, _)| asset.clone())
            .collect();
        for asset in stale {
            if let Some(Ok(m)) = self.models.remove(&asset) {
                m.free(&mut self.renderer, &mut self.model_textures);
            }
        }
        // A road material that reads this file is made again, and so is every one that
        // could not be made yet (it may have been waiting for this file).
        let stale: Vec<crate::roads::RoadSurface> = self
            .surfaces
            .iter()
            .filter(|(surface, made)| surface.files().any(|f| f == path) || made.is_err())
            .map(|(surface, _)| surface.clone())
            .collect();
        for surface in stale {
            if let Some(Ok(made)) = self.surfaces.remove(&surface) {
                made.free(&mut self.renderer);
            }
        }
        // The images of a terrain layer's material that read this file are made again, and
        // so is every one that could not be made yet (it may have been waiting for this
        // file): the layers are handed to the renderer again at the next build.
        let stale: Vec<LayerImages> = self
            .layer_details
            .iter()
            .filter(|(key, made)| {
                key.0.as_deref() == Some(path) || key.1.as_deref() == Some(path) || made.is_err()
            })
            .map(|(key, _)| key.clone())
            .collect();
        if !stale.is_empty() {
            self.layers_stale = true;
            for key in stale {
                if let Some(Ok(made)) = self.layer_details.remove(&key) {
                    made.free(&mut self.renderer);
                }
            }
        }
        // An image decals show is read again from its own file alone.
        if let Some(Ok(image)) = self.decal_images.remove(path) {
            self.renderer.remove_texture(image.texture);
        }
        // And one a sheet shows.
        if let Some(Ok(image)) = self.sheet_images.remove(path) {
            self.renderer.remove_texture(image.texture);
        }
        // And one a sprite shows (a held view's overlay, card or font).
        self.sprite_textures.forget(path);
        // A surface or a layer's images made ahead from the file's last version are stale
        // when the file changed (a file handed over for the first time stales nothing: a
        // result made without it is not taken, by its content); an image made ahead is known
        // by its bytes, which a new version does not match.
        if changed {
            let now = self.asset_files.get(path).map(Vec::as_slice);
            self.images_ahead.forget(path, now);
            self.variants_ahead.forget(path, now);
        }
        self.ui.forget(path);
        self.forget_map_file(path);
    }

    /// Hands over the variants a host's threads read ahead of the frames
    /// ([`read_dressed_ahead`]): what a character's body and worn items are drawn without.
    /// The build that uploads the variant takes it in the place of its own read, when the
    /// files the renderer holds then are exactly those the read saw; otherwise the build
    /// reads the variant itself, as it always did, and the result that came is let go of.
    /// Nothing is built or uploaded here, and a picture is the same with it and without. The
    /// files themselves are handed over as ever ([`WorldRenderer::provide_asset`]): before
    /// or after, in any order. What waits is counted in the budget
    /// ([`WorldRenderer::decode_budget`]).
    pub fn provide_variants_ahead(&mut self, variants: Vec<crate::variants_ahead::VariantAhead>) {
        for variant in variants {
            self.variants_ahead.provide(variant);
        }
    }

    /// Hands over a model that was read ahead of the frames ([`read_model_ahead`]): the build
    /// that uploads the model takes it in the place of its own read, when the files the
    /// renderer holds then are exactly those the read saw; otherwise the build reads the model
    /// itself. Nothing is built or uploaded here, and a picture is the same with it and
    /// without. The files themselves are handed over as ever
    /// ([`WorldRenderer::provide_asset`]): before or after, in any order. At most
    /// `MAX_MODELS_AHEAD` wait at a time; one more is dropped.
    pub fn provide_model_ahead(&mut self, ahead: ModelAhead) {
        if self.models_ahead.models.len() >= MAX_MODELS_AHEAD
            && !self.models_ahead.models.contains_key(&ahead.path)
        {
            return;
        }
        self.models_ahead.models.insert(ahead.path.clone(), ahead);
    }

    /// Hands over what a host's threads decoded and baked ahead of the frames
    /// ([`images_ahead`]): an image's pixels, a road surface's baked images, a terrain
    /// layer's images. A build takes each in the place of its own work when the files the
    /// renderer holds then are exactly those the making saw; otherwise the build makes the
    /// thing itself, as it always did, and what was made ahead waits for its bound. Nothing
    /// is built or uploaded here, and a picture is the same with it and without. The files
    /// themselves are handed over as ever ([`WorldRenderer::provide_asset`]): before or
    /// after, in any order.
    pub fn provide_decoded_ahead(&mut self, decoded: DecodedAhead) {
        for image in decoded.images {
            self.images_ahead.keep_image(image);
        }
        for surface in decoded.surfaces {
            self.images_ahead.keep_surface(surface);
        }
        for layer in decoded.layers {
            self.images_ahead.keep_layer(layer);
        }
    }

    /// How the builds came by the images they needed, so far: how many were taken from a
    /// result made ahead and how many a build decoded, baked or read itself, how many results
    /// a thread did not make for lack of room, and what waits. A count of work for tests; the
    /// clock is not looked at.
    pub fn image_decodes(&self) -> ImageDecodes {
        self.images_ahead.counts()
    }

    /// The files the builds are done with, by their paths inside `assets/`: models (their
    /// asset), road materials (their files), terrain layers' images, decals' and sheets'
    /// images, whether the upload succeeded or failed (a failure stays until the file
    /// changes, and then the hand-over asks again). A host that asks its threads to decode
    /// ahead again as room comes free leaves these out: their images were decoded on the
    /// spot, and a result for them that came later would be dropped
    /// ([`crate::images_ahead::ImagesAhead::keep_image`]).
    pub fn uploaded_images(&self) -> BTreeSet<String> {
        self.models
            .keys()
            .cloned()
            .chain(
                self.surfaces
                    .keys()
                    .flat_map(|surface| surface.files().map(str::to_string)),
            )
            .chain(
                self.layer_details
                    .keys()
                    .flat_map(|images| images.0.iter().chain(images.1.iter()).cloned()),
            )
            .chain(self.decal_images.keys().cloned())
            .chain(self.sheet_images.keys().cloned())
            .collect()
    }

    /// The budget of all that waits decoded, shared with the threads that decode ahead of
    /// the frames ([`crate::images_ahead::DecodeBudget`]): what a host's reader reserves
    /// from before it decodes.
    pub fn decode_budget(&self) -> SharedBudget {
        std::sync::Arc::clone(self.images_ahead.budget())
    }

    /// Decodes ahead under another budget ([`Self::decode_budget`]): what waited under the
    /// old one is dropped, its room given back. For a host that makes its own budget, as the
    /// window does for a game.
    pub fn set_decode_budget(&mut self, budget: SharedBudget) {
        self.images_ahead = ImagesAhead::over(budget);
        self.variants_ahead = VariantsAhead::over(self.images_ahead.budget().clone());
    }

    /// How the builds came by the models they needed, so far: (the reads taken from a read
    /// made ahead, the reads a build made itself). A count of work: a model is read once for
    /// the room it takes and once for its upload, and once per set of nodes left out.
    pub fn model_reads(&self) -> (u64, u64) {
        (self.models_ahead.taken.get(), self.models_ahead.made.get())
    }

    /// How the builds came by the variants of the models they needed, so far: (the reads
    /// taken from a read made ahead, the reads a build made itself) with nodes left out of
    /// the model: what a character's gear hides of its body, what a layer covers, what a
    /// mount hides. A count of work for tests; the clock is not looked at.
    pub fn variant_reads(&self) -> crate::images_ahead::DecodeCount {
        self.variants_ahead.counts()
    }

    /// How many models were read and uploaded so far: one per asset, however many entities
    /// show it (a count of work for tests).
    pub fn model_uploads(&self) -> u64 {
        self.model_uploads
    }

    /// The vertices and indices the last build reserved room for before it uploaded the
    /// models' meshes, so that no arena of the renderer grows by copy while a world opens
    /// (VisionCraft's `Renderer::reserve_meshes`): the models the world shows that were not on
    /// the GPU yet, with each of their variants that leaves nodes out. `None` when that build
    /// uploaded none: a world without models, or one whose models were all uploaded before (a
    /// count of work for tests).
    pub fn reserved_meshes(&self) -> Option<(u64, u64)> {
        self.reserved_meshes
            .map(|room| (room.vertices, room.indices))
    }

    /// How many textures were uploaded for models so far: one per distinct image and use (the
    /// same image as a base colour and as a normal map is two), however many models show it
    /// (a count of work for tests).
    pub fn texture_uploads(&self) -> u64 {
        self.model_textures.uploads
    }

    /// GPU memory of the textures models use now, with their mip chains: a texture nobody
    /// shows is freed (a count of work for tests and measurements).
    pub fn texture_bytes(&self) -> u64 {
        self.model_textures
            .ids()
            .map(|id| self.renderer.texture_bytes(id))
            .sum()
    }

    /// Sets the live frames' size in pixels (each side 1 to 8192): call it when the window's
    /// surface changes size. Pictures from [`WorldRenderer::render`] keep their own size.
    pub fn resize(&mut self, width: u32, height: u32) {
        let size = (
            width.clamp(1, LIVE_MAX_SIDE),
            height.clamp(1, LIVE_MAX_SIDE),
        );
        if size != self.size {
            self.size = size;
            self.renderer.resize(size.0, size.1);
        }
    }

    /// The live frames' size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The effects of live frames ([`Quality`]); pictures are always drawn at the highest. A
    /// shadow filter set with [`WorldRenderer::set_shadow_filter`] stays over the preset's.
    pub fn set_quality(&mut self, quality: Quality) {
        self.quality = quality;
        self.apply_quality();
    }

    /// How the sun's shadows are filtered in live frames, over the preset's own filter
    /// ([`Quality`]); `None` is the preset's again. Takes effect at once.
    pub fn set_shadow_filter(&mut self, filter: Option<ShadowFilter>) {
        self.shadow_filter = filter;
        self.apply_quality();
    }

    /// What the player's own settings lay over the quality of the live frames from now on
    /// ([`LiveTuning`]); a number out of its range counts as the nearest one in it.
    pub fn set_live_tuning(&mut self, tuning: LiveTuning) {
        self.tuning = tuning;
        self.apply_quality();
    }

    /// The renderer's quality of the live frames: the preset, the shadow filter over it, and
    /// what the player asked for.
    fn live(&self) -> vc::Quality {
        tuned(
            live_quality(self.quality, self.shadow_filter, self.ambient_occlusion),
            &self.tuning,
            self.shadow_filter.is_some(),
        )
    }

    /// How many times as far the player's setting draws the live frames.
    fn draw_distance(&self) -> f32 {
        let times = self.tuning.draw_distance;
        if times.is_finite() {
            times.clamp(0.5, 2.0) as f32
        } else {
            1.0
        }
    }

    /// Hands the renderer its live quality ([`Self::live`]).
    fn apply_quality(&mut self) {
        let quality = self.live();
        self.lod_scale = quality_lod_scale(&quality);
        self.renderer.set_quality(quality);
    }

    /// Records a live frame of the synced scene from `camera` into `target`, stretched to its
    /// size, with the wind's sway at `time_s`; submit `encoder` before the next frame.
    ///
    /// The target is a colour texture view in its texture's own format (a window's surface,
    /// or any single-sampled texture made with `RENDER_ATTACHMENT`); an sRGB format and a
    /// plain one give the same picture. The frame is drawn at the size of
    /// [`WorldRenderer::resize`]. The stars are those of the world's time, and the exposure
    /// follows the light that reaches the eye, adapting as an eye does over the clock since
    /// the frame before (`design/clock.md`). Errors name what is wrong: a bad camera or clock,
    /// a target that cannot be drawn into.
    pub fn draw(
        &mut self,
        camera: &Camera,
        time_s: f64,
        target: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        self.draw_view(&CameraView::from(*camera), time_s, target, encoder)
    }

    /// Draws a live frame with an authored camera pose, projection and clipping range.
    pub fn draw_view(
        &mut self,
        camera_view: &CameraView,
        time_s: f64,
        target: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        let _timer = picture_log::scope("frame", Some(self.size));
        check_frame(camera_view, time_s)?;
        let format = Blit::check_target(&self.device, target)?;
        let pose_clock = Instant::now();
        let (view, proj, eye) = self.step_view(camera_view, time_s)?;
        let pose_ms = elapsed_ms(pose_clock);
        let encode_clock = Instant::now();
        self.renderer.set_camera(view, proj, eye);
        let sights = if self.crosshair {
            effects::crosshair_segments_view(camera_view, self.size.1)
        } else {
            Vec::new()
        };
        self.place_overlay_lines(view, proj, [self.size.0, self.size.1], &sights);
        // Kept as soon as the frame is recorded: the renderer's statistics are overwritten by
        // the next picture, which goes through the same frame path.
        let stats = {
            let output = self.renderer.render(encoder);
            self.blit
                .record(&self.device, encoder, output, target, format);
            self.draw_sprites(encoder, target, format);
            self.renderer.stats()
        };
        self.live_stats = Some(FrameStats {
            instances: u64::from(stats.instances),
            forward_triangles: forward_triangles(&stats),
            triangles: stats.triangles,
        });
        self.timings.pose_ms = pose_ms;
        self.timings.encode_ms = elapsed_ms(encode_clock);
        Ok(())
    }

    /// Runs a live frame of `camera_view` at `time_s` without drawing it: everything
    /// [`Self::draw_view`] does before it draws is done, so the frame drawn after it is the
    /// one that would have followed the frames not drawn. The characters' clips, poses and
    /// what they hold are where a frame would show them ([`Self::character_palette`],
    /// [`Self::locomotion_of_all`]), the eye has adapted to the light over the clock since
    /// the frame before, and the far cells a frame settles over several are as far on. For a
    /// host that plays a world before it looks (a walk of a hundred frames, then a picture)
    /// and for a test that reads the state of the last frame alone: on a software adapter a
    /// frame costs seconds, this costs the scene's work alone. Unlike [`Self::advance`], the
    /// clock of a picture, which leaves the eye's adaptation as it was.
    pub fn advance_view(
        &mut self,
        camera_view: &CameraView,
        time_s: f64,
    ) -> Result<(), RenderError> {
        let _timer = picture_log::scope("advance", Some(self.size));
        let pose_clock = Instant::now();
        let posed = self.step_view(camera_view, time_s).map(|_| ());
        self.timings.pose_ms = elapsed_ms(pose_clock);
        self.timings.encode_ms = 0.0;
        posed
    }

    /// What a live frame does before it draws: poses the scene at `time_s` from
    /// `camera_view` and returns its view, projection and eye for the drawing.
    fn step_view(
        &mut self,
        camera_view: &CameraView,
        time_s: f64,
    ) -> Result<(Mat4, Mat4, Vec3), RenderError> {
        check_frame(camera_view, time_s)?;
        // A renderer that draws live frames brings the water on the ground level a part at
        // a sync (`renderer/water_layer.rs`).
        self.runoff.live = true;
        let camera = &camera_view.camera;
        // The cells round the eye, a frame's budget of them ([`Self::stream_at`]).
        let aspect = f64::from(self.size.0) / f64::from(self.size.1);
        // Where the pose's time goes ([`PoseTimings`]): a clock read between its parts.
        let mut parts = PoseTimings::default();
        let mut clock = Lap::start();
        let mut lap = || clock.take();
        self.stream_at(camera.position, camera_view.look(aspect), false, None);
        parts.stream_ms = lap();
        let cascades = self.live().cascades;
        // The field of the view scales every distance of detail ([`Self::view_field_scale`]),
        // and so does the player's draw distance.
        let field = Self::view_field_scale(camera_view) * self.draw_distance();
        self.renderer.set_view_distance(field);
        let lod_scale = self.lod_scale * field;
        let (view, proj, eye) = self.aim(camera_view, aspect, time_s, lod_scale, cascades);
        parts.aim_ms = lap();
        self.restore_poses();
        // The characters a body has drawn elsewhere than the sync placed them, before what the
        // viewer holds is put in its hands: the lists are made again from the body's sockets
        // ([`Self::move_characters`]), and would undo that placing in the frame they are.
        self.place_fallen();
        parts.restore_ms = lap();
        self.place_held(camera, time_s);
        parts.held_ms = lap();
        let lod_distance = LodDistance::for_projection(proj, eye);
        let bone_frames = self.skin(time_s, lod_distance, lod_scale);
        parts.skin_ms = lap();
        self.pose(time_s);
        // The wheels are placed at the end of it and say their own time.
        parts.wheels_ms = self.pose_timings.wheels_ms;
        parts.clips_ms = (lap() - parts.wheels_ms).max(0.0);
        // Where the weapons are drawn: before the lists have their own frames back.
        let ev = self.adapted.map_or_else(
            || self.exposure_target(DVec3::from_array(camera.position), None),
            |(ev, _)| ev,
        );
        let seen = seen_from(proj, camera.position, self.size.1, ev);
        self.place_tracers(time_s, &seen);
        self.show_flashes(time_s, view, eye);
        self.restore_bone_frames(bone_frames);
        parts.other_ms = lap();
        self.place_far_cells(lod_distance, lod_scale, false);
        parts.far_ms = lap();
        self.place_reticle_dots(camera_view, aspect, self.size.1, time_s);
        self.set_stars();
        self.adapt_exposure(DVec3::from_array(camera.position), time_s);
        parts.other_ms += lap();
        self.pose_timings = parts;
        Ok((view, proj, eye))
    }

    /// The environment of the last sync with whether lamps shone, or the defaults before one.
    fn scene_light(&self) -> (Environment, bool) {
        self.environment
            .clone()
            .unwrap_or_else(|| (Environment::default(), false))
    }

    /// The stars of the world's sky for the renderer ([`light::stars`]): turned with the local
    /// sidereal time of a world whose clock runs, out from civil twilight on; fixed and whole
    /// in a world without a clock, as they were always drawn. Set for every frame and picture,
    /// at the exact time of the world.
    fn set_stars(&mut self) {
        let (env, _) = self.scene_light();
        let stars = light::stars(&env);
        self.renderer
            .set_stars(stars.brightness as f32, stars.rotation.as_quat());
    }

    /// The exposure (EV100) the scene asks for at `eye`, now: the automatic exposure for the
    /// environment of the last sync, the light of the world's lamps at the eye metered too
    /// ([`light::exposure_at`]), and the picture's own `stops` in place of the world's.
    fn exposure_target(&self, eye: DVec3, stops: Option<f64>) -> f64 {
        let (env, lamps) = self.scene_light();
        let at_eye = light::lamp_lux(&self.spots, eye);
        match stops {
            Some(stops) => light::automatic_ev(&env, self.moon.as_ref(), at_eye, lamps) - stops,
            None => light::exposure_at(&env, self.moon.as_ref(), at_eye, lamps),
        }
    }

    /// The exposure (EV100) a picture from `eye` is drawn at: what its scene asks for at once
    /// with `stops` of its own in place of the world's ([`light::exposure_at`]; `None`: the
    /// world's), not the live view's adapted value. For a host or a test that says how dark
    /// the night was.
    pub fn picture_exposure(&self, eye: [f64; 3], stops: Option<f64>) -> f64 {
        self.exposure_target(DVec3::from_array(eye), stops)
    }

    /// The exposure of a live frame: [`Self::exposure_target`] for `eye`, approached from the
    /// frame before over `time_s` of the clock as an eye does ([`light::adapt_exposure`]):
    /// slowly into the dark, fast into the light. A first frame takes its target at once.
    fn adapt_exposure(&mut self, eye: DVec3, time_s: f64) {
        let target = self.exposure_target(eye, None);
        let ev = match self.adapted {
            Some((ev, before)) => light::adapt_exposure(ev, target, time_s - before),
            None => target,
        };
        self.adapted = Some((ev, time_s));
        self.renderer.set_exposure(ev as f32);
    }

    /// Shadows and the clock for a view from `camera`; its matrices and eye. Shadows reach
    /// twice the distance to the point looked at, and the far levels are told again from which
    /// cascade they cast when the splits move ([`shadows::Cascades`]): a frame divides the
    /// far levels' distances by `lod_scale` (the quality's share times the view's field,
    /// [`Self::view_field_scale`]) and draws `cascades` of them. The renderer draws every
    /// cascade again as the distance is set, so each frame shows the cascades as they were
    /// last told.
    fn aim(
        &mut self,
        camera: &CameraView,
        aspect: f64,
        time_s: f64,
        lod_scale: f32,
        cascades: u32,
    ) -> (Mat4, Mat4, Vec3) {
        self.place_decals(DVec3::from_array(camera.camera.position));
        self.place_holes(DVec3::from_array(camera.camera.position));
        self.animate_sprites(time_s);
        let reach = (DVec3::from_array(camera.camera.target)
            - DVec3::from_array(camera.camera.position))
        .length();
        let distance = (reach * SHADOW_SHARE).clamp(SHADOW_MIN_M, SHADOW_MAX_M) as f32;
        let (view, proj, eye) = camera.matrices(aspect, self.planes(&camera.camera));
        let splits = shadows::Cascades::of(proj, distance, cascades, lod_scale);
        if self.cascades != Some(splits) {
            self.set_far_cascades(splits);
            self.cascades = Some(splits);
        }
        self.renderer.set_shadow_distance(distance);
        self.renderer.set_time(time_s);
        (view, proj, eye)
    }

    /// The near and far planes of a view from `camera` ([`Camera::planes_past`]): a view that
    /// leaves a character out is one through its eyes; the scene is the box of the last
    /// build, the endless planes the ground and the sea.
    fn planes(&self, camera: &Camera) -> Planes {
        // Aimed through an aperture sight held as a weld, the near plane goes past the rear
        // sight (`held::sight_near_m`); nothing else moves it.
        let aim = self.held.as_ref().map_or(0.0, |held| held.aim);
        let past = (self.hidden.is_some())
            .then(|| held::sight_near_m(aim, self.carried.as_ref()))
            .filter(|near| *near > held::NEAR_EYE_M);
        camera.planes_past(
            self.scene,
            [self.ground, self.sea_level].into_iter().flatten(),
            self.hidden.is_some(),
            past,
        )
    }

    /// Tells every far item, of the cells and of the horizon's blocks, that it casts only into
    /// the cascades from the first one beyond its take-over distance on.
    fn set_far_cascades(&mut self, cascades: shadows::Cascades) {
        let Built { hlod, horizon, .. } = &self.built;
        let cells = (hlod.values()).map(|cell| (cell.item, cascades.first_for_cell(cell.near_m)));
        let blocks = (horizon.values()).map(|b| (b.item, cascades.first_for(b.near_m)));
        for (item, first) in cells.chain(blocks) {
            if let Some(item) = item {
                self.renderer.set_item_shadow_cascades(item, first);
            }
        }
    }

    /// Gives every far item its instance, or takes it, for a frame from `eye`. An item has
    /// its instance only where its merged meshes take over, by the renderer's rule for a level
    /// ([`culling::level_from`]): the box farther than its take-over distance and no farther
    /// than [`FAR_M`], at `lod_scale` (the share of a live frame times the view's field; the
    /// field alone for a picture). A cell's
    /// merged meshes take over from the cell's own items; where its block is beyond
    /// [`HORIZON_M`] the block's take over from its cells' (a block without a level leaves
    /// theirs until the far plane). Without its instance the renderer draws nothing of the
    /// item, in any pass, so what is near costs no draw. A live frame keeps an item at the side
    /// of its threshold it came from for a metre, as the renderer keeps a level; a settled
    /// frame (`settled`: a picture) decides by the distance alone. A block that takes over
    /// for the first time makes its merged meshes in that frame ([`to_merge`]): every one a
    /// picture needs; in a live frame the first and then as many as one frame's budget of
    /// vertices allows, the others in the frames after, their cells' merged meshes drawing
    /// meanwhile (the same triangles).
    ///
    /// The cell's own items end by this same decision, not by distances of their own: the
    /// renderer is told the cells that took over (`set_stood_in`), so a thing is never drawn by
    /// neither and by both only while the one dissolves into the other. A live frame therefore
    /// keeps the merged meshes while the items that took over again dissolve in.
    fn place_far_cells(&mut self, distance: LodDistance, lod_scale: f32, settled: bool) {
        {
            let Self {
                built: Built { hlod, horizon, .. },
                ..
            } = self;
            for block in horizon.values_mut() {
                place_far_level(
                    block,
                    &[block.near_m as f32, FAR_M as f32],
                    distance,
                    lod_scale,
                    settled,
                );
            }
            for cell in hlod.values_mut() {
                place_far_level(
                    cell,
                    &[cell.near_m as f32, FAR_M as f32],
                    distance,
                    lod_scale,
                    settled,
                );
            }
        }
        for cell in to_merge(&self.built.horizon, settled) {
            self.merge_block(cell);
        }
        let Self {
            renderer,
            built: Built { hlod, horizon, .. },
            ..
        } = self;
        renderer.set_stood_in(
            hlod.values()
                .filter(|cell| cell.stands_in())
                .map(|cell| block_of(cell.key.0)),
        );
        let mut lists = Lists {
            count: &self.instance_lists,
            renderer,
        };
        for block in horizon.values_mut() {
            // One that waits for its meshes yet shows nothing: its cells' draw on.
            let shown = block.level == Some(1) && block.pending.is_none();
            set_far_shown(&mut lists, block, shown);
        }
        for cell in hlod.values_mut() {
            let taken_over = horizon
                .get(&cell.key.0.block())
                .is_some_and(|block| block.shown);
            let shown = cell.leaving > 0 || cell.level == Some(1) && !taken_over;
            set_far_shown(&mut lists, cell, shown);
        }
    }

    /// Moves the shapes the simulation moves to where they stand now ([`rolls`]): the list of
    /// each item that holds one is made again, in its order, and nothing else of it changes.
    /// A list that did not change is not given again. As a character's body follows it
    /// between syncs ([`Self::move_characters`]), so a vehicle's, a crate's or a part on a
    /// joint's follows the body it is: the scene is not built for where they stand. The heap
    /// of a load such a body carries goes with it.
    fn move_shapes(&mut self, world: &World) {
        if self.built.shapes.iter().all(|group| group.ids.is_empty()) {
            return;
        }
        // Who the simulation moves is looked up once a build, not once a sync
        // ([`move_models::Followers`]).
        self.index_followers(world);
        let Self {
            renderer,
            built,
            instance_lists,
            ..
        } = self;
        let Some(moved) = built.followers.as_ref().map(move_models::Followers::moved) else {
            return;
        };
        if moved.is_empty() {
            return;
        }
        for group in &mut built.shapes {
            let ShapeGroup {
                item,
                ids,
                instances,
            } = group;
            // The group's list as it is now: made only when one of its bodies moved.
            let mut placed: Option<Vec<Mat4>> = None;
            for (at, id) in ids.iter().enumerate() {
                if !moved.contains(id) {
                    continue;
                }
                let Some(e) = world.entity(*id) else { continue };
                let Some(shape) = e.visible_shape() else {
                    continue;
                };
                let now = placement_of(e, shape_size(e, shape));
                if instances.get(at).is_some_and(|before| *before != now)
                    && let Some(at) = placed.get_or_insert_with(|| instances.clone()).get_mut(at)
                {
                    *at = now;
                }
            }
            // Each that moved where it is in the list, or the list whole when one left its
            // ground cell ([`move_models::place_list`]).
            if let Some(placed) = placed {
                move_models::place_list(instance_lists, renderer, *item, instances, &placed);
            }
        }
        for heap in &mut built.loads {
            if !moved.contains(&heap.carrier) {
                continue;
            }
            let Some(e) = world.entity(heap.carrier) else {
                continue;
            };
            let now = placement_of(e, [1.0; 3]);
            if heap.at != now {
                let mut held = vec![heap.at];
                move_models::place_list(instance_lists, renderer, heap.item, &mut held, &[now]);
                heap.at = now;
            }
        }
    }

    /// Places the characters again from the bodies the host handed over for this picture
    /// ([`Self::set_bodies`]) when one of them is drawn otherwise than the document alone
    /// places it: a fallen body in the box of its fall ([`collapse_pose`]), and that box comes
    /// with the motion, after the sync that places the instances; a body down in its seat
    /// upright there. Without this a host that hands the bodies over after the sync, as the
    /// window does every frame, would draw the body in the frame of the sync and the palette of
    /// the motion: two frames. Only those bodies count ([`Self::placements_in`]): while every
    /// body is on its feet, up in its seat, or where the document has it, the lists stand as
    /// the sync made them, whatever else the bodies say. Until 2026-12-29 every body was
    /// counted, so the first picture after a sync made every list again and moved what the
    /// frame had just put in the viewer's hands back onto the body's socket
    /// ([`Self::place_held`], which runs after this for that reason too): a still showed no
    /// weapon at all.
    fn place_fallen(&mut self) {
        let Some(world) = self.last_world.take() else {
            return;
        };
        let now = self.placements_in(&world);
        if self.placed_for.as_ref() == Some(&now) {
            self.last_world = Some(world);
            return;
        }
        self.move_characters(&world);
        self.last_world = Some(world);
        self.placed_for = Some(now);
    }

    /// The bodies of [`Self::bodies`] that `world` shows down and that are drawn otherwise
    /// than the document alone places them, each with the place it is drawn in
    /// ([`PlacedFor`]): the rule of [`fall_of`] the other way round. A body that is not down
    /// is where the document has it whatever record it carries (a fall is drawn for a body that
    /// is down); one that is down without a record lies on its side
    /// where it went down, as the document alone draws it.
    fn placements_in(&self, world: &World) -> BTreeMap<EntityId, PlacedFor> {
        self.bodies
            .iter()
            .filter_map(|(id, body)| {
                let e = world.entity(*id)?;
                if !e.is_down() {
                    return None;
                }
                if body.seat.is_seated() {
                    return Some((*id, PlacedFor::Seat));
                }
                body.fall.map(|fall| (*id, PlacedFor::Fall(fall)))
            })
            .collect()
    }

    /// Moves every character item's instances to where its characters are now: the list
    /// each group draws is made again ([`CharacterGroup::placed_in`]), with the hidden
    /// character's own body left out, and every entry is told where the list has it
    /// ([`CharacterGroup::listed_at`]): a play, a kick and [`Self::place_held`] find an
    /// instance through that, never through its place among the ids.
    fn move_characters(&mut self, world: &World) {
        // What the hidden character carries (the slot the picture holds, over a switch), and
        // where each model shown on its weapon sits relative to the weapon's own frame: what
        // [`Self::place_held`] needs of the world between syncs.
        let hidden = self.hidden;
        // The joints the viewer's first person hides of its own body, by name: the head and
        // the neck of a body skinned on the canonical skeleton (none for any other body,
        // which is left out as a whole). A rigid item worn on a socket under one of them is
        // left out of the viewer's picture with the joint.
        // Lying from `LYING_HIDDEN_FROM`, the upper body is hidden with them
        // (`Skeleton::lying_hidden`).
        let lying = hidden
            .and_then(|id| self.lying_hidden.get(&id))
            .copied()
            .unwrap_or(false);
        let hidden_joints: Vec<String> = hidden
            .and_then(|id| world.entity(id))
            .and_then(|e| e.model())
            .and_then(|m| self.models.get(&m.asset))
            .and_then(|m| m.as_ref().ok())
            .and_then(|m| m.rig.as_ref())
            .map(|rig| {
                let joints = if lying {
                    rig.skeleton.lying_hidden()
                } else {
                    rig.skeleton.head_and_neck()
                };
                joints
                    .into_iter()
                    .filter_map(|j| rig.skeleton.joints.get(j).map(|j| j.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let carried = hidden
            .and_then(|id| world.entity(id))
            .and_then(|e| held::carried_in(world, e, Some(hands_of(&self.hands, e).held())));
        let weapon = carried.as_ref().map(|c| c.weapon.clone());
        self.held_frames = hidden
            .and_then(|id| world.entity(id))
            .and_then(|e| e.model().map(|m| (e, m)))
            .and_then(|(e, model)| match weapon.as_ref()? {
                // The model of a slot: on its own frame, and what is mounted on it below
                // that frame ([`slot_below`]).
                Mount::Slot(index, path) => {
                    if !path.is_empty() {
                        return None;
                    }
                    let slot = e.weapons().and_then(|w| w.slots.get(*index))?;
                    let mounts = &slot.attachments;
                    let mut frames = vec![(weapon.clone()?, DMat4::IDENTITY)];
                    for shown in gamecraft_world::attachments::shown_in(mounts) {
                        let below = slot_below(world, e, *index, &shown.path)?;
                        frames.push((Mount::Slot(*index, shown.path), below));
                    }
                    Some(frames)
                }
                // Worn gear is never what the hands hold.
                Mount::Worn(_) => None,
                // A mounted weapon: from its own frame on, the body's socket is left out, as
                // the eye takes its place; all that is mounted on the character goes with it.
                Mount::Attached(root_path) => {
                    let root = attachments::relative(world, e, model, root_path)?;
                    Some(
                        gamecraft_world::attachments::shown(model)
                            .into_iter()
                            .map(|s| s.path)
                            .filter_map(|path| {
                                attachments::relative(world, e, model, &path)
                                    .map(|f| (Mount::Attached(path), root.inverse() * f))
                            })
                            .collect(),
                    )
                }
                Mount::Own => None,
            })
            .unwrap_or_default();
        self.carried = carried;
        let Built {
            characters, models, ..
        } = &mut self.built;
        // What is at rest again where it is now, of every group: it leaves the list of what
        // a play moved (and a frame puts back) in one pass over it after the groups.
        let mut at_rest = move_models::AtRest::default();
        for group in characters {
            self.fallen_placed.set(self.fallen_placed.get() + 1);
            let (mut instances, left_out) =
                group.placed_in(world, hidden, &self.hands, &hidden_joints, &self.bodies);
            // Every instance affine to the bit ([`door`]): a fit's last row is rounding, and
            // the renderer refuses one that is not exact.
            door::instances_in_place(&mut instances);
            // The list is the one the items hold but for instances that moved within their
            // ground cells: each is written where every item has it, and no list is given
            // (`renderer/move_models.rs`; `docs/decisions.md`, 2026-12-24).
            if left_out == group.left_out
                && instances != group.instances
                && let Some(places) = group.places_of_moved(&instances)
            {
                for (item, index, now) in places {
                    door::set_instance(
                        &mut self.renderer,
                        &self.instance_lists,
                        item,
                        index as usize,
                        now,
                    );
                    self.instance_lists.writes.fetch_add(1, Ordering::Relaxed);
                    at_rest.place(item, index);
                }
                if let Some(row) = group.model.and_then(|i| models.get_mut(i)) {
                    row.instances.clone_from(&instances);
                }
                group.instances = instances;
            } else if instances != group.instances || left_out != group.left_out {
                // Every item of the row at rest again, each instance where the list has it
                // now; what a play moved is put back from there.
                let order = vc::Renderer::instance_order(&instances);
                // The same instances, one of them in another ground cell: the list as a
                // move, which keeps the other lists' bounds and the shadow caches. A list
                // that already waits as a change of the scene stays one.
                let as_move = left_out == group.left_out
                    && (!group.resend || group.as_move)
                    && move_models::only_moved(&group.instances, &instances);
                for item in &group.items {
                    // A skinned item's instances go with their palettes, when the frame poses
                    // it ([`WorldRenderer::skin`]).
                    if item.skin.is_none() {
                        move_models::give_list(
                            &self.instance_lists,
                            &mut self.renderer,
                            item.item,
                            &instances,
                            as_move,
                        );
                    }
                    at_rest.item(item.item);
                }
                group.resend = true;
                group.as_move = as_move;
                for item in &mut group.items {
                    item.order.clone_from(&order);
                }
                if let Some(row) = group.model.and_then(|i| models.get_mut(i)) {
                    // The row counts the group: the entity of each instance, as the list has them.
                    row.ids = group
                        .ids
                        .iter()
                        .enumerate()
                        .filter(|(at, _)| !left_out.contains(at))
                        .map(|(_, id)| *id)
                        .collect();
                    row.instances.clone_from(&instances);
                }
                group.instances = instances;
            }
            group.left_out = left_out;
        }
        at_rest.leave(&mut self.posed, &self.instance_lists);
    }

    /// How many items the last build made skinned ([`vc::Renderer::add_skinned_item`]): one
    /// per skinned prim a character's model draws (a count for tests).
    pub fn skinned_items(&self) -> usize {
        self.built
            .characters
            .iter()
            .flat_map(|g| g.items.iter())
            .filter(|item| item.skin.is_some())
            .count()
    }

    /// What the simulation has of the characters' bodies for the frames and pictures to come
    /// ([`BodyMotion`]): the posture each is in and how it moves, by entity. A character the
    /// map leaves out stands tall and still. Hand it over before every frame with what
    /// changed; nothing of it is kept in a document or hashed, and a world whose models are
    /// not skinned on the canonical skeleton draws the same with any of it.
    pub fn set_bodies(&mut self, bodies: BTreeMap<EntityId, BodyMotion>) {
        self.bodies = bodies;
    }

    /// How each character moved, tick by tick, up to the clock `at_s` seconds, for a host that
    /// takes pictures without frames between them ([`gamecraft_engine::Session::gaits`],
    /// `docs/design/animation.md`, *The gait follows the tick*): what eases of a body (where
    /// it is in its stride, how far its weapon is raised, how it lies in the water) and how
    /// fast it turns then follow from those ticks, and not from which pictures were taken
    /// before. A picture later than `at_s` runs on from there, by a quarter of a second at the
    /// most. `None`, as at first: a window, whose frames are the history.
    pub fn set_gaits(
        &mut self,
        gaits: Option<(f64, BTreeMap<EntityId, gamecraft_engine::GaitTrack>)>,
    ) {
        self.gaits = gaits;
        self.eased.clear();
    }

    /// The ground under the characters' feet for the frames and pictures to come
    /// ([`FootGround`]), by entity: for each leg of the skeleton's roles, the height of the
    /// ground over the entity's position and its normal in world axes, as the host finds it
    /// under where each foot stood in the picture before ([`Self::character_feet`]) with the
    /// engine's queries (`query.ground_height`, a ray down through the terrain and the
    /// solids); `None` where it found none. From the next frame on, a character that stands
    /// on the ground has each foot moved onto that ground by the two-bone solver, its foot
    /// turned to the normal and its pelvis lowered as far as the lowest foot asks
    /// (`docs/design/animation.md`, *Feet on uneven ground*); what was done is in the
    /// pose's report. A character the map leaves out, a prone or an airborne one keeps its
    /// clip as it is. The renderer never queries the simulation itself. Replaces what was
    /// set; nothing is set at first, and nothing of it is kept in a document or hashed.
    pub fn set_feet_ground(&mut self, feet: BTreeMap<EntityId, FootGround>) {
        self.feet_ground = feet;
    }

    /// The ground under the support elbow of a character that lies, for the frames and
    /// pictures to come ([`ElbowGround`]), by entity: for where the elbow stood in the picture
    /// before ([`Self::support_elbow`]) the height of the ground and its normal, as the host
    /// finds them with the engine's queries ([`foot_ik::under_elbow`], as [`Self::set_feet_ground`]
    /// finds the feet's). One ground for a lying first person viewer, a frame; from the next
    /// frame on the character's elbows bend towards it and rest on it where the circle of
    /// their bend reaches it, never through it (`docs/design/held-weapon.md`, *Prone in the
    /// first person*). A character the map leaves out or that stands is not asked for. The
    /// renderer never queries the simulation itself. Replaces what was set; nothing is set at
    /// first, and nothing of it is kept in a document or hashed.
    pub fn set_elbow_ground(&mut self, ground: BTreeMap<EntityId, ElbowGround>) {
        self.elbow_ground = ground;
    }

    /// Where the support elbow (the joint of the left forearm) of the character `entity` stood
    /// in the last frame or picture, in world axes, as the body was drawn: for the host to
    /// find the ground under it ([`Self::set_elbow_ground`]). `Some` only for the character
    /// the view is through that lies (its pelvis off vertical) and holds a weapon; `None`
    /// before the first frame or picture and for every other.
    pub fn support_elbow(&self, entity: EntityId) -> Option<Vec3> {
        self.elbows.get(&entity).copied()
    }

    /// Where the support wrist (the joint of the left hand) of the character `entity` stood in
    /// the last frame or picture, as the body was drawn: with [`Self::support_elbow`] for a
    /// host or a test that measures the arm as a player sees it. `Some` as the elbow's is.
    pub fn support_wrist(&self, entity: EntityId) -> Option<Vec3> {
        self.wrists.get(&entity).copied()
    }

    /// The parts each launcher's model holds at a state, by entity
    /// (`docs/design/clips.md`, *Held parts*): from the next frame on, a part is drawn at
    /// the last pose of its state's clip, over what a play or a kick put. Replaces what was
    /// set; nothing is set at first.
    pub fn set_held_parts(&mut self, parts: BTreeMap<EntityId, Vec<parts::HeldPart>>) {
        self.held_parts = parts;
    }

    /// The loose parts in the world, in the order the simulation lists them: from the next
    /// frame on, each is drawn with its node's mesh where its body lies. At most
    /// [`parts::LOOSE_DRAWN_MAX`] are drawn. Replaces what was set; nothing is set at first.
    pub fn set_loose_parts(&mut self, parts: Vec<parts::LoosePart>) {
        self.loose = parts;
    }

    /// The nodes of each launcher's model that are out in the world, by entity and base
    /// name (the case while a case of it is loose, the magazine until the new one is in):
    /// from the next frame on, that entity's instance of the node draws nothing. Replaces
    /// what was set; nothing is set at first.
    pub fn set_out_nodes(&mut self, out: BTreeMap<EntityId, Vec<String>>) {
        self.out = out;
    }

    /// The reloads under way, by entity (`docs/design/held-weapon.md`, *A visible reload*):
    /// from the next frame on, each character's weapon is tilted and its support hand plays
    /// the reload over the reload's own time; a weapon whose file has a clip for it plays
    /// that clip, fitted to the time, and one without has its magazine and charging handle
    /// moved by hand ([`crate::reload`]). From what the simulation says
    /// (`gamecraft_sim::Sim::reload_of`); nothing of it is kept in a document or hashed.
    /// Replaces what was set; nothing is set at first.
    pub fn set_reloads(&mut self, reloads: BTreeMap<EntityId, ReloadPose>) {
        self.reloads = reloads;
    }

    /// The clip each character plays by name (`anim.play`; `docs/design/animation.md`,
    /// *Playing a clip by name*), by entity: from the next frame on, each is drawn with its
    /// clip sampled at the play's time, over the locomotion's pose on the joints of the
    /// play's layer, by the play's weight ([`plays::overlay`]). From what the simulation says
    /// (`gamecraft_sim::Sim::clips_playing`); the renderer never queries it itself. A clip
    /// the character's model does not hold is said with the frame's problems. Replaces what
    /// was set; nothing is set at first, and nothing of it is kept in a document or hashed.
    pub fn set_plays(&mut self, plays: BTreeMap<EntityId, plays::ClipPlay>) {
        self.plays = plays;
    }

    /// How far each character's weapon is down, by entity
    /// (`docs/design/held-weapon.md`, *Lowered on a toggle* and *The run pose*): from the next
    /// frame on, a character whose weapon is lowered on a toggle holds it low against its
    /// chest with the muzzle down, and one whose weapon is down by a run holds it low and
    /// across; both off the sights whatever the aim says, each by its amount (0 up to 1
    /// down, met over the weapon's raise time as it comes up). From what the simulation says
    /// (`gamecraft_sim::Sim::weapon_down`); the amounts are the host's, nothing is kept.
    /// Replaces what was set; nothing is set at first.
    pub fn set_down(&mut self, downs: BTreeMap<EntityId, hold::Down>) {
        self.downs = downs;
    }

    /// What was set for `id`'s weapon ([`Self::set_down`]): the amounts drawn, `None` while
    /// nothing was set for it.
    pub fn down_of(&self, id: EntityId) -> Option<hold::Down> {
        self.downs.get(&id).copied()
    }

    /// What the last frame or picture moved of the weapons' nodes for a reload played by
    /// hand (a file without a clip for it): the magazine's and the charging handle's offsets
    /// from their rest, in the weapon's own axes, by entity and node (by base name). Empty
    /// while nothing reloads, and for a weapon whose clip plays it.
    pub fn reload_offsets(&self) -> &BTreeMap<(EntityId, String), Vec3> {
        &self.reload_offsets
    }

    /// How many items draw loose parts now (a count for tests).
    pub fn loose_items(&self) -> usize {
        self.loose_items.len()
    }

    /// The instances each item that draws loose parts has (a count for tests), in the
    /// items' order.
    pub fn loose_instances(&self) -> Vec<usize> {
        self.loose_items.iter().map(|i| i.instances.len()).collect()
    }

    /// The frame of the weapon the hidden character holds as the last frame or picture drew
    /// it: world space from the weapon's own axes, on the held frame ([`held::root_frame`]:
    /// turned with the look, at the hip or aimed, the bob and the lag of the motion) with the
    /// kick of its latest shot. `None` when nothing is held, and until one was drawn.
    pub fn held_frame(&self) -> Option<DMat4> {
        self.held_frame
    }

    /// The loose parts as the last frame or picture drew them, in the order they were set
    /// ([`Self::set_loose_parts`], at most [`parts::LOOSE_DRAWN_MAX`]): where each was drawn
    /// and how much of the handover from the drawn weapon's port is still in its pose
    /// ([`parts::handover`]). A part the hidden character threw, in a view through its eyes
    /// with a weapon held, is drawn out of that weapon's port at the shot and hands over to
    /// the simulated pose over [`parts::HANDOVER_S`]; every other part is where the simulation
    /// has it. Empty before the first frame.
    pub fn drawn_loose_parts(&self) -> &[parts::DrawnPart] {
        &self.drawn
    }

    /// What the last frame or picture did for the character `entity`, when it held a weapon in
    /// its right hand ([`hold`]): the weapon pose's report and where the weapon was drawn.
    pub fn hold_of(&self, entity: EntityId) -> Option<&HeldPose> {
        self.holds.get(&entity)
    }

    /// The frame the last frame or picture drew the rigid item `index` of `entity`'s `wears`
    /// at (its origin is its mount socket's point on the posed body); `None` for a skinned
    /// item, one that is not worn or not drawn.
    pub fn worn_frame_of(&self, entity: EntityId, index: usize) -> Option<Mat4> {
        self.gear.get(&(entity, index)).copied()
    }

    /// The frame the last frame or picture put the socket `socket` of the character `entity`'s
    /// model at, world space from the socket's own axes: where a mount on it is drawn. For a
    /// socket under a joint of a body skinned on the canonical skeleton, the joint's, moved by
    /// the animation (the stance, the clip playing, the lean and the look) and by the weapon
    /// pose (the right hand is on the grip of what it holds), with the socket's own place in
    /// the model, as [`gamecraft_world::attachments::socket_place`] has it at rest; for a
    /// socket under no joint, and for a model that is not posed, the entity's frame. `None`
    /// before the first frame or for a socket the model does not have.
    pub fn socket_frame_of(&self, entity: EntityId, socket: &str) -> Option<Mat4> {
        self.socket_frames
            .get(&(entity, socket.to_owned()))
            .copied()
    }

    /// The fall of the character `entity`, as its motion hands it over
    /// ([`BodyMotion::fall`]): `None` for one that is up, and for one whose `character` has
    /// no `collapse`. What the character and everything on it is drawn in.
    pub fn character_fall(&self, entity: EntityId) -> Option<collapse_pose::Fall> {
        self.bodies.get(&entity)?.fall
    }

    /// The joint palette the last frame or picture gave the body of the character `entity`,
    /// in the order of its skeleton's joints ([`rig::CharacterRig`]): what the renderer handed
    /// VisionCraft. `None` when its model is not posed, or before the first frame.
    pub fn character_palette(&self, entity: EntityId) -> Option<&[Mat4]> {
        self.built.characters.iter().find_map(|g| g.last_of(entity))
    }

    /// The instance each item of the character `entity` was drawn with in the last frame or
    /// picture: one per item of its groups, as `(skinned, the instance)`. A body skinned on
    /// the canonical skeleton and a garment on that skeleton stand in the wearer's frame
    /// ([`posed_instance`], the list of its group); a rigid item on a joint's socket stands
    /// where the last posing put it, the very matrix [`Self::skin`] gave the item (a weapon in
    /// the right hand by its grip); anything else, and what the viewer holds in the first
    /// person ([`Self::place_held`]), where the list has it. An item the list leaves out, a
    /// helmet the viewer does not see on itself, is said at its socket
    /// ([`Self::socket_frame_of`]). `None` before the first frame or for a character that draws
    /// nothing.
    pub fn character_item_instances(&self, entity: EntityId) -> Option<Vec<(bool, Mat4)>> {
        let world = self.last_world.as_ref();
        let mut out = Vec::new();
        for (gi, g) in self.built.characters.iter().enumerate() {
            // A group has a character once per mount of its model: two rifles of one asset, in
            // the hands and on the back, are two entries.
            for (at, (_, mount)) in g
                .ids
                .iter()
                .zip(&g.mounts)
                .enumerate()
                .filter(|(_, (id, _))| **id == entity)
            {
                let listed = g.listed_at(at);
                let placed = listed.and_then(|listed| g.instances.get(listed));
                let on_joint = listed.and_then(|listed| self.bone_drawn.get(&(gi, listed)));
                let at_socket = || {
                    let w = world.filter(|_| listed.is_none())?;
                    let (socket, _) = mount_socket(w, w.entity(entity)?, mount, &self.hands)?;
                    self.socket_frames.get(&(entity, socket))
                };
                for item in &g.items {
                    let skinned = item.skin.is_some();
                    let instance = if skinned {
                        placed
                    } else {
                        on_joint.or(placed).or_else(at_socket)
                    };
                    if let Some(instance) = instance {
                        out.push((skinned, *instance));
                    }
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// The joint palette the last frame or picture gave a item worn by the character `entity`
    /// whose model is `asset` (a garment skinned on the wearer's skeleton: the same palette as
    /// the body's, bone for bone), in the order of the wearer's skeleton's joints. `None` when
    /// the character wears no such item, or before the first frame.
    pub fn character_palette_of(&self, entity: EntityId, asset: &str) -> Option<&[Mat4]> {
        self.built.characters.iter().find_map(|g| {
            let row = g.model.and_then(|i| self.built.models.get(i))?;
            (row.asset == asset).then(|| g.last_of(entity)).flatten()
        })
    }

    /// Where the joints of the character `entity` stood in the world in the last frame or
    /// picture: each joint's matrix (the fit and the instance the body was drawn with
    /// included, as [`Self::character_feet`] reads the feet), in the order of its skeleton's
    /// joints. Unlike [`Self::character_palette`] it is the world, not the instance's frame,
    /// and unlike [`Self::character_feet`] it answers for a body that is down too (one that
    /// lies, has fallen, or slumps in its seat). `None` when its model is not posed, or
    /// before the first frame.
    pub fn character_joints_in_world(&self, entity: EntityId) -> Option<Vec<Mat4>> {
        let group = self
            .built
            .characters
            .iter()
            .find(|g| g.ids.contains(&entity))?;
        let at = group.ids.iter().position(|&id| id == entity)?;
        let (fit, globals) = group.posed.get(at)?.as_ref()?;
        let e = self.last_world.as_ref()?.entity(entity)?;
        let own = posed_instance(e, group.body, self.bodies.get(&entity));
        Some(globals.iter().map(|g| own * *fit * *g).collect())
    }

    /// Poses the characters for a picture at `request`'s time without drawing anything
    /// (native only): the bodies are skinned as [`Self::render`] skins them before it draws,
    /// so that a host can ask where their feet stood ([`Self::character_feet`]) and find the
    /// ground under them ([`Self::set_feet_ground`]) before the picture is drawn. A picture
    /// requested afterwards at the same `time_s` poses them as this did, no time passing
    /// between the two, and puts the feet on that ground. Nothing of the scene changes: call
    /// it after [`Self::sync`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pose_picture(
        &mut self,
        request: &PictureRequest,
        camera: &CameraView,
    ) -> Result<(), RenderError> {
        let _timer = picture_log::scope("pose", Some((request.width, request.height)));
        request.validate_options()?;
        camera.validate()?;
        let aspect = f64::from(request.width) / f64::from(request.height);
        let field = Self::view_field_scale(camera);
        let (_, proj, eye) = self.aim(
            camera,
            aspect,
            request.time_s,
            field,
            vc::Quality::HIGH.cascades,
        );
        let lod_distance = LodDistance::for_projection(proj, eye);
        // The held weapon is not placed here ([`Self::place_held`]), so the sight of the frame
        // or picture before is nobody's: the viewer's body is posed as it is, not left out of
        // a magnified picture that is not being drawn.
        self.scope = None;
        self.place_fallen();
        let bone_frames = self.skin(request.time_s, lod_distance, field);
        self.restore_bone_frames(bone_frames);
        Ok(())
    }

    /// The entities the scene draws as characters, in id order, each once: those
    /// [`Self::character_feet`] may know the feet of. For a host that asks for each one's
    /// feet without walking over the world.
    pub fn drawn_characters(&self) -> Vec<EntityId> {
        let mut ids: Vec<EntityId> = self
            .built
            .characters
            .iter()
            .flat_map(|group| group.ids.iter().copied())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Where the feet of the character `entity` stood in the last frame or picture, in world
    /// axes: the ankle of each leg in the order of its skeleton's roles
    /// ([`pose::Roles::legs`], a canonical body's left first), as the body was drawn. For
    /// the host to find the ground under them ([`Self::set_feet_ground`]). `None` before the
    /// first frame or picture, for a character whose model is not posed, or one that lies
    /// down (its feet are wherever it fell).
    pub fn character_feet(&self, entity: EntityId) -> Option<Vec<Vec3>> {
        let group = self
            .built
            .characters
            .iter()
            .find(|g| g.ids.contains(&entity))?;
        let at = group.ids.iter().position(|&id| id == entity)?;
        let (fit, globals) = group.posed.get(at)?.as_ref()?;
        let rig = group
            .model
            .and_then(|i| self.built.models.get(i))
            .and_then(|r| self.models.get(&r.asset))
            .and_then(|m| m.as_ref().ok())
            .and_then(|m| m.rig.as_ref())?;
        let e = self.last_world.as_ref()?.entity(entity)?;
        if e.is_down() || !e.orientation().is_upright() {
            return None;
        }
        let own = posed_instance(e, group.body, self.bodies.get(&entity));
        Some(
            rig.skeleton
                .roles
                .legs
                .iter()
                .map(|leg| {
                    let j = rig
                        .skeleton
                        .joints
                        .get(leg.foot)
                        .map(|j| j.node)
                        .unwrap_or(0);
                    (own * fit * crate::pose::matrix(globals, j)).transform_point3(Vec3::ZERO)
                })
                .collect(),
        )
    }

    /// The level of detail the last frame or picture drew the skinned body of the character
    /// `entity` at, finest 0 ([`crate::skinned_lod`]): `None` when its own model is not drawn
    /// by a skinned item, or before the first frame.
    pub fn skin_level(&self, entity: EntityId) -> Option<usize> {
        self.built.characters.iter().find_map(|g| {
            if g.items.iter().all(|item| item.skin.is_none()) {
                return None;
            }
            let at = g
                .ids
                .iter()
                .zip(&g.mounts)
                .position(|(&id, mount)| id == entity && mount.is_own())?;
            g.skin_levels.get(g.listed_at(at)?).copied()
        })
    }

    /// What the last frame or picture played for the locomotion of the character `entity`
    /// ([`crate::locomotion`]): the graph, the states still playing with their shares and
    /// clocks, and the parameters it was fed, for `graph.state`. `None` when its model is not
    /// posed by a locomotion graph, or before the first frame.
    pub fn locomotion_of(&self, entity: EntityId) -> Option<LocomotionReport> {
        self.locomotion_of_all().get(&entity).cloned()
    }

    /// What the last frame or picture played for the locomotion of every character posed by a
    /// graph, by entity ([`Self::locomotion_of`]): what a window hands its host for `graph.state`
    /// before a control line that runs it runs. Empty before the first frame.
    pub fn locomotion_of_all(&self) -> BTreeMap<EntityId, LocomotionReport> {
        let mut out = BTreeMap::new();
        for g in &self.built.characters {
            let Some(row) = g.model.and_then(|i| self.built.models.get(i)) else {
                continue;
            };
            let Some(Ok(model)) = self.models.get(&row.asset) else {
                continue;
            };
            let Some(set) = model.rig.as_ref().and_then(|rig| rig.locomotion.as_ref()) else {
                continue;
            };
            for (at, id) in g.ids.iter().enumerate() {
                // The first group that lists the entity says, as `locomotion_of` always did.
                if out.contains_key(id) {
                    continue;
                }
                if let Some(report) = g.locomotion.get(at).and_then(|l| l.report(set)) {
                    out.insert(*id, report);
                }
            }
        }
        out
    }

    /// Poses the characters whose model is skinned on the canonical skeleton
    /// ([`CharacterRig`]): the stance pose, or the clip its locomotion plays, from the body the
    /// host hands over ([`Self::set_bodies`]) with the character's measures and facing in the
    /// last synced world. A character the host says nothing of stands tall and still. Every
    /// skinned item then gets its instances' palettes: with their matrices when the list
    /// changed since the frame before ([`Self::move_characters`]), each in its place
    /// otherwise, where the same palette again is nothing. Then the gear: a garment skinned on
    /// the wearer's skeleton ([`CharacterGroup::on_skeleton`]) is drawn in the wearer's frame
    /// with the wearer's palette, remapped joint by joint by name; a rigid item on a socket
    /// under a joint of a posed body follows the joint (the socket's frame, moved by how far
    /// the joint moved from its rest and by the body's fit). The clock is the picture's: a
    /// character's clips run from the picture before, by at most [`POSE_DT_MAX_S`], so a pause
    /// or a hitch does not make them race on. Nothing is drawn for a palette VisionCraft
    /// refuses: said, and the item stays as it was.
    fn skin(
        &mut self,
        time_s: f64,
        distance: LodDistance,
        lod_scale: f32,
    ) -> Vec<(usize, usize, Mat4)> {
        let levels_for = |group: &CharacterGroup, bounds, ends: &[f32]| match distance {
            LodDistance::Eye(eye) => skinned_lod::choose(
                eye,
                &group.instances,
                skinned_lod::sphere_of(bounds),
                ends,
                lod_scale,
                &group.skin_levels,
            ),
            LodDistance::OrthographicHeight(height) => {
                skinned_lod::choose_orthographic(height, group.instances.len(), ends, lod_scale)
            }
        };
        let dt = self
            .last_time_s
            .map_or(0.0, |before| (time_s - before).min(POSE_DT_MAX_S));
        self.last_time_s = Some(time_s);
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        let world = self.last_world.as_ref();
        let sockets = world.map(World::all_model_sockets);
        // What the held view drew this frame: the viewer's own weapon, where it is.
        let (held_frame, held) = (self.held_frame, self.held);
        let view_eye = self.view_eye;
        let view_pitch_deg = self.view_pitch_deg;
        // The picture of a magnified sight leaves the viewer's own body and what it wears
        // out of it with the weapon ([`crate::scope::ScopeFrame::magnified`]), as the last
        // placing of the held weapon ([`Self::place_held`]) decided: the body into a point
        // at the eye, a rigid item worn on its bones there too.
        let own_out = self.scope.as_ref().is_some_and(|scope| scope.magnified);
        let out_of_view = own_out.then(|| crate::scope::left_out(view_eye.as_vec3()));
        let count = self.instance_lists.clone();
        let assets_revision = self.assets_revision;
        let Self {
            renderer,
            built,
            models,
            bodies,
            feet_ground,
            elbow_ground,
            hands,
            hidden,
            raised,
            reloads,
            recent_reloads,
            reloaded,
            plays,
            downs,
            waters,
            gaits,
            eased,
            holds,
            elbows,
            wrists,
            lying_hidden,
            lying,
            rising,
            fallen_poses,
            carrying,
            dragging,
            gear,
            socket_frames,
            bone_drawn,
            ..
        } = self;
        let mut characters = std::mem::take(&mut built.characters);
        // The characters that hold a weapon in the right hand, and what is said of them.
        let mut held_now: BTreeMap<EntityId, hold::HoldReport> = BTreeMap::new();
        // Where the support elbow of the viewer's own body stands, when it lies, for the host
        // to find the ground under it ([`Self::support_elbow`]).
        let mut elbows_now: BTreeMap<EntityId, Vec3> = BTreeMap::new();
        let mut wrists_now: BTreeMap<EntityId, Vec3> = BTreeMap::new();
        let mut lying_hidden_now_map: BTreeMap<EntityId, bool> = BTreeMap::new();
        let mut notes: Vec<String> = Vec::new();
        let mut refused = None;
        // The body group of each character that was posed this frame: where its palette, its
        // fit and its globals are.
        let mut bodies_posed: BTreeMap<EntityId, usize> = BTreeMap::new();

        // The bodies: the models posed by their own rig. The palettes are kept by character,
        // the hidden one's too (what it carries is posed with it), and so are the fit and the
        // globals of the pose, for what is mounted on a bone socket.
        // What the water drew is kept for the bodies there are ([`crate::swim`]).
        waters.retain(|id, _| bodies.contains_key(id));
        for (gi, group) in characters.iter_mut().enumerate() {
            if group.items.iter().all(|item| item.skin.is_none()) {
                continue;
            }
            let Some(row) = group.model.and_then(|i| built.models.get(i)) else {
                continue;
            };
            let Some(Ok(m)) = models.get(&row.asset) else {
                continue;
            };
            let Some(rig) = &m.rig else {
                continue;
            };
            // The joints of its body the viewer's first person hides, the head and the neck
            // (the rest of it is drawn, as a body seen from outside), per character below:
            // only the one the view looks through, not the others of the same model in this
            // group (until 2026-12-08 the whole group lost its heads when the hidden
            // character was in it: the character the camera follows has a group of its own,
            // but one hidden without being followed did not).
            group.last.clear();
            group.posed.clear();
            let clips: &[crate::keyframes::Clip] =
                m.animation.as_ref().map_or(&[], |a| a.clips.as_slice());
            for (at, id) in group.ids.iter().enumerate() {
                // In the water ([`crate::swim`]): a swimmer lies forward, a diver is pitched
                // along its way, from what the host says of the body and of its velocity. A
                // body that is down is drawn lying, as always; its pose is the placement's, and
                // the water carries it: it plays no clip of walking while a flow takes it.
                let entity = world.and_then(|w| w.entity(*id));
                let body = bodies.get(id).copied().unwrap_or_default();
                let down = entity.is_some_and(Entity::is_down);
                // A body that has fallen is drawn in the box the simulation laid for it
                // ([`crate::collapse_pose`]): the instance of everything on it is the box.
                let fall = body.fall;
                let group_body = group.body;
                let instance = |e: &Entity| posed_instance(e, group_body, Some(&body));
                let water = crate::swim::WaterPose::of(
                    body.swimming,
                    body.under_water,
                    body.velocity.get(1).copied().unwrap_or(0.0) as f32,
                    down,
                );
                // Without frames between its pictures, what eases of the body and how fast
                // it turns are what its ticks left ([`crate::gait`]), and the time that
                // passed is what the picture is past the last of them.
                let mut turned = body;
                let mut dt = dt;
                let mut got_up = false;
                if let Some((at_s, tracks)) = gaits.as_ref()
                    && let Some(track) = tracks.get(id)
                {
                    let past = eased
                        .entry((*id, row.asset.clone()))
                        .or_insert_with(|| crate::gait::run(track, rig.locomotion.as_ref(), clips));
                    dt = (time_s - at_s).clamp(0.0, POSE_DT_MAX_S);
                    turned.turn_rate_deg = past.turn_rate_deg;
                    got_up = past.down && !down;
                    if let Some(state) = group.locomotion.get_mut(at) {
                        *state = past.locomotion.clone();
                    }
                    keep(raised, *id, past.raised);
                    keep(carrying, *id, past.carrying);
                    keep(dragging, *id, past.dragging);
                    keep(waters, *id, past.water.clone());
                    // The reload it had last, if the clip of it still fades out.
                    let last = track.reloads.back().and_then(|last| {
                        let w = world?;
                        let clip = reload_clip_in(w, w.entity(*id)?, last.slot, last.reload.empty)?;
                        let over = at_s - last.tick as f64 * gamecraft_sim::DT;
                        Some(reload_clip::Recent {
                            clip,
                            phase: reload_clip::Phase {
                                reload: ReloadPose {
                                    done: last.reload.done,
                                    empty: last.reload.empty,
                                    total_s: last.reload.total_s,
                                },
                                over_s: Some(over.max(0.0)),
                            },
                        })
                    });
                    recent_reloads.insert(*id, last);
                }
                let played = waters.entry(*id).or_default().step(water, clips, dt);
                let host = motion_of(world, *id, turned);
                let motion = if body.swimming && down {
                    crate::swim::carried(host)
                } else {
                    crate::swim::motion_in_water(
                        host,
                        water,
                        played.clip.is_some() || played.before.is_some(),
                    )
                };
                let in_water = played.draws();
                // A character in a seat sits ([`crate::seated`]) on the stance pose: its feet
                // do not move it, so no locomotion clip plays and no foot is put on ground.
                let seated = motion.seat.is_seated();
                // A body in a seat never falls (the simulation's rule, `collapse.rs`: one
                // seated in a vehicle falls once it is out of the seat): a record that says
                // otherwise is not drawn, the slump is.
                let fall = fall.filter(|_| !seated);
                // What the host says of the character being down, under the world's word
                // ([`crate::downpose`]): one the world shows down and that is not down and
                // alive is dead, and does not play on: a step of no time holds the pose its
                // locomotion had, so nothing of an idle sways it.
                let life = body.life;
                let playing = if down && !life.breathes() { 0.0 } else { dt };
                let showing = life.shows(down);
                // The first frame of getting up from lying: its locomotion starts over in the
                // stance it is in now. What the get-up blends to is what the locomotion draws,
                // and its crossfade out of prone would only lag that: nothing of the stance
                // plays on the step it is entered, so a host that drew no frame between (a
                // still after the revive) blended the body to the prone pose it is leaving.
                let starts_rising = showing == downpose::Showing::Rises && !rising.contains_key(id);
                let mut stepped: Option<crate::locomotion::State> = None;
                let mut made_for: Option<crate::locomotion::MadeFor> = None;
                // The clip its seat names for it, of this body's model ([`crate::seated`]).
                let seat_clip = body
                    .place
                    .filter(|_| seated)
                    .and_then(|place| {
                        let vehicle = world?.entity(place.vehicle)?;
                        let seat = vehicle.vehicle()?.seats.get(place.index)?;
                        Some((vehicle, seat.id.as_str(), seat.clip.as_deref()?))
                    })
                    .and_then(|(vehicle, seat, name)| {
                        let clip = clips.iter().find(|c| c.name == name);
                        if clip.is_none() {
                            let note = format!(
                                "Seat \"{seat}\" of `{}` poses its occupant by the clip \
                                 \"{name}\", which the model `{}` does not hold: the engine's own \
                                 pose is drawn",
                                if vehicle.name.is_empty() {
                                    vehicle.id.0.to_string()
                                } else {
                                    vehicle.name.clone()
                                },
                                row.asset
                            );
                            if !notes.contains(&note) {
                                notes.push(note);
                            }
                        }
                        clip
                    });
                let asked = crate::seated::Asked::of(
                    body.place.as_ref().filter(|_| seated),
                    seat_clip.is_some(),
                );
                let mut drawn = match (rig.locomotion.as_ref(), group.locomotion.get_mut(at)) {
                    (Some(set), Some(state)) if !seated => {
                        if (starts_rising && gaits.is_none()) || got_up {
                            state.restart();
                        }
                        let pose = state.step(set, &rig.skeleton, &motion, playing);
                        stepped = Some(pose.state);
                        made_for = Some(pose.made_for);
                        pose.drawn
                    }
                    _ => match seat_clip {
                        Some(clip) => {
                            let pose = crate::pose::Pose::looped(&rig.skeleton.rig, clip, time_s);
                            rig.skeleton.in_posture(&pose, &motion)
                        }
                        None => rig.skeleton.stance(&rig.stance, &motion),
                    },
                };
                // The get-up as the pack's clip plays it ([`crate::getup`]): a body that comes
                // up to its feet (the locomotion's band is standing), out of a seat and of the
                // water, from a picture it lay in, and whose file names a clip for how it lies
                // in it. The clip's phase is decided here, before the corrections: while it is
                // shown, they are made on what is drawn only from `weight_bearing_s` (before
                // it the clip is shown as it was made), and a clip played by name is hidden
                // while the get-up holds the body.
                // The band the body is in: the one its locomotion stepped to, or (a file without
                // locomotion clips) the one of how upright the simulation has it.
                let band = stepped.map_or_else(
                    || crate::locomotion::Band::of_upright(motion.upright),
                    |s| s.band,
                );
                let standing = band == crate::locomotion::Band::Stand;
                // Up again in a seat: the slump blends back to the seated pose over
                // [`downpose::GET_UP_S`] (above, by the share it is asked at); the pose it
                // slumped in is let go once it is up.
                if seated && showing == downpose::Showing::Rises && life.get_up_over(time_s) {
                    lying.remove(id);
                }
                let get_up =
                    if showing == downpose::Showing::Rises && !seated && !in_water && standing {
                        lying.get(id).and_then(|from| {
                            crate::getup::posture_of(from, &rig.skeleton)
                                .and_then(|posture| rig.get_up.get(posture))
                                .map(|get_up| (get_up, from))
                        })
                    } else {
                        None
                    };
                let (phase, held_by_clip) = match get_up {
                    Some((get_up, _)) => {
                        let since_s = match life {
                            downpose::Life::GettingUp { since_s } => since_s,
                            _ => time_s,
                        };
                        // The character acts: its locomotion is not the standing idle, it
                        // aims or reloads, or it plays a clip by name.
                        let acts = stepped.is_some_and(|s| {
                            s != crate::locomotion::State {
                                band: crate::locomotion::Band::Stand,
                                mode: crate::locomotion::Mode::Idle,
                            }
                        }) || body.aiming
                            || reloads.contains_key(id)
                            || plays.contains_key(id);
                        let before = rising.get(id).copied().unwrap_or_default();
                        let cut = crate::getup::cut_at(
                            get_up,
                            since_s,
                            time_s,
                            before,
                            acts,
                            starts_rising,
                        );
                        rising.insert(*id, crate::getup::Rising { cut_at_s: cut });
                        let phase = crate::getup::phase(get_up, since_s, time_s, cut);
                        (phase, phase.holds())
                    }
                    None => (crate::getup::Phase::Over, false),
                };
                let corrects = match get_up {
                    Some((get_up, _)) => phase.bears_weight(get_up),
                    None => true,
                };
                // The clip in its phases `In` and `Clip`: its pose is what is drawn, and the
                // corrections below come over it from `weight_bearing_s`. (`Out` is blended
                // after them, to the stance as they leave it; nothing is drawn of the clip
                // once it is over.)
                if let Some((get_up, from)) = &get_up
                    && phase.holds()
                    && let Some(into) = entity.map(instance)
                    && let Some(pose) = rig
                        .skeleton
                        .gets_up(from, into, &drawn, get_up, phase, &motion)
                {
                    drawn = pose;
                }
                // A clip the character plays by name comes over what follows: a foot on the
                // ground and a hand on a weapon count for what its weight leaves.
                let play = plays.get(id);
                // The feet on the ground the host found under them ([`Self::set_feet_ground`]),
                // before anything is held: the weapon's place is taken from the fit as it ends.
                // Not in the water: a body in it is turned about the level it floats at, and
                // no foot of it stands on ground.
                if let Some(ground) = feet_ground.get(id)
                    && corrects
                    && !seated
                    && !in_water
                    && let Some(e) = world.and_then(|w| w.entity(*id))
                    && !e.is_down()
                    && e.orientation().is_upright()
                {
                    rig.skeleton.feet_on(
                        &mut drawn,
                        &ground.in_axes_of(e.orientation().yaw_deg),
                        &motion,
                    );
                }
                // The viewer's own body on its way between two stances goes with the eye it is
                // seen through ([`crate::eye_follow`]). Only that one: every other body is
                // drawn as its clips have it. One that gets up is posed by its get-up.
                if *hidden == Some(*id)
                    && let Some(made_for) = made_for
                    && !in_water
                    && !down
                    && showing == downpose::Showing::AsItIs
                    && let Some(c) = world.and_then(|w| w.entity(*id)?.character())
                {
                    let reach = gamecraft_sim::stance::Stance::Prone.posture().reach(c);
                    rig.skeleton
                        .follow_eye(&mut drawn, &motion, made_for, reach as f32);
                    if !seated {
                        rig.skeleton.under_eye(&mut drawn, &motion, view_pitch_deg);
                    }
                }
                // The pose of a seat, made from the skeleton ([`Skeleton::sits`](crate::pose::Skeleton::sits)).
                // Of a body that is down in its seat too: it slumps in it, over the seated
                // pose ([`Skeleton::slumps`](crate::seated::Skeleton::slumps); since
                // 2026-12-28), and stays there until it is up again or taken out.
                if seated && let Some(e) = world.and_then(|w| w.entity(*id)) {
                    rig.skeleton.sits_as(&mut drawn, &motion, &asked);
                    if e.is_down() {
                        // How far the slump is gone: all of it from the first frame down (the
                        // simulation has the body down in a tick; the picture follows at
                        // once, as it does a body that falls), and less only while a revived
                        // body comes back up to the seated pose.
                        let slump = match life {
                            downpose::Life::GettingUp { since_s } => {
                                1.0 - downpose::get_up_share(since_s, time_s)
                            }
                            _ => 1.0,
                        };
                        rig.skeleton.slumps(&mut drawn, &motion, slump);
                    }
                }
                // A body in its hands ([`crate::carry`]): the wrists go onto it where the
                // simulation holds it, over the legs' clip, blended in and out over
                // `carry::FADE_S` as the carry begins and ends. Before the weapon hold: a
                // character with a weapon keeps it in its right hand and carries with the
                // other arm. Not seated, not in the water, not down (nothing is held there),
                // and as the other corrections, once a get-up bears weight.
                {
                    let now = body
                        .carry
                        .filter(|_| corrects && !seated && !in_water && !down);
                    match carrying.get_mut(id) {
                        Some((last, weight)) => {
                            if let Some(carry) = now {
                                *last = carry;
                            }
                            *weight = crate::carry::fade(*weight, now.is_some(), dt);
                        }
                        None => {
                            if let Some(carry) = now {
                                // A carry found on the first picture of a character, with no
                                // time passed since one before, is fully in: a still must show
                                // it, as the weapon's raise takes its state at once.
                                let weight = if dt > 0.0 {
                                    crate::carry::fade(0.0, true, dt)
                                } else {
                                    1.0
                                };
                                carrying.insert(*id, (carry, weight));
                            }
                        }
                    }
                    let blended_out =
                        now.is_none() && carrying.get(id).is_some_and(|(_, weight)| *weight <= 0.0);
                    if blended_out {
                        carrying.remove(id);
                    }
                    if let Some((carry, weight)) = carrying.get(id).copied()
                        && weight > 0.0
                        && let Some(e) = world.and_then(|w| w.entity(*id))
                        && !e.is_down()
                    {
                        rig.skeleton.carries(&mut drawn, &carry, weight, &motion);
                    }
                }
                // A body that is down in its hold by the shoulders ([`crate::drag`]): the
                // holder bends over backwards and both wrists go onto them, over the legs'
                // clip, blended in and out as the drag begins and ends. Not seated, not in
                // the water, not down; and as the carry, once a get-up bears weight.
                {
                    let now = body
                        .drag
                        .filter(|_| corrects && !seated && !in_water && !down);
                    match dragging.get_mut(id) {
                        Some((last, weight)) => {
                            if let Some(drag) = now {
                                *last = drag;
                            }
                            *weight = crate::carry::fade(*weight, now.is_some(), dt);
                        }
                        None => {
                            if let Some(drag) = now {
                                let weight = if dt > 0.0 {
                                    crate::carry::fade(0.0, true, dt)
                                } else {
                                    1.0
                                };
                                dragging.insert(*id, (drag, weight));
                            }
                        }
                    }
                    let blended_out =
                        now.is_none() && dragging.get(id).is_some_and(|(_, weight)| *weight <= 0.0);
                    if blended_out {
                        dragging.remove(id);
                    }
                    if let Some((drag, weight)) = dragging.get(id).copied()
                        && weight > 0.0
                        && let Some(e) = world.and_then(|w| w.entity(*id))
                        && !e.is_down()
                    {
                        // The ground under its feet, as `feet_on` had it above.
                        let ground = feet_ground
                            .get(id)
                            .map(|g| g.in_axes_of(e.orientation().yaw_deg));
                        rig.skeleton
                            .drags(&mut drawn, &drag, weight, &motion, ground.as_ref());
                    }
                }
                // A body dragged by its shoulders lies on its back, its chest lifted a
                // little towards its holder (`crate::drag`).
                if body.dragged
                    && fall.is_none()
                    && let Some(e) = world.and_then(|w| w.entity(*id))
                    && e.is_down()
                {
                    rig.skeleton.dragged_body(&mut drawn);
                }
                // A reload its body plays by a clip of its own ([`crate::reload_clip`]), the
                // one under way or the last while it fades out.
                let recent = {
                    let now = reloads.get(id).and_then(|r| {
                        let w = world?;
                        let e = w.entity(*id)?;
                        let slot = Some(hands_of(hands, e).held());
                        Some(reload_clip::Recent {
                            clip: reload_clip_in(w, e, slot, r.empty)?,
                            phase: reload_clip::Phase {
                                reload: *r,
                                over_s: None,
                            },
                        })
                    });
                    if now.is_none() && !recent_reloads.contains_key(id) {
                        None
                    } else {
                        reload_clip::step(recent_reloads.entry(*id).or_default(), now, dt)
                    }
                };
                // A character that holds a weapon in its right hand holds it (not one that is
                // down): at the hip, or at the shoulder while its input aims, tilted while it
                // reloads and low while its weapon is down. The one the first person is seen
                // through takes the pose of the weapon its held view drew, where that weapon
                // is (lowered, running or reloading as the view drew it), with its right eye
                // on the camera: its arms follow it every frame.
                if let Some(w) = world
                    && let Some(e) = w.entity(*id)
                    && corrects
                    && !e.is_down()
                    && !asked.holds()
                    && let Some((kit, asset, note)) = hold_kit(w, e, hands, &rig.skeleton, models)
                {
                    // The clip of the body, if its model holds it and it does not lie: one
                    // without it reloads the engine's own way.
                    let by_clip = recent.and_then(|recent| {
                        let animation = m.animation.as_ref();
                        let clip = animation.and_then(|a| a.clips.get(a.clip(&recent.clip)?));
                        let fault = match clip {
                            Some(clip) if rig.skeleton.can_reload_by(clip) => {
                                let lies = crate::locomotion::Band::of_upright(motion.upright)
                                    == crate::locomotion::Band::Prone;
                                return (!lies).then_some((clip, recent));
                            }
                            Some(_) => "moves no joint of its upper body".to_string(),
                            None => format!(
                                "is not in its model `{}`, whose clips are: {}",
                                row.asset,
                                clips_listed(animation)
                            ),
                        };
                        let note = format!(
                            "`{}` reloads `{asset}`, whose file names the clip \"{}\" for its \
                             body; it {fault}; the engine's own reload is drawn",
                            name_of(world, *id),
                            recent.clip,
                        );
                        if !notes.contains(&note) {
                            notes.push(note);
                        }
                        None
                    });
                    // What the hold under it does of a reload: nothing while the clip plays it.
                    let own_reload = reloads.get(id).map(|r| hold::Reload {
                        done: r.done as f32,
                        empty: r.empty,
                    });
                    let asked_reload = own_reload.filter(|_| by_clip.is_none());
                    if let Some(note) = note
                        && !notes.contains(&note)
                    {
                        notes.push(note);
                    }
                    let report = if *hidden == Some(*id) {
                        held_frame.zip(held).and_then(|(frame, held)| {
                            // The weapon's frame and the camera, in the model's frame: the
                            // world undone by the entity's frame and by the fit (the entity
                            // as well: a body away from the origin, or turned, would else pose
                            // for a weapon as far off again).
                            let own = posed_instance(e, group.body, Some(&body)).as_dmat4();
                            let weapon = ((own * drawn.fit.as_dmat4()).inverse() * frame).as_mat4();
                            let viewer = Some(own.inverse().transform_point3(view_eye));
                            // Down as its view drew the weapon (lowered on a toggle, or by a
                            // run): the body is off the sights, its hands on that weapon. A
                            // reload as the simulation says it (the weapon is tilted where its
                            // view drew it): the support hand goes to the reload's places.
                            let down = hold::Down {
                                lowered: held.down as f32,
                                run: held.run as f32,
                            };
                            let reload = asked_reload.or_else(|| {
                                held.reload
                                    .filter(|_| by_clip.is_none())
                                    .map(|done| hold::Reload {
                                        done: done as f32,
                                        empty: false,
                                    })
                            });
                            // The ground under its support elbow, for a body that lies
                            // upright in the world ([`ElbowGround`]): the host's, over the
                            // entity and in its axes, as the feet's is
                            // ([`crate::foot_ik::GroundUnderFoot::in_axes_of`]).
                            let elbow = elbow_ground
                                .get(id)
                                .filter(|_| e.orientation().is_upright())
                                .map(|g| ElbowGround {
                                    at: own.inverse().transform_point3(g.at.as_dvec3()).as_vec3(),
                                    under: g.under.in_axes_of(e.orientation().yaw_deg),
                                    inwards: g.inwards,
                                });
                            rig.skeleton.hold_given_on(
                                &mut drawn,
                                &motion,
                                &kit,
                                weapon,
                                held.aim as f32,
                                viewer,
                                reload,
                                down,
                                elbow,
                            )
                        })
                    } else {
                        let target = bodies.get(id).is_some_and(|b| b.aiming);
                        let amount = match raised.get(id) {
                            Some(&before) => hold::raise(before, target, dt),
                            None => f32::from(target),
                        };
                        raised.insert(*id, amount);
                        let down = downs.get(id).copied().unwrap_or(hold::Down::UP);
                        rig.skeleton
                            .hold(&mut drawn, &motion, &kit, amount, asked_reload, down)
                    };
                    if let Some(mut report) = report {
                        if let Some((clip, recent)) = by_clip {
                            let animation = m.animation.as_ref();
                            let spans = animation
                                .and_then(|a| a.hands.get(&clip.name))
                                .map_or(&[][..], Vec::as_slice);
                            let weapon = models
                                .get(&asset)
                                .and_then(|m| m.as_ref().ok()?.animation.as_ref())
                                .and_then(|a| {
                                    let node = magazine_node(world, *id);
                                    reload_clip::Parts::of(a, &recent.phase.reload, &node)
                                });
                            report.reloaded = rig.skeleton.reloads(
                                &mut drawn,
                                &kit,
                                clip,
                                spans,
                                recent.phase,
                                weapon,
                                *hidden == Some(*id),
                            );
                            report.reload = own_reload;
                        }
                        // The viewer's own body, lying: where its support elbow is, for the
                        // host to find the ground under it ([`Self::support_elbow`]).
                        if *hidden == Some(*id)
                            && let Some(arm) = hold::Arm::of(&rig.skeleton, 'l')
                            && let Some(entity) = world.and_then(|w| w.entity(*id))
                        {
                            let globals = rig.skeleton.rig.space(&drawn.pose.locals);
                            let hips = rig.skeleton.node(rig.skeleton.roles.hips);
                            if crate::pose::lying(&globals, hips) > 0.0 {
                                let at = crate::pose::matrix(&globals, arm.lower)
                                    .transform_point3(Vec3::ZERO);
                                let own = posed_instance(entity, group.body, Some(&body));
                                elbows_now.insert(*id, (own * drawn.fit).transform_point3(at));
                                wrists_now.insert(
                                    *id,
                                    (own * drawn.fit).transform_point3(
                                        crate::pose::matrix(&globals, arm.hand)
                                            .transform_point3(Vec3::ZERO),
                                    ),
                                );
                            }
                        }
                        held_now.insert(*id, report);
                    }
                }
                // Nor while the character has fallen: the simulation ends a play in the tick
                // it goes down in, and a second clip would draw a body where no round meets it.
                if let Some(play) = play.filter(|_| !held_by_clip && fall.is_none()) {
                    let found = m
                        .animation
                        .as_ref()
                        .and_then(|a| a.clips.iter().find(|c| c.name == play.clip));
                    match found {
                        Some(clip) => {
                            let masks = plays::Masks::of(&rig.skeleton);
                            plays::overlay(&rig.skeleton, &masks, &mut drawn, clip, play);
                        }
                        None => {
                            // Said once per model and clip, with what the model does hold.
                            let note = format!(
                                "`{}` plays the clip \"{}\", which its model `{}` does not \
                                 hold; its clips are: {}",
                                name_of(world, *id),
                                play.clip,
                                row.asset,
                                clips_listed(m.animation.as_ref())
                            );
                            if !notes.contains(&note) {
                                notes.push(note);
                            }
                        }
                    }
                }
                // The pose in the water ([`crate::swim`]): the model's own clips where it has
                // them, and else the whole body turned about the level it floats at, its
                // `swim` block's `float_depth_m` over its base.
                // Not a body that has fallen: the box the simulation lays carries it, afloat.
                if in_water && fall.is_none() {
                    let pivot = Vec3::new(
                        0.0,
                        crate::swim::float_point_m(entity.and_then(Entity::character)),
                        0.0,
                    );
                    rig.skeleton
                        .swims(&mut drawn, clips, &played, &motion, pivot);
                }
                // Down and alive, it breathes where it lies; up again from lying, it gets up
                // over [`downpose::GET_UP_S`] from the pose it was last drawn lying in
                // ([`crate::downpose`]). What the host says of it stands under the world's:
                // one the world shows up does not breathe, one it shows down does not get up.
                match showing {
                    downpose::Showing::Breathes if fall.is_none() && seated => {
                        // Down and alive in its seat: it breathes where it slumps, and the pose
                        // it slumps in is kept for its getting up. A clip named `down` is a
                        // lying body's: the slump keeps the engine's own breath.
                        rising.remove(id);
                        let e = world.and_then(|w| w.entity(*id));
                        if let Some(e) = e {
                            rig.skeleton.breathes(&mut drawn, &motion, *id, time_s);
                            lying.insert(
                                *id,
                                downpose::Lying {
                                    instance: posed_instance(e, group.body, Some(&body)),
                                    fit: drawn.fit,
                                    pose: drawn.pose.clone(),
                                },
                            );
                        }
                    }
                    downpose::Showing::Breathes if fall.is_none() => {
                        rising.remove(id);
                        let e = world.and_then(|w| w.entity(*id));
                        // A clip named `down` in the model plays over the whole body, looped,
                        // from the entity's own point of it; without one, the procedural breath.
                        let clip = m
                            .animation
                            .as_ref()
                            .and_then(|a| a.clips.iter().find(|c| c.name == downpose::DOWN_CLIP));
                        if let Some(e) = e {
                            match clip {
                                Some(clip) => {
                                    let play = plays::ClipPlay {
                                        clip: clip.name.clone(),
                                        time_s: time_s
                                            + downpose::phase(*id) * f64::from(clip.duration),
                                        weight: 1.0,
                                        looped: true,
                                        layer: plays::PlayLayer::Body,
                                    };
                                    let masks = plays::Masks::of(&rig.skeleton);
                                    plays::overlay(&rig.skeleton, &masks, &mut drawn, clip, &play);
                                }
                                None => {
                                    rig.skeleton.breathes(&mut drawn, &motion, *id, time_s);
                                }
                            }
                            lying.insert(
                                *id,
                                downpose::Lying {
                                    instance: posed_instance(e, group.body, Some(&body)),
                                    fit: drawn.fit,
                                    pose: drawn.pose.clone(),
                                },
                            );
                        }
                    }
                    downpose::Showing::Rises => match get_up {
                        // The pack's clip: drawn above, in its phases; the way out is a
                        // crossfade from where the clip stands to the stance as the
                        // corrections left it. Over, the picture it lay in is let go.
                        Some((get_up, from)) => {
                            if let crate::getup::Phase::Out { .. } = phase
                                && let Some(into) = entity.map(instance)
                                && let Some(pose) = rig
                                    .skeleton
                                    .gets_up(from, into, &drawn, get_up, phase, &motion)
                            {
                                drawn = pose;
                            }
                            if phase == crate::getup::Phase::Over {
                                lying.remove(id);
                            }
                        }
                        // Without a clip: the engine's own get-up, from the pose it was last
                        // drawn lying in, over [`downpose::GET_UP_S`].
                        None if seated => {}
                        None => {
                            rising.insert(*id, crate::getup::Rising::default());
                            let share = match life {
                                downpose::Life::GettingUp { since_s } => {
                                    downpose::get_up_share(since_s, time_s)
                                }
                                _ => 1.0,
                            };
                            if let (Some(e), Some(from)) =
                                (world.and_then(|w| w.entity(*id)), lying.get(id))
                            {
                                rig.skeleton.rises(from, instance(e), &mut drawn, share);
                            }
                            if share >= 1.0 {
                                lying.remove(id);
                            }
                        }
                    },
                    downpose::Showing::AsItIs if fall.is_none() => {
                        lying.remove(id);
                        rising.remove(id);
                    }
                    // Down and alive over its fall, or dead where it lies: nothing of the
                    // locomotion's lying; the fall's pose is taken below.
                    downpose::Showing::Breathes | downpose::Showing::AsItIs => {
                        rising.remove(id);
                    }
                }
                // The fall ([`crate::collapse_pose`]): a clip of the pack from the tick the
                // body went down in, on the simulation's clock, held on its last key, with the
                // file's own swing taken out and the record's frame put in; without one, the
                // engine's own fall from the stance the body stood in. Down and alive, it
                // breathes over the last key towards the sky where it lies; dead, it lies
                // still. The pose is kept as the one it lies in, to get up from.
                if let Some(fall) = fall {
                    // How the body stood when it went down is the record's to say: what the
                    // host hands over now is the posture of a body that lies. The fall begins
                    // in the stance the simulation swung it from, at the character's height.
                    let start = collapse_pose::Start::of(&fall);
                    let stood = crate::pose::Motion {
                        upright: if start.prone { 0.2 } else { 1.0 },
                        ..motion
                    };
                    let stance = rig.skeleton.stance(&rig.stance, &stood.sane());
                    let scale = stance.fit.transform_vector3(Vec3::X).length();
                    let clip = fall.clip.as_ref().and_then(|name| {
                        m.animation
                            .as_ref()
                            .and_then(|a| a.clips.iter().find(|c| c.name == name.as_str()))
                    });
                    // A body that lies still keeps the pose the picture before made of the same
                    // record at the same scale: the pose is a function of those, and of nothing
                    // that changed. One that breathes is made again, and breathes over it.
                    let still = fall.resting && showing != downpose::Showing::Breathes;
                    let kept = if still {
                        fallen_poses
                            .get(id)
                            .filter(|kept| {
                                kept.fall == fall
                                    && kept.scale == scale
                                    && kept.asset == row.asset
                                    && kept.upload == assets_revision
                            })
                            .map(|kept| kept.placed.clone())
                    } else {
                        None
                    };
                    let placed = match kept {
                        Some(placed) => Some(placed),
                        None => {
                            self.fallen_posed.set(self.fallen_posed.get() + 1);
                            let placed = clip
                                .and_then(|clip| {
                                    collapse_pose::of_clip(
                                        &rig.skeleton,
                                        &fall,
                                        &start,
                                        clip,
                                        time_s,
                                        scale,
                                    )
                                })
                                .or_else(|| {
                                    collapse_pose::of_own(
                                        &rig.skeleton,
                                        &fall,
                                        &stance,
                                        &start,
                                        *id,
                                        time_s,
                                    )
                                });
                            if let Some(placed) = &placed
                                && fall.resting
                                && showing != downpose::Showing::Breathes
                            {
                                fallen_poses.insert(
                                    *id,
                                    FallenPose {
                                        fall,
                                        scale,
                                        asset: row.asset.clone(),
                                        upload: assets_revision,
                                        placed: placed.clone(),
                                    },
                                );
                            }
                            placed
                        }
                    };
                    if let Some(mut placed) = placed {
                        if showing == downpose::Showing::Breathes {
                            let sky = fall.turn.inverse() * Vec3::Y;
                            let mut over = StancePose {
                                pose: placed.pose.clone(),
                                fit: placed.fit,
                                report: drawn.report.clone(),
                            };
                            if collapse_pose::stirs(&rig.skeleton, &mut over, sky, *id, time_s) {
                                placed.pose = over.pose;
                            }
                        }
                        drawn.pose = placed.pose.clone();
                        drawn.fit = placed.fit;
                        lying.insert(
                            *id,
                            downpose::Lying {
                                instance: fall.instance(),
                                fit: placed.fit,
                                pose: placed.pose,
                            },
                        );
                    }
                }
                let globals = rig.skeleton.globals(&drawn.pose);
                group.posed.push(Some((drawn.fit, globals.clone())));
                let viewer = *hidden == Some(*id);
                // Lying as posed, for the viewer's own body ([`hold::lying_hidden_now`]);
                // kept for the rigid items of the next frame.
                let lying_hidden_now = viewer
                    && hold::lying_hidden_now(&globals, rig.skeleton.node(rig.skeleton.roles.hips));
                if viewer {
                    lying_hidden_now_map.insert(*id, lying_hidden_now);
                }
                group.last.push(match (viewer, out_of_view) {
                    // The viewer's own body in the picture of a magnified sight: nothing, a
                    // point at the eye, in the axes of the instance that draws the body
                    // (a body the instance cannot place, of no size, is drawn as the viewer's
                    // body always is).
                    (true, Some(_)) => {
                        let own = world
                            .and_then(|w| w.entity(*id))
                            .map(instance)
                            .filter(|own| own.determinant().abs() > 1e-6)
                            .map(|own| own.inverse());
                        match own {
                            Some(inverse) => rig
                                .skeleton
                                .palette_left_out(inverse.transform_point3(view_eye.as_vec3())),
                            None => palette_hiding_head(rig, &globals, drawn.fit),
                        }
                    }
                    // The viewer's own body: its head and neck are drawn as nothing, a point at
                    // each of their joints, behind the eye; lying, its upper body with them
                    // (`Skeleton::lying_hidden`), which else stands round the eye.
                    // Lying as it is posed, held or not ([`hold::lying_hidden_now`]): a body
                    // that lies without a weapon is a lying body's still.
                    (true, None) => match lying_hidden_now {
                        true => palette_hiding_lying(rig, &globals, drawn.fit),
                        false => palette_hiding_head(rig, &globals, drawn.fit),
                    },
                    (false, _) => drawn.palette(&rig.skeleton),
                });
                bodies_posed.insert(*id, gi);
            }
            // The level each listed character draws its skin at ([`crate::skinned_lod`]).
            let levels = levels_for(group, m.bounds, &ends_of(row));
            let moved = levels != group.skin_levels;
            group.skin_levels = levels;
            // Each skinned item gets its instances' palettes, in the order of the list.
            let mut listed: Vec<&[Mat4]> = Vec::with_capacity(group.ids.len());
            for (at, palette) in group.last.iter().enumerate() {
                if !group.left_out.contains(&at) {
                    listed.push(palette.as_slice());
                }
            }
            let give = Give::of(group, moved);
            for item in group.items.iter_mut().filter(|item| item.skin.is_some()) {
                let Some(skin) = item.skin else {
                    continue;
                };
                let Some(bound) = m.skins.get(skin.skin) else {
                    continue;
                };
                let Some(given) = remapped_from(&listed, &bound.names, &rig.skeleton) else {
                    continue;
                };
                match send_at_level(
                    &mut Lists {
                        count: &count,
                        renderer: &mut *renderer,
                    },
                    item.item,
                    (skin.level, &group.skin_levels),
                    &group.instances,
                    &item.order,
                    &given,
                    give,
                ) {
                    Ok((_, Some(order))) => item.order = order,
                    Ok(_) => {}
                    Err(e) => refused = Some(e),
                }
            }
        }

        // The level each piece of gear on the skeleton draws its skin at, as its wearer's body
        // does: by its own model's levels and distances ([`crate::skinned_lod`]).
        let mut gear_moved = vec![false; characters.len()];
        for (gi, group) in characters.iter_mut().enumerate() {
            if !group.on_skeleton {
                continue;
            }
            let Some(row) = group.model.and_then(|i| built.models.get(i)) else {
                continue;
            };
            let Some(Ok(m)) = models.get(&row.asset) else {
                continue;
            };
            let levels = levels_for(group, m.bounds, &ends_of(row));
            if let Some(moved) = gear_moved.get_mut(gi) {
                *moved = levels != group.skin_levels;
            }
            group.skin_levels = levels;
        }

        // The sockets of every posed body, as the animation and the weapon pose put them
        // ([`WorldRenderer::socket_frame_of`]): the entity's frame, the body's fit, how far
        // the socket's joint moved from its rest, and the socket's own frame in the model; a
        // socket under no joint of the body keeps the frame of the body as a whole.
        socket_frames.clear();
        for group in characters.iter() {
            let Some(row) = group.model.and_then(|i| built.models.get(i)) else {
                continue;
            };
            let Some(Ok(m)) = models.get(&row.asset) else {
                continue;
            };
            let Some(rig) = &m.rig else {
                continue;
            };
            for (at, id) in group.ids.iter().enumerate() {
                let Some((fit, globals)) = group.posed.get(at).and_then(|p| p.as_ref()) else {
                    continue;
                };
                let (Some(w), Some(e)) = (world, world.and_then(|w| w.entity(*id))) else {
                    continue;
                };
                let Some(model) = e.model() else {
                    continue;
                };
                let own = posed_instance(e, group.body, bodies.get(id));
                // A socket under no joint has a place at rest only: on the body as a whole, as
                // the list has what is mounted there.
                let whole = whole_instance(e, group.body, bodies.get(id));
                for (name, socket) in sockets
                    .and_then(|s| s.get(&model.asset))
                    .into_iter()
                    .flatten()
                {
                    let Some(rel) = attachments::socket_relative(w, e, model, name) else {
                        continue;
                    };
                    let moved = socket.joint.as_deref().and_then(|joint| {
                        let j = rig.skeleton.joint(joint)?;
                        let rest = rig
                            .skeleton
                            .node(Some(j))
                            .and_then(|node| rig.skeleton.rig.rest_space().get(node).copied())
                            .unwrap_or(Mat4::IDENTITY);
                        Some(globals.get(j).copied().unwrap_or(Mat4::IDENTITY) * rest.inverse())
                    });
                    let frame = match moved {
                        Some(moved) => (own * fit * moved).as_dmat4() * rel,
                        None => whole.as_dmat4() * rel,
                    };
                    socket_frames.insert((*id, name.clone()), frame.as_mat4());
                }
            }
        }

        // Gear on the skeleton: each entry with its wearer's palette, by joint name. What is
        // mounted on a bone socket of a posed body follows the joint: the socket's frame in
        // the body, moved by how far the joint moved from its rest and by the body's fit.
        let mut bone_frames = Vec::new();
        let mut holds_now: BTreeMap<EntityId, HeldPose> = BTreeMap::new();
        let mut gear_now: BTreeMap<(EntityId, usize), Mat4> = BTreeMap::new();
        // Per group given whole, per item: where the renderer keeps each of its instances now.
        let mut gear_orders: Vec<(usize, usize, Vec<u32>)> = Vec::new();
        for (group_index, group) in characters.iter().enumerate() {
            let Some(row) = group.model.and_then(|i| built.models.get(i)) else {
                continue;
            };
            let Some(Ok(m)) = models.get(&row.asset) else {
                continue;
            };
            if group.on_skeleton {
                // Per skin of the gear, the palette of each listed wearer in the order of the
                // list: one per instance, whatever the number of the gear's skinned items
                // (every item takes the list whole: one palette per item was refused past the
                // first instance, and on a changed list took the matrices with it).
                let skins: BTreeSet<usize> = group
                    .items
                    .iter()
                    .filter_map(|item| item.skin.map(|s| s.skin))
                    .collect();
                let mut per_skin: BTreeMap<usize, Vec<Cow<'_, [Mat4]>>> = BTreeMap::new();
                for (at, id) in group.ids.iter().enumerate() {
                    if group.left_out.contains(&at) {
                        continue;
                    }
                    let Some(wi) = bodies_posed.get(id) else {
                        continue;
                    };
                    let Some(wearer) = characters.get(*wi) else {
                        continue;
                    };
                    let Some(worn_at) = wearer.ids.iter().position(|&w| w == *id) else {
                        continue;
                    };
                    let Some(palette) = wearer.last.get(worn_at) else {
                        continue;
                    };
                    let Some(rig) = wearer
                        .model
                        .and_then(|i| built.models.get(i))
                        .and_then(|r| models.get(&r.asset))
                        .and_then(|m| m.as_ref().ok())
                        .and_then(|m| m.rig.as_ref())
                    else {
                        continue;
                    };
                    for &skin in &skins {
                        let Some(bound) = m.skins.get(skin) else {
                            continue;
                        };
                        // Gear follows the wearer by canonical name: an extra joint of it
                        // its nearest canonical joint above (`rig_check`).
                        let Some(one) =
                            remapped_from(&[palette.as_slice()][..], &bound.follows, &rig.skeleton)
                        else {
                            continue;
                        };
                        if let Some(one) = one.into_iter().next() {
                            per_skin.entry(skin).or_default().push(one);
                        }
                    }
                }
                let moved = gear_moved.get(group_index).copied().unwrap_or(false);
                // Given whole, the renderer sorts the instances again by ground cell: where
                // each is then is kept per item after the groups.
                let mut orders: Vec<(usize, Vec<u32>)> = Vec::new();
                for (item_index, item) in group.items.iter().enumerate() {
                    let given = item.skin.and_then(|s| per_skin.get(&s.skin));
                    let outcome = match (item.skin, given) {
                        (Some(s), Some(given)) => send_at_level(
                            &mut Lists {
                                count: &count,
                                renderer: &mut *renderer,
                            },
                            item.item,
                            (s.level, &group.skin_levels),
                            &group.instances,
                            &item.order,
                            given,
                            Give::of(group, moved),
                        ),
                        // A plain item of the group took the list where the group was moved
                        // ([`WorldRenderer::move_characters`]): a list given as a move there
                        // is not given whole here.
                        (None, _) if group.resend && !group.as_move => {
                            Lists {
                                count: &count,
                                renderer: &mut *renderer,
                            }
                            .instances(item.item, &group.instances);
                            Ok((0, None))
                        }
                        _ => Ok((0, None)),
                    };
                    match outcome {
                        Ok((_, Some(order))) => orders.push((item_index, order)),
                        Ok(_) => {}
                        Err(e) => refused = Some(e),
                    }
                }
                for (item_index, order) in orders {
                    gear_orders.push((group_index, item_index, order));
                }
                continue;
            }
            for (at, id) in group.ids.iter().enumerate() {
                if group.left_out.contains(&at) {
                    continue;
                }
                let Some(mount) = group.mounts.get(at) else {
                    continue;
                };
                if self.held.is_some()
                    && self.hidden == Some(*id)
                    && self.held_frames.iter().any(|(held, _)| held == mount)
                {
                    // The viewer's own weapon is drawn by the held view
                    // ([`Self::place_held`], at `held_frame`): the pose it gave the body is
                    // reported with it, the eye as the body is drawn. The fit is the wearer's,
                    // from the group that posed it (this row poses nothing: a weapon's group
                    // has no skinned item).
                    if let (Some(report), Some(frame)) = (held_now.get(id), held_frame)
                        && let Some(e) = world.and_then(|w| w.entity(*id))
                        && let Some((body, fit)) = bodies_posed
                            .get(id)
                            .and_then(|&wi| characters.get(wi))
                            .and_then(|wearer| {
                                wearer
                                    .ids
                                    .iter()
                                    .position(|&w| w == *id)
                                    .and_then(|own_at| wearer.posed.get(own_at))
                                    .and_then(|p| p.as_ref())
                                    .map(|p| (wearer.body, p.0))
                            })
                    {
                        let own = posed_instance(e, body, bodies.get(id));
                        holds_now.insert(
                            *id,
                            HeldPose {
                                report: hold::HoldReport {
                                    eye: (own * fit).transform_point3(report.eye),
                                    ..*report
                                },
                                weapon: frame.as_mat4(),
                            },
                        );
                    }
                    // Its place is the held view's, whatever pose the body is in: at the hand
                    // it would be wherever the arm reached (a stride, a turn), off the sight
                    // line.
                    continue;
                }
                let Some(e) = world.and_then(|w| w.entity(*id)) else {
                    continue;
                };
                let Some(model) = e.model() else {
                    continue;
                };
                let Some((socket, rel)) =
                    world.and_then(|w| mount_socket(w, e, mount, &self.hands))
                else {
                    continue;
                };
                let Some(joint) = sockets
                    .and_then(|s| s.get(&model.asset))
                    .and_then(|s| s.get(&socket))
                    .and_then(|s| s.joint.as_deref())
                else {
                    continue;
                };
                let Some(worn) = bodies_posed
                    .get(id)
                    .and_then(|&wi| characters.get(wi))
                    .and_then(|g| g.ids.iter().position(|&w| w == *id).map(|at| (g, at)))
                else {
                    continue;
                };
                let Some((fit, globals)) = worn.0.posed.get(worn.1).and_then(|p| p.as_ref()) else {
                    continue;
                };
                let Some(rig) = worn
                    .0
                    .model
                    .and_then(|i| built.models.get(i))
                    .and_then(|r| models.get(&r.asset))
                    .and_then(|m| m.as_ref().ok())
                    .and_then(|m| m.rig.as_ref())
                else {
                    continue;
                };
                let Some(j) = rig.skeleton.joint(joint) else {
                    continue;
                };
                // `globals` are the skeleton's, a matrix per joint; the rest pose is the
                // rig's, a matrix per node of the file.
                let rest = rig
                    .skeleton
                    .node(Some(j))
                    .and_then(|node| rig.skeleton.rig.rest_space().get(node).copied())
                    .unwrap_or(Mat4::IDENTITY);
                let moved = globals.get(j).copied().unwrap_or(Mat4::IDENTITY) * rest.inverse();
                // Over a switch the model in the hands is lowered, on a bone socket as on
                // any other.
                let hands = hands_of(&self.hands, e);
                let lower = if mount.slot() == Some(hands.held()) {
                    hands.lower()
                } else {
                    0.0
                };
                // The wearer's instance and body, not the item's own group's: the item is placed
                // by the wearer's pose.
                let own = posed_instance(e, worn.0.body, bodies.get(id));
                // What is held in the right hand is held by its grip: the weapon's
                // `socket_grip_r`, when it has one, is in the fist.
                let grip_inv = if joint == hold::RIGHT_HAND {
                    weapon_asset(e, mount)
                        .and_then(|asset| sockets.and_then(|s| s.get(asset)))
                        .and_then(|s| s.get(hold::GRIP_SOCKET))
                        .map_or(DMat4::IDENTITY, |s| held::socket_frame(s).inverse())
                } else {
                    DMat4::IDENTITY
                };
                let frame = ((own * fit * moved).as_dmat4() * held::lowered(rel, lower) * grip_inv)
                    .as_mat4();
                // The viewer's own rigid gear in the picture of a magnified sight: out of it,
                // a point at the eye, as its body is ([`crate::scope::ScopeFrame::magnified`]).
                let frame = match out_of_view {
                    Some(out_of_view) if self.hidden == Some(*id) => out_of_view,
                    _ => frame,
                };
                if let Some(report) = held_now.get(id)
                    && joint == hold::RIGHT_HAND
                {
                    holds_now.insert(
                        *id,
                        HeldPose {
                            // The eye as the body is drawn: with its place and fit.
                            report: hold::HoldReport {
                                eye: (own * fit).transform_point3(report.eye),
                                ..*report
                            },
                            weapon: frame,
                        },
                    );
                }
                if let Some(worn) = mount.worn() {
                    gear_now.insert((*id, worn), frame);
                }
                let Some(listed) = group.listed_at(at) else {
                    continue;
                };
                for item in &group.items {
                    if let Some(index) = item.order.get(listed) {
                        door::set_instance(renderer, &count, item.item, *index as usize, frame);
                    }
                }
                bone_frames.push((group_index, listed, frame));
            }
        }
        *bone_drawn = bone_frames
            .iter()
            .map(|(group, listed, frame)| ((*group, *listed), *frame))
            .collect();
        let mut restore = Vec::new();
        for (group, listed, frame) in bone_frames {
            if let Some(instance) = characters
                .get_mut(group)
                .and_then(|group| group.instances.get_mut(listed))
            {
                restore.push((group, listed, *instance));
                *instance = frame;
            }
        }
        for (group, item, order) in gear_orders {
            if let Some(item) = characters
                .get_mut(group)
                .and_then(|group| group.items.get_mut(item))
            {
                item.order = order;
            }
        }
        for group in &mut characters {
            group.resend = false;
            group.as_move = false;
        }
        built.characters = characters;
        raised.retain(|id, _| held_now.contains_key(id));
        // A character gone from the picture takes its carry and its drag with it.
        carrying.retain(|id, _| bodies.contains_key(id));
        dragging.retain(|id, _| bodies.contains_key(id));
        recent_reloads.retain(|id, last| last.is_some() && bodies.contains_key(id));
        *reloaded = held_now
            .iter()
            .filter_map(|(id, report)| Some((*id, report.reloaded?)))
            .collect();
        // What is kept of a character down and alive, and of one getting up, goes with the
        // character.
        lying.retain(|id, _| world.and_then(|w| w.entity(*id)).is_some());
        rising.retain(|id, _| world.and_then(|w| w.entity(*id)).is_some());
        fallen_poses.retain(|id, _| world.and_then(|w| w.entity(*id)).is_some());
        *holds = holds_now;
        *elbows = elbows_now;
        *wrists = wrists_now;
        *lying_hidden = lying_hidden_now_map;
        *gear = gear_now;
        for note in notes {
            if !self.problems.contains(&note) {
                self.problems.push(note);
            }
        }
        if let Some(e) = self.renderer.take_palette_error() {
            let line = format!(
                "skinned characters could not be given their joint palettes and are not drawn \
                 until there is room: {e}"
            );
            if !self.problems.contains(&line) {
                self.problems.push(line);
            }
        }
        if let Some(e) = refused {
            let line = format!(
                "a character's joint palette was refused, so its body is drawn as it was last \
                 posed: {e}"
            );
            if !self.problems.contains(&line) {
                self.problems.push(line);
            }
        }
        restore
    }

    fn restore_bone_frames(&mut self, frames: Vec<(usize, usize, Mat4)>) {
        for (group, listed, frame) in frames {
            if let Some(instance) = self
                .built
                .characters
                .get_mut(group)
                .and_then(|group| group.instances.get_mut(listed))
            {
                *instance = frame;
            }
        }
    }

    /// A launcher's shot, as the simulation reports it: from `at_s` on the clock every model
    /// of `entity` that has a clip for the shot plays it (its own model and its attachments;
    /// `fire`, `reload_empty` or `reload`, `dry`, `selector_<mode>` for a change of fire mode,
    /// as [`Clip::name`] chooses), a shot kicks what fired it ([`Self::recoil_deg`]) and
    /// lights a muzzle flash: at the muzzle of the weapon a character holds, as it is drawn,
    /// and at `muzzle` for anything else and for a weapon whose muzzle is not known. When
    /// `entity` is the hidden character of a view through its eyes its flash is small, and
    /// with no muzzle known its light alone. Nothing changes for a model without the clip.
    /// With `cycle`, the launcher's numbers, the clip is fitted to the simulation's duration
    /// ([`playback::fit`]): a shot's cycle ends at `rate_s`, a reload at `reload_s`; without
    /// it plays as authored. The frames from `at_s` on show it until the clip ends, and a
    /// picture at `at_s` shows the same as a live frame then.
    pub fn shot(
        &mut self,
        entity: EntityId,
        shot: Shot,
        at_s: f64,
        muzzle: [f64; 3],
        cycle: Option<Cycle>,
    ) {
        self.shot_by(entity, shot, at_s, muzzle, cycle, false);
    }

    /// [`Self::shot`] of the mount of the vehicle's seat `entity` sits on: `muzzle` is the
    /// mount's, and its flash shows there in every view, also through the eyes of `entity`,
    /// whatever weapon it holds or none. What `entity` holds plays no clip and is not kicked;
    /// its view springs ([`Self::recoil_deg`]).
    pub fn mount_shot(
        &mut self,
        entity: EntityId,
        shot: Shot,
        at_s: f64,
        muzzle: [f64; 3],
        cycle: Option<Cycle>,
    ) {
        self.shot_by(entity, shot, at_s, muzzle, cycle, true);
    }

    /// Both of them.
    fn shot_by(
        &mut self,
        entity: EntityId,
        shot: Shot,
        at_s: f64,
        muzzle: [f64; 3],
        cycle: Option<Cycle>,
        mount: bool,
    ) {
        if !at_s.is_finite() || !muzzle.iter().all(|v| v.is_finite()) {
            return;
        }
        // A mount's shot is not one of the weapon its gunner holds: no clip of that plays.
        if !mount {
            self.play(Play {
                entity,
                clip: Clip::of(shot),
                start_s: at_s,
                fit_s: shot.fit(cycle),
                looped: false,
            });
        }
        if shot == Shot::Fire {
            if mount {
                self.playback.mount_recoil(entity, at_s);
            } else {
                self.playback.recoil(entity, at_s);
            }
            let mut flash = playback::Flash::muzzle(at_s, muzzle).of_shot(entity);
            // The flash of a held weapon shows at its muzzle, wherever the weapon is drawn
            // then; a mount's at the mount's.
            flash.held = Some(entity);
            flash.mount = mount;
            self.playback.flash(flash);
        }
    }

    /// Starts `play` on the renderer's clock: a clip by any name ([`Clip::named`]), from its
    /// `start_s`, fitted to `fit_s` or as authored. Every model of the entity that has the
    /// clip plays it; a model without it plays nothing, and the play is forgotten once no
    /// model of the entity has it. `false` when [`playback::MAX_PLAYS`] play already and none
    /// is replaced. [`Self::shot`] starts a play this way for what a launcher did.
    pub fn play(&mut self, play: Play) -> bool {
        if !play.start_s.is_finite() {
            return false;
        }
        self.playback.play(play)
    }

    /// How many degrees up the latest shot of `entity` holds a camera at `time_s`: what a
    /// first-person view adds to its pitch. It springs back to 0 within half a second.
    pub fn recoil_deg(&self, entity: EntityId, time_s: f64) -> f64 {
        self.playback.recoil_deg(entity, time_s)
    }

    /// What plays now and what is kept of it, for tests and for a host that says it.
    pub fn playback(&self) -> &Playback {
        &self.playback
    }

    /// [`Self::playback`] to change: a looped play, which the window's shots never start. For
    /// measurements.
    pub fn playback_mut_for_test(&mut self) -> &mut Playback {
        &mut self.playback
    }

    /// Puts what the hidden character carries where it holds it, for a view through its
    /// eyes told how ([`Self::set_held`]): the model of the slot in its hands, or (for a
    /// weapon mounted on its model) every attachment of that character, is drawn on the frame
    /// of its weapon relative to the eye ([`held::root_frame`]: turned with the look, at the
    /// hip or aimed, the bob and the lag of the motion), kicked by its latest shot as a
    /// whole. The frames are kept where the lists have them, so a clip's or a kick's own
    /// posing starts from there and the next sync moves everything back should the view
    /// change. Nothing to do when nothing is carried: what it shows then stays where the body
    /// would be, as [`Self::move_characters`] put it.
    fn place_held(&mut self, camera: &Camera, time_s: f64) {
        self.held_groups.clear();
        self.held_lens_frame = None;
        self.held_out.clear();
        // Nothing held from here on: the muzzle of what was held the frame before is not
        // where a flash of this frame shows.
        self.held_muzzle = None;
        self.held_frame = None;
        // Nor looked through: the eyepiece of a lens is the view's own that looks through it
        // ([`Self::scope_frame`]), never the one the frame or picture before looked through.
        self.scope = None;
        let eye = DVec3::from_array(camera.position);
        let ahead = DVec3::from_array(camera.target) - eye;
        self.view_pitch_deg = ahead.y.patan2(ahead.x.phypot(ahead.z)).to_degrees() as f32;
        let Some(mut held) = self.held else {
            return;
        };
        let Some(hidden) = self.hidden else {
            return;
        };
        // Over a switch the weapon in the hands is lowered too, beside a vault's lowering:
        // dropped about its own origin, as the third person's is.
        if let Some(hands) = self.hands.get(&hidden) {
            held.switching = held.switching.max(hands.lower());
        }
        let Some(carried) = self.carried.clone() else {
            return;
        };
        self.view_eye = eye;
        // Aimed on the sight that is there: an optic's lens, else the weapon's own.
        let sight = gamecraft_world::held::Hold {
            sight_m: carried.sight_m,
            ..carried.hold
        };
        let Some(root) = held::root_frame(eye, ahead, held, &sight) else {
            return;
        };
        // The eyepiece of a telescopic or a magnified sight the eye is on the line of, if
        // any: what is looked through is not drawn ([`Self::scope_frame`]), and through one
        // that magnifies nothing of the viewer's weapon is: the picture is the lens's alone.
        self.scope = self.scope_frame(&carried, camera, eye, root);
        let looking_through = self.scope.is_some();
        let own_out = self.scope.as_ref().is_some_and(|scope| scope.magnified);
        let out_of_view = crate::scope::left_out(eye.as_vec3());
        let (pitch, back) = self.playback.recoil_of(hidden, time_s);
        let kick = Mat4::from_rotation_x(deg_to_rad(pitch) as f32)
            * Mat4::from_translation(Vec3::new(0.0, 0.0, back as f32));
        // The muzzle on the frame the weapon is drawn on below: the weapon's own frame on the
        // body's model, then the kick of the latest shot (the flash of that shot is lit while
        // it still holds the weapon up).
        let weapon_frame = self
            .held_frames
            .iter()
            .find(|(m, _)| *m == carried.weapon)
            .map_or(DMat4::IDENTITY, |(_, f)| *f);
        let kick_d = DMat4::from_rotation_x(deg_to_rad(pitch))
            * DMat4::from_translation(DVec3::new(0.0, 0.0, back));
        self.held_muzzle = carried.muzzle_m.map(|m| {
            (root * weapon_frame * kick_d)
                .transform_point3(DVec3::from_array(m))
                .to_array()
        });
        // What the hidden character shows on its weapon, each by where it sits on it: the
        // weapon itself (the slot in its hands, or the mount on its body), and what is mounted
        // on a mounted one.
        let held_frames = &self.held_frames;
        let left_out: Option<&Mount> = looking_through
            .then_some(&carried)
            .and_then(|carried| carried.lens_model.as_ref());
        let moved: Vec<(usize, usize, Mat4, Option<Mat4>, bool)> = self
            .built
            .characters
            .iter()
            .enumerate()
            .flat_map(|(g, group)| {
                group
                    .ids
                    .iter()
                    .zip(&group.mounts)
                    .enumerate()
                    .filter(|(_, (id, mount))| **id == hidden && !mount.is_own())
                    .filter_map(move |(at, (_, mount))| {
                        let frame = held_frames
                            .iter()
                            .find(|(m, _)| m == mount)
                            .map(|(_, f)| *f)?;
                        let plain = (root * frame).as_mat4() * kick;
                        // The optic looked through is out of the picture, and through a
                        // magnified one the whole weapon is with it: drawn into a point at
                        // the eye ([`crate::scope::left_out`]). Where the optic would be is
                        // kept for its dot.
                        let optic = looking_through && left_out == Some(mount);
                        let matrix = if own_out || optic { out_of_view } else { plain };
                        Some((
                            g,
                            group.listed_at(at)?,
                            matrix,
                            optic.then_some(plain),
                            matrix != plain,
                        ))
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        self.held_groups = moved.iter().map(|(g, at, _, _, _)| (*g, *at)).collect();
        self.held_lens_frame = moved
            .iter()
            .find_map(|(g, at, _, optic, _)| optic.map(|plain| (*g, *at, plain)));
        self.held_out = moved
            .iter()
            .filter(|(_, _, _, _, out)| *out)
            .map(|(g, at, _, _, _)| (*g, *at))
            .collect();
        // Where the weapon itself was placed, for the parts that come loose from it and for
        // its flash: only when something was placed on the held frame. A magnified sight
        // leaves the weapon out of the picture; the frame is where it is held all the same.
        self.held_frame = (!moved.is_empty()).then_some(root * weapon_frame * kick_d);
        let Self {
            renderer,
            built,
            posed,
            instance_lists,
            ..
        } = self;
        for (g, at, matrix, _, _) in moved {
            let Some(group) = built.characters.get_mut(g) else {
                continue;
            };
            for item in &group.items {
                if let Some(index) = item.order.get(at) {
                    door::set_instance(
                        renderer,
                        instance_lists,
                        item.item,
                        *index as usize,
                        matrix,
                    );
                    // Placed afresh: a pose of the frame before has nothing to put back.
                    posed.retain(|(moved, old_index, _)| {
                        *moved != item.item || *old_index != *index
                    });
                }
            }
            if let Some(slot) = group.instances.get_mut(at) {
                *slot = matrix;
            }
            if let Some(row) = group.model.and_then(|i| built.models.get_mut(i))
                && let Some(slot) = row.instances.get_mut(at)
            {
                *slot = matrix;
            }
        }
    }

    /// The eyepiece of the sight of `carried` the eye looks through, for a weapon drawn on
    /// `root` ([`held::root_frame`]) and a camera at `eye`: a lens that is telescopic
    /// ([`Lens::is_telescopic`]) or magnified ([`held::lens_magnifies`], over the engine's
    /// first-person field, as the reticle image's size is) whose sight point is on the view's
    /// axis ([`held::eye_at_the_eyepiece`]); `None` for anything else. A lens that magnifies
    /// makes the frame [`ScopeFrame::magnified`]: the viewer's own weapon, hands and body are
    /// left out of the picture.
    fn scope_frame(
        &self,
        carried: &Carried,
        camera: &Camera,
        eye: DVec3,
        root: DMat4,
    ) -> Option<ScopeFrame> {
        let magnifies = |lens: &gamecraft_world::held::Lens| {
            held::lens_magnifies(Some(lens), crate::camera::FIRST_PERSON_FOV_DEG)
        };
        let lens = carried
            .lens
            .as_ref()
            .filter(|lens| lens.is_telescopic() || magnifies(lens))?;
        let forward = DVec3::from_array(camera.target) - eye;
        if !held::eye_at_the_eyepiece(eye, forward, root, carried.sight_m) {
            return None;
        }
        let sight = root.transform_point3(DVec3::from_array(carried.sight_m)) - eye;
        let sight = sight.try_normalize()?;
        Some(ScopeFrame {
            lens: lens.clone(),
            eye_relief_m: carried.hold.eye_relief_m,
            camera: *camera,
            sight,
            magnified: magnifies(lens),
        })
    }

    /// Puts back every instance a play or a kick moved at the frame before.
    fn restore_poses(&mut self) {
        for (item, index, rest) in std::mem::take(&mut self.posed) {
            door::set_instance(
                &mut self.renderer,
                &self.instance_lists,
                item,
                index as usize,
                rest,
            );
            // The rest is written over it: what the posing of the parts held of that place
            // is no longer what the renderer holds ([`part_poses`]).
            self.part_poses.forget((item.index(), index));
        }
    }

    /// Moves instances of the plays that show at `time_s` and of the kicks then: the parts that move with an
    /// animated node by the clips, from where they stand `time_s` after each start (fitted to
    /// the simulation's duration, [`playback::fit`], and looping where the host or the file
    /// says so), and what fired a shot by its kick. On a node that more than one play keys
    /// the plays are stacked, oldest first, and a play that starts over another blends in
    /// from the pose that showed ([`playback::nodes`]; `docs/design/clips.md`, *Looping clips
    /// and blends*); the clip a model autoplays is under them all, from the start of the
    /// clock. A clip that has not started, or that no model of the entity has, draws nothing;
    /// a play whose every clip is over is forgotten, unless a loop under it is still blending
    /// back from its last pose ([`playback::wanted`]).
    fn pose(&mut self, time_s: f64) {
        let Self {
            renderer,
            built,
            models,
            playback,
            posed,
            part_poses,
            held,
            hands,
            last_world,
            instance_lists,
            ..
        } = self;
        // What the plays pose is put on the list of what the next frame puts back, and
        // tells the record of the posed parts ([`part_poses::PutBack`]).
        let mut put_back = part_poses::PutBack {
            list: posed,
            parts: part_poses,
        };
        // The plays by entity, in the order of the list.
        let mut of_entity: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        for (pi, play) in playback.plays().iter().enumerate() {
            of_entity.entry(play.entity).or_default().push(pi);
        }
        let mut ended = Vec::new();
        for (entity, pis) in &of_entity {
            // Which of the entity's plays show in some row of it.
            let mut shows = vec![false; pis.len()];
            for row in built.rows_of(
                *entity,
                true,
                true,
                picture_slot(last_world.as_ref(), hands, *entity),
            ) {
                let Some(Ok(m)) = models.get(row.asset) else {
                    continue;
                };
                let Some(animation) = &m.animation else {
                    continue;
                };
                // The row's plays, each with its place among the entity's (`None` for the
                // model's autoplay clip, which is first and under them all), oldest first.
                let mut plays: Vec<(NodePlay, Option<usize>)> = Vec::new();
                if let Some(autoplay) = NodePlay::autoplay(animation) {
                    plays.push((autoplay, None));
                }
                for (at, &pi) in pis.iter().enumerate() {
                    let Some(play) = playback.plays().get(pi) else {
                        continue;
                    };
                    let name = play.clip.name(|n| animation.clip(n).is_some());
                    let Some(clip) = animation.clip(name) else {
                        continue;
                    };
                    plays.push((NodePlay::of(animation, clip, play), Some(at)));
                }
                if plays.iter().all(|(_, of)| of.is_none()) {
                    continue;
                }
                plays.sort_by(|a, b| a.0.start_s.total_cmp(&b.0.start_s));
                let sorted: Vec<NodePlay> = plays.iter().map(|(play, _)| *play).collect();
                let locals = playback::nodes(&animation.rig, &sorted, time_s);
                let space = animation.rig.space(&locals);
                pose_row_in_space(
                    renderer,
                    instance_lists,
                    row,
                    &m.movers,
                    &space,
                    &mut put_back,
                );
                for (k, (_, of)) in plays.iter().enumerate() {
                    if let Some(at) = of
                        && playback::wanted(&sorted, k, time_s)
                        && let Some(shown) = shows.get_mut(*at)
                    {
                        *shown = true;
                    }
                }
            }
            for (shown, &pi) in shows.iter().zip(pis) {
                if !shown {
                    ended.push(pi);
                }
            }
        }
        for pi in ended.into_iter().rev() {
            playback.remove_play(pi);
        }
        for recoil in playback.recoils() {
            let (pitch, back) = playback::recoil_offset(time_s - recoil.start_s);
            if pitch == 0.0 && back == 0.0 {
                continue;
            }
            let kick = Mat4::from_rotation_x(deg_to_rad(pitch) as f32)
                * Mat4::from_translation(Vec3::new(0.0, 0.0, back as f32));
            // A weapon held in the first person is kicked whole, at its root
            // ([`Self::place_held`]): its moving parts do not get the kick again.
            for row in built.rows_of(
                recoil.entity,
                false,
                held.is_none(),
                picture_slot(last_world.as_ref(), hands, recoil.entity),
            ) {
                let movers: &[Mover] = match models.get(row.asset) {
                    Some(Ok(m)) => &m.movers,
                    _ => &[],
                };
                pose_row(
                    renderer,
                    instance_lists,
                    row,
                    movers,
                    None,
                    Some(kick),
                    &mut put_back,
                );
            }
        }
        for group in &built.characters {
            let Some(row) = group.model.and_then(|i| built.models.get(i)) else {
                continue;
            };
            let Some(Ok(model)) = models.get(&row.asset) else {
                continue;
            };
            let Some(animation) = &model.animation else {
                continue;
            };
            for (at, (id, mount)) in group.ids.iter().zip(&group.mounts).enumerate() {
                let Some(switch) = hands.get(id).and_then(|hands| hands.switching) else {
                    continue;
                };
                if mount.slot() != Some(switch.held()) || !switch.progress.is_finite() {
                    continue;
                }
                let (name, phase) = switch_clip(switch);
                let Some(clip) = animation.clip(name).and_then(|i| animation.clips.get(i)) else {
                    continue;
                };
                let Some(at) = group.listed_at(at) else {
                    continue;
                };
                pose_row(
                    renderer,
                    instance_lists,
                    RowRef {
                        asset: &row.asset,
                        items: &group.items,
                        instances: &group.instances,
                        at,
                        slot: mount.slot(),
                    },
                    &model.movers,
                    Some((
                        &animation.rig,
                        clip,
                        f64::from(clip.duration) * phase,
                        false,
                    )),
                    None,
                    &mut put_back,
                );
            }
        }
        // What the simulation holds and what is out in the world win over the plays, except
        // a part a play is moving at this time: its clip shows until it is over.
        self.reload_rows();
        self.hold_parts(time_s);
        self.hide_out();
        self.place_loose();
        let wheels_clock = Instant::now();
        self.place_wheels();
        self.pose_timings.wheels_ms = elapsed_ms(wheels_clock);
    }

    /// Places the wheels of every vehicle before the frame or the picture: as the simulation
    /// last said of them ([`Self::set_wheels`]), else as the document has them. A wheel whose
    /// model has the node for it (`wheel_<i>`) is that node with everything under it, moved
    /// in the entity's own row as a clip moves a door's node: where the wheel is, turned by
    /// its steer and spun by its rolling, at the level of detail of the rest of the vehicle;
    /// its hub (`hub_<i>`) is turned with it and not spun. A part under both goes with the
    /// nearer one. A part is written where it is only when its place differs from what the
    /// renderer holds ([`part_poses`]): nothing puts it back, so a parked vehicle is written
    /// nowhere; of a part at its rest nothing is held, so what a play posed over it in the
    /// frame stays; and what is held and has no place now goes back to its rest, once. A
    /// wheel without a node is a plain cylinder, unless the model has the node and cannot part
    /// with it: then what it draws at rest stays. The ring mounts of the seats, their `ring`
    /// and `cradle` nodes, and the steering wheels the seats name are moved the same way
    /// (`crate::mounts`).
    fn place_wheels(&mut self) {
        let Some(world) = self.last_world.take() else {
            return;
        };
        let count = self.instance_lists.clone();
        // From now on, what is held and is not placed before the end of the frame goes back
        // to its rest there.
        self.part_poses.begin_frame();
        // The vehicles of the world: those the syncs know of ([`update_vehicles`]), looked up
        // one by one; the world walked only when no sync listed them.
        let vehicles: Vec<&Entity> = match &self.vehicles {
            Some(ids) => ids.iter().filter_map(|id| world.entity(*id)).collect(),
            None => world.entities().filter(|e| e.vehicle().is_some()).collect(),
        };
        let vehicles_of = || vehicles.iter().copied();
        let wheeled: Vec<_> = vehicles_of()
            .filter_map(crate::wheels::vehicle_of)
            .collect();
        let mounted: Vec<_> = vehicles_of()
            .filter_map(crate::mounts::vehicle_of)
            .collect();
        let Self {
            renderer,
            built,
            wheels,
            mounts,
            hands,
            ..
        } = self;
        let mut cylinders: Vec<Mat4> = Vec::new();
        // Per vehicle whose model has a node the simulation moves: the model's carrier, and
        // where each of its nodes puts what hangs under it, the world from model space.
        let mut moved: BTreeMap<EntityId, (&Carrier, Vec<Option<DMat4>>)> = BTreeMap::new();
        let carriers = &built.carriers;
        let carrier_of = |model: Option<&Model>| {
            let asset = &model?.asset;
            carriers.iter().find(|carrier| carrier.asset == *asset)
        };
        for vehicle in wheeled {
            let Some(e) = world.entity(vehicle.entity) else {
                continue;
            };
            let poses = wheels.get(&vehicle.entity);
            let carrier = carrier_of(vehicle.model.as_ref());
            let size = vehicle
                .model
                .as_ref()
                .map_or([1.0; 3], |m| model_size(e, m));
            let mut places = vec![None; carrier.map_or(0, |c| c.nodes.len())];
            for (index, wheel) in vehicle.wheels.iter().enumerate() {
                let pose = poses
                    .and_then(|p| p.get(index).copied())
                    .unwrap_or_else(|| WheelPose::at_rest(wheel))
                    .settled(wheel);
                let mut place = |name: &str, frame: DMat4| {
                    let Some((at, node)) = carrier.and_then(|c| c.node(name)) else {
                        return false;
                    };
                    if let Some(slot) = places.get_mut(at) {
                        *slot = Some(crate::wheels::node_frame(
                            e,
                            frame,
                            size,
                            node.from_node,
                            node.axes,
                        ));
                    }
                    true
                };
                place(
                    &gamecraft_world::vehicle_nodes::hub_node(index),
                    crate::wheels::hub_frame(wheel, &pose),
                );
                let has_node = place(
                    &gamecraft_world::vehicle_nodes::wheel_node(index),
                    crate::wheels::wheel_frame(wheel, &pose),
                );
                if !has_node {
                    cylinders.push(crate::wheels::cylinder_frame(e, wheel, &pose).as_mat4());
                }
            }
            if let Some(carrier) = carrier {
                moved.insert(vehicle.entity, (carrier, places));
            }
        }
        // The steering wheels the seats name, turned with the wheels they steer: about their
        // own axis, as the hands on them go ([`gamecraft_world::SteeringWheel`]); a turn in the
        // entity's own frame, as a mount's below.
        for e in vehicles {
            let (Some(vehicle), Some(model)) = (e.vehicle(), e.visible_model()) else {
                continue;
            };
            let named = steering_nodes(vehicle);
            if named.is_empty() {
                continue;
            }
            let Some(carrier) = carrier_of(Some(model)) else {
                continue;
            };
            let steer_deg = vehicle
                .wheels
                .iter()
                .position(|w| w.steer)
                .and_then(|index| wheels.get(&e.id)?.get(index))
                .map_or(0.0, |pose| pose.steer_deg);
            let (_, places) = moved
                .entry(e.id)
                .or_insert_with(|| (carrier, vec![None; carrier.nodes.len()]));
            let scale = DMat4::from_scale(DVec3::from_array(model_size(e, model)));
            for (wheel, node) in named {
                if let Some((at, _)) = carrier.node(node)
                    && let Some(slot) = places.get_mut(at)
                {
                    let deg = wheel.turned_deg(steer_deg, vehicle.max_steer_deg);
                    let turn = steering_frame(wheel, deg);
                    *slot = Some(crate::wheels::entity_frame(e) * turn * scale);
                }
            }
        }
        // The ring mounts of the seats, turned as the simulation has them: a turn in the
        // entity's own frame, so at its rest a mount is where the row has it.
        for vehicle in mounted {
            let (Some(e), Some(model)) = (world.entity(vehicle.entity), &vehicle.model) else {
                continue;
            };
            let Some(carrier) = carrier_of(Some(model)) else {
                continue;
            };
            let (_, places) = moved
                .entry(vehicle.entity)
                .or_insert_with(|| (carrier, vec![None; carrier.nodes.len()]));
            let scale = DMat4::from_scale(DVec3::from_array(model_size(e, model)));
            for (index, mount) in vehicle.mounts.iter().enumerate() {
                let pose = mounts
                    .get(&vehicle.entity)
                    .and_then(|p| p.get(index).copied())
                    .unwrap_or(MountPose::AT_REST)
                    .sane();
                for (name, turn) in [
                    (&mount.ring, crate::mounts::ring_frame(mount, &pose)),
                    (&mount.cradle, crate::mounts::cradle_frame(mount, &pose)),
                ] {
                    if let Some((at, _)) = carrier.node(name)
                        && let Some(slot) = places.get_mut(at)
                    {
                        *slot = Some(crate::wheels::entity_frame(e) * turn * scale);
                    }
                }
            }
        }
        // Every part of the vehicle's own row goes with the nearest node over it that moves.
        for (entity, (carrier, places)) in &moved {
            for row in built.rows_of(
                *entity,
                true,
                true,
                picture_slot(Some(&world), hands, *entity),
            ) {
                if row.asset != carrier.asset {
                    continue;
                }
                for item in row.items {
                    let Some(now) = item
                        .mover
                        .and_then(|mover| carrier.under.get(&mover))
                        .and_then(|over| {
                            over.iter()
                                .find_map(|&at| places.get(at).copied().flatten())
                        })
                        .map(|place| place.as_mat4())
                        .filter(|place| place.is_finite())
                    else {
                        continue;
                    };
                    let (Some(&index), Some(&rest)) =
                        (item.order.get(row.at), row.instances.get(row.at))
                    else {
                        continue;
                    };
                    let place = (item.item.index(), index);
                    // Where the renderer holds it is where it stands: the pose the posing
                    // wrote there last, or its rest while nothing is held (what a play posed
                    // over a part at its rest stays). A play that wrote over a held part, or
                    // the frame's putting back, forgot it: it is written again here.
                    if self.part_poses.holds(place, &now, &rest) {
                        self.part_poses.placed(place);
                        continue;
                    }
                    door::set_instance(renderer, &count, item.item, index as usize, now);
                    count.writes.fetch_add(1, Ordering::Relaxed);
                    self.part_poses.written(place, item.item, index, now, &rest);
                }
            }
        }
        // What is held and was not placed in this frame, its vehicle having no place for it
        // now, goes back to its rest, once, and is forgotten.
        for (_, held) in self.part_poses.end_frame() {
            door::set_instance(renderer, &count, held.item, held.index as usize, held.rest);
            count.writes.fetch_add(1, Ordering::Relaxed);
        }
        // The cylinders: one item, every wheel without a node.
        let wanted = if cylinders.is_empty() {
            &[][..]
        } else {
            &cylinders
        };
        // A wheel that turned or rolled on is written where it is in its item's list; the
        // list is given whole when the wheels are others or one left its ground cell
        // ([`move_models::place_list`]).
        if let Some(item) = &mut built.wheel_cylinders {
            move_models::place_list(&count, renderer, item.item, &mut item.instances, wanted);
        }
        self.last_world = Some(world);
    }

    /// Plays the reloads under way ([`Self::set_reloads`]) on the weapon's own model: a file
    /// with a clip for it plays the clip from where the reload is, fitted to the reload's time
    /// as a shot's clip is to its cycle ([`playback::fit`]); a file without one has its
    /// magazine and its charging handle moved by the procedural sequence ([`crate::reload`]).
    fn reload_rows(&mut self) {
        if self.reloads.is_empty() {
            return;
        }
        let Self {
            renderer,
            built,
            models,
            playback: _,
            posed,
            part_poses,
            reloads,
            reloaded,
            reload_offsets,
            hands,
            last_world,
            instance_lists,
            ..
        } = self;
        let mut put_back = part_poses::PutBack {
            list: posed,
            parts: part_poses,
        };
        reload_offsets.clear();
        for (entity, reload) in reloads {
            // What the body's own clip has the parts do, when it plays the reload.
            let by_body = reloaded.get(entity);
            for row in built.rows_of(
                *entity,
                true,
                true,
                picture_slot(last_world.as_ref(), hands, *entity),
            ) {
                let Some(Ok(m)) = models.get(row.asset) else {
                    continue;
                };
                let Some(animation) = &m.animation else {
                    continue;
                };
                let has = |name: &str| animation.clip(name).is_some();
                match crate::reload::clip_name(reload.empty, has) {
                    Some(name) => {
                        let Some(clip) = animation.clip(name).and_then(|i| animation.clips.get(i))
                        else {
                            continue;
                        };
                        let fit = playback::fit(f64::from(clip.duration), Some(reload.total_s));
                        let since = reload.done * reload.total_s;
                        // In step with the body's clip: at the same share of the reload.
                        let at = match by_body {
                            Some(body) => body.done * f64::from(clip.duration),
                            None => fit.clip_time(since),
                        };
                        if since.is_finite() && since >= 0.0 {
                            pose_row(
                                renderer,
                                instance_lists,
                                row,
                                &m.movers,
                                Some((&animation.rig, clip, at, false)),
                                None,
                                &mut put_back,
                            );
                        }
                    }
                    None => {
                        let magazine = magazine_node(last_world.as_ref(), *entity);
                        let [out, pulled] = match by_body.and_then(|body| body.parts) {
                            Some(parts) => [parts.magazine, parts.handle],
                            None => {
                                let phase =
                                    crate::reload::pose_at(reload.done as f32, reload.empty);
                                [phase.magazine_offset(), phase.handle_offset()]
                                    .map(Mat4::from_translation)
                            }
                        };
                        for (base, moved) in [
                            (magazine.as_str(), out),
                            (crate::reload::HANDLE_NODE, pulled),
                        ] {
                            let Some(node) = animation.node_of(base) else {
                                continue;
                            };
                            if pose_row_node(
                                renderer,
                                instance_lists,
                                row,
                                node,
                                moved,
                                &mut put_back,
                            ) {
                                reload_offsets
                                    .insert((*entity, base.to_owned()), moved.w_axis.truncate());
                            }
                        }
                    }
                }
            }
        }
    }

    /// Puts every held part of a launcher's model at the last pose of its state's clip
    /// ([`Self::set_held_parts`]): the items that move with the part's node, or with a node
    /// under it, and no other, so a play that moves the rest of the model stands. A state
    /// without a clip, a clip the model has not or a node the file has not draws as it did.
    /// While a play live at `time_s` moves the part's node ([`playing_node`]) the play shows
    /// it: the selector lever turns with its clip, and the state holds it from the clip's end.
    fn hold_parts(&mut self, time_s: f64) {
        if self.held_parts.is_empty() {
            return;
        }
        let Self {
            renderer,
            built,
            models,
            playback,
            posed,
            part_poses,
            held_parts,
            hands,
            last_world,
            instance_lists,
            ..
        } = self;
        let mut put_back = part_poses::PutBack {
            list: posed,
            parts: part_poses,
        };
        for (entity, parts) in held_parts {
            for row in built.rows_of(
                *entity,
                true,
                true,
                picture_slot(last_world.as_ref(), hands, *entity),
            ) {
                let Some(Ok(m)) = models.get(row.asset) else {
                    continue;
                };
                let Some(animation) = &m.animation else {
                    continue;
                };
                for part in &*parts {
                    let Some(name) = part.clip.as_deref() else {
                        continue;
                    };
                    let Some(clip) = animation.clip(name).and_then(|c| animation.clips.get(c))
                    else {
                        continue;
                    };
                    let Some(node) = animation.node_of(&part.node) else {
                        continue;
                    };
                    let switch_play = row.slot.and_then(|slot| {
                        hands
                            .get(entity)
                            .and_then(|hands| hands.switching)
                            .filter(|switch| switch.progress.is_finite() && switch.held() == slot)
                            .and_then(|switch| {
                                let (name, phase) = switch_clip(switch);
                                animation
                                    .clip(name)
                                    .and_then(|i| animation.clips.get(i))
                                    .map(|clip| (clip, phase))
                            })
                    });
                    let switching_node = switch_play
                        .is_some_and(|(clip, _)| clip.channels.iter().any(|ch| ch.node == node));
                    if switching_node || playing_node(playback, *entity, animation, node, time_s) {
                        continue;
                    }
                    let held =
                        keyframes::sample(&animation.rig, clip, f64::from(clip.duration), false);
                    let held = if let Some((switch, phase)) = switch_play {
                        let mut combined = keyframes::sample(
                            &animation.rig,
                            switch,
                            f64::from(switch.duration) * phase,
                            false,
                        );
                        for channel in &clip.channels {
                            if switch.channels.iter().any(|ch| ch.node == channel.node) {
                                continue;
                            }
                            let (Some(from), Some(to)) =
                                (held.get(channel.node), combined.get_mut(channel.node))
                            else {
                                continue;
                            };
                            match channel.path {
                                keyframes::Path::Translation => to.translation = from.translation,
                                keyframes::Path::Rotation => to.rotation = from.rotation,
                                keyframes::Path::Scale => to.scale = from.scale,
                            }
                        }
                        combined
                    } else {
                        held
                    };
                    let space = animation.rig.space(&held);
                    for item in row.items {
                        let Some(mover) = mover_of(m, item) else {
                            continue;
                        };
                        if mover.node != node && !mover.chain.contains(&node) {
                            continue;
                        }
                        let (Some(&index), Some(&rest)) =
                            (item.order.get(row.at), row.instances.get(row.at))
                        else {
                            continue;
                        };
                        let matrix = rest * mover.motion(&space);
                        if matrix != rest {
                            door::set_instance(
                                renderer,
                                instance_lists,
                                item.item,
                                index as usize,
                                matrix,
                            );
                            put_back.push(item.item, index, rest);
                        }
                    }
                }
            }
        }
    }

    /// Draws nothing of the nodes that are out of a launcher's model
    /// ([`Self::set_out_nodes`]): the instances of the items that move with such a node (or
    /// with a node under it) are shrunk to nothing, put back by the next frame's pose.
    fn hide_out(&mut self) {
        if self.out.is_empty() {
            return;
        }
        let Self {
            renderer,
            built,
            models,
            posed,
            part_poses,
            out,
            hands,
            last_world,
            instance_lists,
            ..
        } = self;
        let mut put_back = part_poses::PutBack {
            list: posed,
            parts: part_poses,
        };
        for (entity, nodes) in out {
            for row in built.rows_of(
                *entity,
                true,
                true,
                picture_slot(last_world.as_ref(), hands, *entity),
            ) {
                let Some(Ok(m)) = models.get(row.asset) else {
                    continue;
                };
                for item in row.items {
                    let Some(mover) = mover_of(m, item) else {
                        continue;
                    };
                    if !mover_is(m, mover, nodes) {
                        continue;
                    }
                    let (Some(&index), Some(&rest)) =
                        (item.order.get(row.at), row.instances.get(row.at))
                    else {
                        continue;
                    };
                    // Shrunk to a hundred-thousandth (a zero matrix is not affine, and the
                    // renderer refuses one): nothing a picture shows.
                    door::set_instance(
                        renderer,
                        instance_lists,
                        item.item,
                        index as usize,
                        rest * Mat4::from_scale(Vec3::splat(OUT_SCALE)),
                    );
                    put_back.push(item.item, index, rest);
                }
            }
        }
    }

    /// Gives every loose part ([`Self::set_loose_parts`]) its instance on the item that
    /// draws its node of its model: the item is made the first time a part of that node is
    /// loose, with the node's mesh at every level of detail the model draws; an item no part
    /// uses any more draws nothing until the next build frees it. Where the part is drawn is
    /// [`Self::drawn_pose`]'s: the simulation's pose, unless the view is through the eyes of
    /// the character that threw it and it is in its first moments, when it comes out of the
    /// drawn weapon's port; what was drawn is kept for [`Self::drawn_loose_parts`].
    fn place_loose(&mut self) {
        let mut groups: BTreeMap<(String, String), Vec<DMat4>> = BTreeMap::new();
        self.drawn.clear();
        let mut handed: Vec<u64> = Vec::new();
        let loose = std::mem::take(&mut self.loose);
        for part in loose.iter().take(parts::LOOSE_DRAWN_MAX) {
            let (pose, share) = self.drawn_pose(part, &mut handed);
            let (_, turn, at) = pose.to_scale_rotation_translation();
            self.drawn.push(parts::DrawnPart {
                asset: part.asset.clone(),
                node: part.node.clone(),
                id: part.thrown.as_ref().map(|t| t.id),
                position: at.to_array(),
                rotation: normalised_turn(turn).to_array(),
                handover: share,
            });
            groups
                .entry((part.asset.clone(), part.node.clone()))
                .or_default()
                .push(pose);
        }
        self.loose = loose;
        // The handovers of the parts that are gone go with them.
        self.handovers.retain(|id, _| handed.contains(id));
        for item in &mut self.loose_items {
            let used = groups.contains_key(&(item.asset.clone(), item.node.clone()));
            if !used && !item.instances.is_empty() {
                give_instances(&self.instance_lists, &mut self.renderer, item.item, &[]);
                item.instances.clear();
            }
        }
        for (asset, node) in groups.keys() {
            let made = self
                .loose_items
                .iter()
                .any(|i| &i.asset == asset && &i.node == node);
            if made {
                continue;
            }
            let mut item = self.node_item(asset, node);
            if item.is_none() {
                self.bring_part(asset, node);
                item = self.node_item(asset, node);
            }
            self.loose_items.extend(item);
        }
        for ((asset, node), frames) in groups {
            let Some(item) = self
                .loose_items
                .iter_mut()
                .find(|i| i.asset == asset && i.node == node)
            else {
                continue;
            };
            // A part's pose is a place and a turn: what its node is scaled by is put back, as
            // `from_node` takes it out.
            let from_node = if item.scale.abs_diff_eq(DVec3::ONE, 1e-5) {
                item.from_node
            } else {
                DMat4::from_scale(item.scale) * item.from_node
            };
            let instances: Vec<Mat4> = frames
                .iter()
                .map(|frame| (*frame * from_node).as_mat4())
                .collect();
            if item.instances != instances {
                give_instances(
                    &self.instance_lists,
                    &mut self.renderer,
                    item.item,
                    &instances,
                );
                item.instances = instances;
            }
        }
    }

    /// Has the model `asset` resident with its node `node` as a part of its own, for a loose
    /// part of it that [`Self::node_item`] cannot draw yet. A round's case is a model no entity shows. The build of a scene that names
    /// the round uploads it ([`upload_missing`]); one the scene does not name (the round is in a
    /// stowed magazine, or its catalog came later) is uploaded here, once, when its first case
    /// flies. A model that is drawn already, whole, is read again with the node apart by the
    /// next sync, which builds the scene for it once.
    fn bring_part(&mut self, asset: &str, node: &str) {
        match self.models.get(asset) {
            Some(Ok(m)) if !m.separable.iter().any(|n| n == node) => {
                let part = (asset.to_string(), vec![node.to_string()]);
                if !self.loose_separable.contains(&part) {
                    self.loose_separable.push(part);
                    self.synced = None;
                }
            }
            Some(_) => {}
            None => {
                let mut parts = self
                    .last_world
                    .as_ref()
                    .and_then(|world| separable_of(world, &self.held_separable).remove(asset))
                    .unwrap_or_default();
                if !parts.iter().any(|n| n == node) {
                    parts.push(node.to_string());
                }
                let made = upload_model(
                    &mut self.renderer,
                    asset,
                    &self.asset_files,
                    &mut self.model_textures,
                    &parts,
                    &self.models_ahead,
                    &mut self.images_ahead,
                );
                self.models_ahead.models.remove(asset);
                if made.is_ok() {
                    self.model_uploads += 1;
                }
                self.models.insert(asset.to_string(), made);
            }
        }
    }

    /// Where the loose part `part` is drawn, and how much of the handover is still in it: as
    /// the simulation has it, unless it is a part the hidden character threw in a view through
    /// its eyes with a weapon held; then, for its first [`parts::HANDOVER_S`], out of the port
    /// of that weapon as it is drawn ([`Self::handover_of`]), handing over to the simulated
    /// pose. The numbers of the parts a handover is kept for join `handed`.
    fn drawn_pose(&mut self, part: &parts::LoosePart, handed: &mut Vec<u64>) -> (DMat4, f64) {
        let Some(thrown) = &part.thrown else {
            return (part.frame(), 0.0);
        };
        if self.hidden != Some(thrown.entity) || self.held.is_none() {
            return (part.frame(), 0.0);
        }
        let Some(handover) = self.handover_of(thrown, handed) else {
            return (part.frame(), 0.0);
        };
        let (at, turn) = handover.pose(part.simulated(), thrown.age_s);
        (
            DMat4::from_rotation_translation(turn, at),
            parts::handover(thrown.age_s),
        )
    }

    /// The handover of a loose part the hidden character threw ([`parts::Handover`]): the one
    /// kept from the frame the part was first seen with its weapon held, else one taken now,
    /// while the part is in its first moments; `None` once the handover's time is over, when
    /// nothing is drawn on the held frame, when the drawn weapon has no such socket (it is
    /// gone, or another model than the one that threw the part), or when its port is further
    /// from the body's than [`parts::HANDOVER_MAX_M`] (not the weapon as the simulation has
    /// it: the body's frame follows its stance, so a body crouched or lying is within it). The
    /// part's number joins `handed` when a handover is kept.
    fn handover_of(
        &mut self,
        thrown: &parts::Thrown,
        handed: &mut Vec<u64>,
    ) -> Option<parts::Handover> {
        if parts::handover(thrown.age_s) <= 0.0 {
            return None;
        }
        if let Some(kept) = self.handovers.get(&thrown.id).copied() {
            handed.push(thrown.id);
            return Some(kept);
        }
        let taken = self.take_handover(thrown)?;
        self.handovers.insert(thrown.id, taken);
        handed.push(thrown.id);
        Some(taken)
    }

    /// Takes the handover of a part `thrown` now: where the socket it came out of is on the
    /// weapon as drawn this frame ([`Self::held_frame`]), against where the simulation had it
    /// at the shot. `None` when nothing is drawn on the held frame, when what the hidden
    /// character carries is not known, when its model has no such socket, or when the two
    /// ports are further apart than [`parts::HANDOVER_MAX_M`] (the simulation's weapon is
    /// carried by the body's posture, so a body crouched or lying is not).
    fn take_handover(&self, thrown: &parts::Thrown) -> Option<parts::Handover> {
        let frame = self.held_frame?;
        let world = self.last_world.as_ref()?;
        let entity = self.hidden.and_then(|id| world.entity(id))?;
        let asset = weapon_asset(entity, &self.carried.as_ref()?.weapon)?;
        let socket = world.model_sockets(asset)?.get(&thrown.socket)?;
        let (_, turn, _) = frame.to_scale_rotation_translation();
        let drawn_port = frame.transform_point3(DVec3::from_array(socket.position));
        let drawn_turn =
            normalised_turn(turn) * normalised_turn(DQuat::from_array(socket.rotation));
        parts::Handover::between(
            (drawn_port, drawn_turn),
            (
                DVec3::from_array(thrown.outlet),
                DQuat::from_array(thrown.outlet_rotation),
            ),
        )
    }

    /// The item that draws a loose part of `node` (by base name) of the resident model
    /// `asset`, with no instance: `None` when the model is not resident or has no animation
    /// (a model without clips has no parts apart), or names no such node with triangles.
    fn node_item(&mut self, asset: &str, node: &str) -> Option<NodeItem> {
        let m = self.models.get(asset)?.as_ref().ok()?;
        let animation = m.animation.as_ref()?;
        let index = animation.node_of(node)?;
        let mover = m.movers.iter().find(|mover| mover.node == index)?;
        let distances = LodDistances::resolve(
            m.read.levels,
            m.size_m,
            m.read.file.as_ref(),
            Some(&LodOverride::default()),
        )
        .0;
        let until_m = m.read.drawn_ends(&distances.ends_m());
        let drawn = mover_parts(mover, &until_m, |material| material);
        if drawn.is_empty() {
            return None;
        }
        let rest = animation
            .rig
            .rest_space()
            .get(index)
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        let rest = DMat4::from_cols_array(&rest.to_cols_array().map(f64::from));
        let from_node = rest.inverse();
        if !from_node.is_finite() {
            return None;
        }
        let (scale, _, _) = rest.to_scale_rotation_translation();
        let item = door::add_lod_item(&mut self.renderer, &self.instance_lists, &drawn, &[]);
        self.renderer.set_item_cull_fade(item, MODEL_CULL_FADE);
        self.built.items.push(item);
        Some(NodeItem {
            asset: asset.to_string(),
            node: node.to_string(),
            from_node,
            scale,
            item,
            instances: Vec::new(),
        })
    }

    /// The muzzle of the weapon the character `entity` holds, world metres, where this frame
    /// draws the weapon: in the first person where the view holds it ([`Self::held_muzzle`]),
    /// else on the frame of its model in the hand, with the kick of its latest shot. Asked
    /// while the lists have the bones' frames ([`Self::skin`]). `None` for a character that
    /// holds no weapon with a muzzle, one that is not drawn, and anything but a character.
    fn drawn_muzzle(&self, entity: EntityId, time_s: f64) -> Option<[f64; 3]> {
        if self.hidden == Some(entity) {
            return self.held_muzzle;
        }
        let world = self.last_world.as_ref()?;
        let e = world.entity(entity)?;
        let carried = held::carried_in(world, e, Some(hands_of(&self.hands, e).held()))?;
        let muzzle = DVec3::from_array(carried.muzzle_m?);
        let (group, at) = self.built.characters.iter().find_map(|group| {
            let at = group
                .ids
                .iter()
                .zip(&group.mounts)
                .position(|(&id, mount)| id == entity && *mount == carried.weapon)?;
            Some((group, group.listed_at(at)?))
        })?;
        let frame = group.instances.get(at)?.as_dmat4();
        // Only a weapon with parts that move is kicked ([`Built::rows_of`]).
        let (pitch, back) = if group.items.iter().any(|item| item.mover.is_some()) {
            self.playback.recoil_of(entity, time_s)
        } else {
            (0.0, 0.0)
        };
        let kick = DMat4::from_rotation_x(deg_to_rad(pitch))
            * DMat4::from_translation(DVec3::new(0.0, 0.0, back));
        let at = (frame * kick).transform_point3(muzzle);
        at.is_finite().then(|| at.to_array())
    }

    /// The flashes that show at `time_s` from `view`, taken by `eye`: their lights beside
    /// the world's (set again when they change), and a glowing quad at each muzzle, turned to
    /// the camera. The flash of a weapon a character holds is at that weapon's muzzle as this
    /// frame draws it ([`Self::drawn_muzzle`]), or where the simulation named it with no
    /// muzzle known. That of the view's own weapon is small, as the engine's quad looks from
    /// [`playback::FLASH_HELD_DISTANCE_M`] ([`playback::Flash::quad_m`]), and has no quad
    /// without a muzzle, its light only. The flash of the mount the view's character serves
    /// is at the mount's muzzle, as small.
    fn show_flashes(&mut self, time_s: f64, view: Mat4, eye: Vec3) {
        self.place_dust(view);
        let showing: Vec<&playback::Flash> = self
            .playback
            .flashes()
            .iter()
            .filter(|f| f.shows_at(time_s))
            .collect();
        let mut lights: Vec<vc::Light> = self.spots.iter().map(vc_light).collect();
        let hidden = self.hidden;
        // Where each showing flash is, and how wide its quad is (`None`: no quad). A flash of
        // a held weapon shows at the weapon's muzzle when it is known, else at the point the
        // simulation named; that of the view's own weapon is small, and has no quad at all
        // without a muzzle.
        let placed: Vec<(DVec3, Option<f32>)> = showing
            .iter()
            .map(|f| {
                let named = DVec3::from_array(f.position.map(f64::from));
                let own = f.held.filter(|e| Some(*e) == hidden);
                if own.is_some() && f.mount {
                    let distance = (named.as_vec3() - eye).length();
                    return (named, f.quad_m(true, distance));
                }
                let muzzle = f
                    .held
                    .filter(|_| !f.mount)
                    .and_then(|entity| self.drawn_muzzle(entity, time_s))
                    .map(DVec3::from_array);
                let distance = muzzle.map_or(0.0, |m| (m.as_vec3() - eye).length());
                (muzzle.unwrap_or(named), f.quad_m(own.is_some(), distance))
            })
            .collect();
        lights.extend(showing.iter().zip(&placed).map(|(f, (at, _))| vc::Light {
            position: at.as_vec3(),
            kind: vc::LightKind::Point,
            color: Vec3::from_array(f.color),
            intensity: f.lumens,
            range_m: f.range_m,
        }));
        if lights != self.lights_set {
            self.renderer.set_lights(&lights);
            self.lights_set = lights;
        }
        let Some((item, _)) = self.flash_quad else {
            return;
        };
        // The camera's right and up in the world: the view's inverse holds them as its axes.
        let axes = view.inverse();
        let (right, up) = (axes.x_axis.truncate(), axes.y_axis.truncate());
        let instances: Vec<Mat4> = showing
            .iter()
            .zip(placed.iter().copied())
            .filter_map(|(flash, (at, width))| {
                let s = width?;
                let (sin, cos) = f64::from(flash.turn_rad).psin_cos();
                let (sin, cos) = (sin as f32, cos as f32);
                let (right, up) = (right * cos + up * sin, up * cos - right * sin);
                Some(Mat4::from_cols(
                    (right * s).extend(0.0),
                    (up * s).extend(0.0),
                    right.cross(up).extend(0.0),
                    at.as_vec3().extend(1.0),
                ))
            })
            .collect();
        if instances != self.flash_instances && instances.iter().all(|m| m.is_finite()) {
            give_instances(&self.instance_lists, &mut self.renderer, item, &instances);
            self.flash_instances = instances;
        }
    }

    /// Moves every cable's tube to where its ends are now ([`cables::now`]), and says which
    /// cables are not drawn. Only the cables of the last build are looked at, not every
    /// entity: a world without cables costs a sync nothing. The build's groups hold every
    /// cable there is, by the sync's key ([`DrawnEntity`]), and an end's entity that moved,
    /// turned or scaled is not in that key: that is what this follows. A cable of the build
    /// whose entity is gone cannot be (the key holds it); should it be all the same, the
    /// scene is built again at the next sync.
    fn move_cables(&mut self, world: &World) {
        let mut undrawn = Vec::new();
        let Built { cables, .. } = &mut self.built;
        for item in cables {
            let now = cables::now(&item.cables, world);
            if now.instances != item.instances {
                give_instances(
                    &self.instance_lists,
                    &mut self.renderer,
                    item.item,
                    &now.instances,
                );
                item.instances = now.instances;
            }
            undrawn.extend(now.undrawn);
        }
        self.cable_problems = cables::sentences(&undrawn, world);
        if undrawn
            .iter()
            .any(|(_, missing)| *missing == cables::Missing::Gone)
        {
            self.synced = None;
        }
    }

    /// Places again the decals of the entities that walk (their quad follows the entity
    /// without a rebuild); called by every sync.
    fn move_decals(&mut self, world: &World) {
        for group in &mut self.built.decals {
            for p in &mut group.placed {
                if !p.walks {
                    continue;
                }
                if let Some((e, decal)) = world.entity(p.id).and_then(|e| Some((e, e.decal()?)))
                    && let Some(placed) = decals::place(e, decal)
                {
                    p.placed = placed;
                }
            }
        }
    }

    /// Moves every decal's quad off its surface by what the depth buffer resolves at the
    /// camera's distance from its farthest corner ([`decals::lift_m`]). Before every frame
    /// and picture: it depends on the camera. How far away a decal is drawn is the item's own
    /// distance ([`Scene::decals`]), which culls its cells. A view whose decals are all
    /// placed as before uploads nothing.
    fn place_decals(&mut self, eye: DVec3) {
        // Every build's decals: the scene's own and each resident cell's part.
        let mut parts = self.stream_parts.take();
        place_decals_of(
            &mut Lists {
                count: &self.instance_lists,
                renderer: &mut self.renderer,
            },
            &mut self.built,
            eye,
        );
        if let Some(parts) = parts.as_mut() {
            for part in parts.cells.values_mut() {
                place_decals_of(
                    &mut Lists {
                        count: &self.instance_lists,
                        renderer: &mut self.renderer,
                    },
                    &mut part.built,
                    eye,
                );
            }
        }
        self.stream_parts = parts;
    }

    /// Places again every sprite at its entity's pose, and shows or hides it as its
    /// component says: a sprite follows its entity without a rebuild, whether the entity walks
    /// or was moved, and `entity.set` with `visible` takes it from the list the renderer draws
    /// or puts it back without one; called by every sync. A sync at which every sprite stands
    /// and is shown as before hands the renderer nothing.
    fn move_sprites(&mut self, world: &World) {
        let mut changed = false;
        for s in &mut self.built.sprites {
            let Some((e, sprite)) = world.entity(s.id).and_then(|e| Some((e, e.sprite()?))) else {
                continue;
            };
            let shown = sprite.visible;
            if shown && let Some(placed) = sheets::place(e, sprite) {
                let vc = sheets::vc_sprite(&placed, sprite, &s.sheet, s.frame, s.vc.sheet);
                if vc != s.vc {
                    s.vc = vc;
                    changed = true;
                }
            }
            if s.shown != shown {
                s.shown = shown;
                changed = true;
            }
        }
        if changed {
            self.send_sprites();
        }
    }

    /// Hands the renderer the sprites that are shown as they are now: the whole list, at most
    /// `vc::MAX_SPRITES` of them (the renderer draws what it was last given); what is over it
    /// is said.
    fn send_sprites(&mut self) {
        self.built.sprite_list = shown_sprites(&self.built.sprites);
        if let Some(over) = sprites_left_out(&self.built.sprites) {
            self.problems.push(over);
        }
        self.renderer.set_sprites(&self.built.sprite_list);
    }

    /// Shows every flip-book's frame at `time_s`, the clock of the picture (never the
    /// simulation's: the frame is not state); called before every frame and picture
    /// ([`Self::aim`]). A clock at which every sprite shows the frame it did hands the
    /// renderer nothing. Why the last frame drew fewer sprites than it was given, when it
    /// did, is a problem line.
    fn animate_sprites(&mut self, time_s: f64) {
        let mut changed = false;
        for s in &mut self.built.sprites {
            let frame = s.sheet.frame_at(s.sprite.frame, s.sprite.fps, time_s);
            if frame != s.frame {
                s.frame = frame;
                s.vc.rect = vc::frame_rect(s.sheet.grid, frame);
                changed = true;
            }
        }
        if changed {
            self.send_sprites();
        }
        self.sprite_problem = self.renderer.take_sprite_error().map(|e| {
            format!(
                "sprites were left out of the picture until there are fewer, or their entities \
                 stand where they can be drawn: {e}"
            )
        });
    }

    /// Brings the tiles of the scene's tile maps up to date with their entities', cell by
    /// cell, and shows or hides a map as its component says: of `changed` entities only when
    /// the sync knows them (in id order; `None`: all); a changed cell costs its chunk of
    /// 64 x 64 cells one write ([`Self::tile_uploads`]), a map hidden (`entity.set` with
    /// `visible: false`) is let go and one shown again added where it stands, and none of it
    /// is a rebuild. Called by every sync that rebuilt nothing: a map whose grid, sheet or
    /// look changed is not the same head and did rebuild.
    fn refresh_tiles(&mut self, world: &World, changed: Option<&[EntityId]>) {
        let mut left_out = None;
        for (at, b) in self.built.tile_maps.iter_mut().enumerate() {
            if let Some(changed) = changed
                && changed.binary_search(&b.id).is_err()
            {
                continue;
            }
            let Some(e) = world.entity(b.id) else {
                continue;
            };
            let Some(map) = e.tile_map() else {
                continue;
            };
            if !map.visible {
                // Hidden: the renderer lets go of it; where it stands is kept for when it is
                // shown again.
                hide_map(&mut self.renderer, b);
                b.map = map.clone();
                continue;
            }
            let (cells, tiles) = sheets::cell_changes(&b.map.tiles, &map.tiles, map.cells[0]);
            let now = sheets::vc_tile_map(e, map, &b.sheet, b.texture);
            let mut failed = false;
            match (b.vc, now) {
                // Shown again: added where it stands, with every tile.
                (None, Some(now)) => {
                    failed = !add_map(&mut self.renderer, b, &now, map, e, &mut self.problems);
                }
                // A map whose entity moved (a layer of parallax a script slides) is set again
                // where it stands: one write, never a rebuild.
                (Some(vc), Some(now)) if !sheets::same_place(&b.placed, &now) => {
                    failed =
                        !set_again(&mut self.renderer, b, vc, &now, map, e, &mut self.problems);
                }
                _ => {
                    if let Some(vc) = b.vc
                        && !cells.is_empty()
                    {
                        self.renderer.set_tiles(vc, &cells, &tiles);
                    }
                    b.map = map.clone();
                }
            }
            if failed {
                left_out = Some(at);
                break;
            }
        }
        if let Some(at) = left_out {
            self.built.tile_maps.swap_remove(at);
        }
    }

    /// How many sprites the renderer was last given (one per `sprite` component that is shown
    /// and whose sheet's image can be drawn): a count for tests.
    pub fn sprite_count(&self) -> usize {
        self.built.sprite_list.len()
    }

    /// How many tile maps the renderer holds for the scene (one per `tilemap` component that
    /// is shown and whose sheet's image can be drawn): a count for tests.
    pub fn tile_map_count(&self) -> usize {
        self.built
            .tile_maps
            .iter()
            .filter(|b| b.vc.is_some())
            .count()
    }

    /// Queue writes of tile cells since the renderer was made, and their bytes: a map's first
    /// upload is one, a changed cell one for its chunk. A count for tests.
    pub fn tile_uploads(&self) -> (u32, usize) {
        self.renderer.tile_uploads()
    }

    /// How many decal items the last build made (one per image, blend, tint and opacity): a
    /// count for tests.
    pub fn decal_items(&self) -> usize {
        self.entity_builts().map(|built| built.decals.len()).sum()
    }

    /// How many items draw road markings after the last build (one per terrain chunk and
    /// look): a count for tests.
    pub fn marking_items(&self) -> usize {
        self.built.marking_items
            + self
                .stream_parts
                .as_ref()
                .map_or(0, |parts| parts.roads.built.marking_items)
    }

    /// How many decals the last build placed, over all its items: a count for tests.
    pub fn decal_instances(&self) -> usize {
        self.entity_builts()
            .flat_map(|built| built.decals.iter())
            .map(|g| g.placed.len())
            .sum()
    }

    /// Places again the glows of the entities that walk (their quad follows the entity
    /// without a rebuild); called by every sync. An item whose entities all stand still
    /// uploads nothing.
    fn move_glows(&mut self, world: &World) {
        let Self {
            built,
            renderer,
            instance_lists,
            ..
        } = self;
        for group in &mut built.glows {
            if !group.placed.iter().any(|p| p.walks) {
                continue;
            }
            let mut instances = Vec::with_capacity(group.placed.len());
            for (p, before) in group.placed.iter().zip(&group.instances) {
                let now = world
                    .entity(p.id)
                    .and_then(|e| e.visible_glow().and_then(|g| glow::matrix(e, g)))
                    .unwrap_or(*before);
                instances.push(now);
            }
            // Each that moved where it is in the list, or the list whole when one left its
            // ground cell ([`move_models::place_list`]); nothing when none moved.
            if instances.len() == group.instances.len() {
                move_models::place_list(
                    instance_lists,
                    renderer,
                    group.item,
                    &mut group.instances,
                    &instances,
                );
            }
        }
    }

    /// How many glow items the last build made (one per colour, strength and sides): a count
    /// for tests.
    pub fn glow_items(&self) -> usize {
        self.entity_builts().map(|built| built.glows.len()).sum()
    }

    /// How many glows the last build placed, over all its items: a count for tests.
    pub fn glow_instances(&self) -> usize {
        self.entity_builts()
            .flat_map(|built| built.glows.iter())
            .map(|g| g.placed.len())
            .sum()
    }

    /// How many room atlases were uploaded so far: one per room ever drawn, a count for tests.
    pub fn room_uploads(&self) -> u64 {
        self.room_atlases.uploads
    }

    /// Draws the synced scene and waits for the pixels (native only). A picture with an
    /// exposure of its own is drawn with it in place of the world's. Its exposure is the one
    /// its scene asks for at its own eye, at once; the live view's is back on the renderer
    /// after the picture, drawn or not.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render(&mut self, request: &PictureRequest) -> Result<Picture, RenderError> {
        self.render_view(request, &CameraView::from(request.camera))
    }

    /// Moves the scene to `time_s` as seen from `camera`, as [`Self::render`] would before it
    /// draws, and draws nothing: the characters' clips, their poses and what they hold are where
    /// a picture at that moment would show them ([`Self::character_palette`] reads them). A
    /// host or a test that only needs the clock to run between pictures uses it; on a software
    /// adapter a picture costs seconds, this costs the posing alone.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn advance(&mut self, camera: Camera, time_s: f64) -> Result<(), RenderError> {
        let _timer = picture_log::scope("advance", None);
        let camera = CameraView::from(camera);
        camera.validate()?;
        if !time_s.is_finite() {
            return Err(RenderError::Failed(format!(
                "advance: `time_s` is {time_s}; give a finite time in seconds"
            )));
        }
        let field = Self::view_field_scale(&camera);
        self.renderer.set_view_distance(field);
        let (_view, proj, eye) = self.aim(
            &camera,
            16.0 / 9.0,
            time_s,
            field,
            vc::Quality::HIGH.cascades,
        );
        self.restore_poses();
        // Before what the viewer holds is put in its hands ([`Self::step_view`]).
        self.place_fallen();
        self.place_held(&camera.camera, time_s);
        let lod_distance = LodDistance::for_projection(proj, eye);
        let bone_frames = self.skin(time_s, lod_distance, field);
        self.pose(time_s);
        self.restore_bone_frames(bone_frames);
        Ok(())
    }

    /// Draws a native still with an authored camera. The request supplies the picture options.
    ///
    /// With cells streamed ([`Self::set_streaming`]) say where the picture is looked from
    /// before the sync ([`Self::set_view_point`]), as the command line does, or draw it with
    /// [`Self::render_view_over`]: a picture whose eye is among cells the scene was not built
    /// for is drawn as the scene is, and says so in its problems.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_view(
        &mut self,
        request: &PictureRequest,
        camera: &CameraView,
    ) -> Result<Picture, RenderError> {
        self.render_view_over(request, camera, None)
    }

    /// [`Self::render_view`] over the world's height field `heights` (the one handed to the
    /// sync; `None` when the renderer built it): with cells streamed a picture is settled,
    /// every cell within the radius of its eye is resident whatever a live frame's budget,
    /// and the scene is built again for them here when the sync did not know the eye.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_view_over(
        &mut self,
        request: &PictureRequest,
        camera: &CameraView,
        heights: Option<&HeightField>,
    ) -> Result<Picture, RenderError> {
        let _timer = picture_log::scope("picture", Some((request.width, request.height)));
        request.validate_options()?;
        camera.validate()?;
        let pose_clock = Instant::now();
        let (width, height) = (request.width, request.height);
        let look = camera.look(f64::from(width) / f64::from(height));
        if !self.stream_at(camera.camera.position, look, true, heights) && self.stream_outdated() {
            self.problems.push(
                "streaming: the scene was not built for the cells round this picture's eye; say \
                 where it looks from before the sync (WorldRenderer::set_view_point) or draw \
                 it with WorldRenderer::render_view_over"
                    .to_string(),
            );
        }
        let aspect = f64::from(width) / f64::from(height);
        // A picture is drawn at the highest quality, with four cascades. The field of the view
        // scales every distance of detail ([`Self::view_field_scale`]).
        let field = Self::view_field_scale(camera);
        self.renderer.set_view_distance(field);
        let (view, proj, eye) = self.aim(
            camera,
            aspect,
            request.time_s,
            field,
            vc::Quality::HIGH.cascades,
        );
        self.restore_poses();
        // Before what the viewer holds is put in its hands ([`Self::step_view`]).
        self.place_fallen();
        self.place_held(&camera.camera, request.time_s);
        let lod_distance = LodDistance::for_projection(proj, eye);
        let bone_frames = self.skin(request.time_s, lod_distance, field);
        self.pose(request.time_s);
        // Where the weapons are drawn: before the lists have their own frames back.
        let ev = self.exposure_target(DVec3::from_array(camera.camera.position), request.exposure);
        let seen = seen_from(proj, camera.camera.position, height, ev);
        self.place_tracers(request.time_s, &seen);
        self.show_flashes(request.time_s, view, eye);
        self.restore_bone_frames(bone_frames);
        // A picture is settled: every far cell by its distance alone, at the highest quality.
        self.place_far_cells(lod_distance, field, true);
        self.place_reticle_dots(camera, aspect, height, request.time_s);
        self.place_overlay_lines(view, proj, [width, height], &[]);
        // The stars of the world at the time of the last sync, as a frame has them.
        self.set_stars();
        // A picture takes the exposure its scene asks for at its own eye, at once (no eye has
        // adapted to it), with the picture's own stops in place of the world's when it has
        // some. The environment of the last sync is the one the scene shows. The live view's
        // exposure, the one it is adapted to, is back on the renderer after the picture.
        let (env, lamps) = self.scene_light();
        let live = self.adapted.map_or_else(
            || light::exposure_ev(&env, lamps) as f32,
            |(ev, _)| ev as f32,
        );
        let own = self.exposure_target(DVec3::from_array(camera.camera.position), request.exposure)
            as f32;
        self.renderer.set_exposure(own);
        // A still or a photo with a skinned item draws with skinned pipelines of the picture's
        // own quality (VisionCraft v0.2.4): the live quality is not swapped around a picture.
        let pose_ms = elapsed_ms(pose_clock);
        let draw_clock = Instant::now();
        let rgba = self.still(width, height, view, proj, eye, request.shadow_filter);
        self.renderer.set_exposure(live);
        let mut rgba = rgba?;
        // The held view over the world, as a live frame draws it.
        self.composite_sprites(width, height, &mut rgba);
        self.picture_ms = (pose_ms, elapsed_ms(draw_clock));

        let expected = (width as usize) * (height as usize) * 4;
        if rgba.len() != expected {
            return Err(RenderError::Failed(format!(
                "the GPU returned {} bytes for a {width} x {height} picture, {expected} expected",
                rgba.len()
            )));
        }
        let stats = self.renderer.stats();
        // A picture starts settled and is drawn at the highest quality: the metres as written,
        // as the view's field scales them.
        let forward_triangles = forward_triangles(&stats);
        let models = self.account(proj * view, lod_distance, field);
        let hlod = self.account_hlod(proj * view, lod_distance, field);
        let water = self.water_stats_of(&stats);
        Ok(Picture {
            width,
            height,
            rgba,
            stats: PictureStats {
                triangles: stats.triangles,
                draws: u64::from(stats.draw_calls),
                instances: u64::from(stats.instances),
                forward_triangles,
                models,
                detail_scale: field,
                hlod,
                water,
                water_areas: self.water_areas,
                streaming: self.stream_counts.stats(self.streaming.is_some()),
            },
            problems: self.problems(),
        })
    }

    /// The still of the synced scene from `view`: the preset's (at the highest quality, its
    /// ambient occlusion included), or with a shadow `filter` of its own or without the
    /// occlusion when the world's word says so; waited for: the pixels, RGBA8 (native only).
    #[cfg(not(target_arch = "wasm32"))]
    fn still(
        &mut self,
        width: u32,
        height: u32,
        view: Mat4,
        proj: Mat4,
        eye: Vec3,
        filter: Option<ShadowFilter>,
    ) -> Result<Vec<u8>, RenderError> {
        let r = &mut self.renderer;
        // The world's word; `None` and `Some(true)` are the preset's picture, which draws it.
        let word = self.ambient_occlusion;
        match (filter, word) {
            // The preset's picture: VisionCraft draws a still at its highest quality.
            (None, None | Some(true)) => r
                .render_still(width, height, view, proj, eye)
                .and_then(vc::Still::wait)
                .map_err(RenderError::Failed),
            // A filter of its own, or no occlusion: the only still VisionCraft draws with a
            // quality of its own is a photo's, so one sample through a pinhole at an instant
            // (no depth of field, no motion blur). It keeps the finest levels of plants twice
            // as far.
            (filter, word) => {
                let quality = still_quality(filter, word);
                let mut photo = r
                    .photo_begin(width, height, quality, (view, proj, eye), vc::Lens::SHARP)
                    .map_err(RenderError::Failed)?;
                r.photo_sample(&mut photo).map_err(RenderError::Failed)?;
                r.photo_finish(photo)
                    .and_then(vc::Still::wait)
                    .map_err(RenderError::Failed)
            }
        }
    }

    /// The water surfaces of the last live frame that were in view and how each was reflected
    /// ([`WaterStats`]): the ponds by their items, the sea as the row without one. Empty before
    /// the first frame and without water in view.
    pub fn water_stats(&self) -> Vec<WaterStats> {
        self.water_stats_of(&self.renderer.stats())
    }

    /// The renderer's water rows as statistics: by plane, so areas at one level follow each
    /// other. A row whose item is none of ours (a pond removed since the frame) is left out.
    fn water_stats_of(&self, stats: &vc::RenderStats) -> Vec<WaterStats> {
        stats
            .water
            .iter()
            .filter_map(|row| {
                let (entity, name) = match row.item {
                    Some(item) => {
                        let pond = self
                            .built
                            .ponds
                            .iter()
                            .find(|p| p.item.index() == item.item)?;
                        (pond.entity, pond.name.clone())
                    }
                    None => self.sea_of.clone()?,
                };
                Some(WaterStats {
                    entity,
                    name,
                    level_m: f64::from(row.level_m),
                    tier: row.tier.name().to_string(),
                })
            })
            .collect()
    }

    /// What the models of the synced scene draw from `camera` in a view of width / height
    /// `aspect`: the rows a picture from it carries in [`PictureStats::models`], counted by
    /// the renderer's settled rule on the CPU ([`culling`]) at the live quality's share of
    /// the distances. For a live view that shows its numbers. Exact for a picture, which
    /// starts settled. A live frame may differ where a cell sits within about a metre of a
    /// threshold (1 m divided by the quality's share and by what the view's field scales the
    /// distances): the renderer keeps such a cell at the level of the frame before, by the
    /// side the camera came from.
    pub fn count_models(&self, camera: &Camera, aspect: f64) -> Vec<ModelStats> {
        let (view, proj, eye) = camera.matrices(aspect, self.planes(camera));
        let field = Self::view_field_scale(&CameraView::from(*camera)) * self.draw_distance();
        self.account(proj * view, eye.into(), self.lod_scale * field)
    }

    /// What the field of view of `camera` does to every distance of detail
    /// ([`culling::field_scale`]): a perspective view's vertical field scales the distances as
    /// it magnifies, from the rule's reference view (60 degrees), so a lens shows at 300 m
    /// what the eye shows at 300 m divided by its magnification; a plan or an elevation
    /// (orthographic) keeps the reference view's distances. Told to VisionCraft for every
    /// frame and picture (`set_view_distance`), and multiplied into the share of the quality
    /// for what this renderer chooses itself: skinned bodies and the far levels of cells.
    pub(crate) fn view_field_scale(camera: &CameraView) -> f32 {
        if camera.orthographic_height().is_some() {
            1.0
        } else {
            culling::field_scale(camera.camera.fov_y_deg)
        }
    }

    /// Counts of the last live frame ([`WorldRenderer::draw`]): the instances the view drew
    /// and the triangles its view pass submitted. Zeros before the first frame. A picture
    /// ([`WorldRenderer::render`]) does not change them: what it drew is in the picture.
    pub fn frame_stats(&self) -> FrameStats {
        self.live_stats.unwrap_or_default()
    }

    /// The GPU memory the renderer holds in textures and render targets, by kind, as
    /// VisionCraft estimates it from the sizes it asked for: textures, shadow maps, render
    /// targets, environment, terrain, impostors and the sky image, filled in as each frame
    /// ends (empty before the first). Buffers are not in it, and neither is what a driver
    /// keeps of its own. For a measurement of what a scene costs.
    pub fn texture_memory(&self) -> Vec<(&'static str, u64)> {
        self.renderer.stats().texture_breakdown
    }

    /// How many times this renderer compiled the scene's pipelines: once for the first
    /// renderer of a device, once more for each other shading a change of the live quality
    /// asked for, and 0 for a renderer that found them compiled by an earlier one of its
    /// device (`pipeline_share`). A count for tests and measurements.
    pub fn pipeline_builds(&self) -> u32 {
        self.renderer.pipeline_builds()
    }

    /// How many families of scene pipelines this renderer holds, compiled by it or found: 1
    /// for a renderer that kept the shaders it was made for, one more for each other shading
    /// a change of the live quality left beside them (close to 700 MB a family on a software
    /// adapter). What [`WorldRenderer::pipeline_builds`] said before pipelines were shared.
    pub fn pipeline_families(&self) -> usize {
        self.renderer.pipeline_sets()
    }

    /// What the far levels drew through the view projection. For a perspective view a cell
    /// takes over by distance to the eye; for a plan or elevation it uses the view height.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn account_hlod(&self, view_proj: Mat4, distance: LodDistance, lod_scale: f32) -> HlodStats {
        let mut stats = HlodStats {
            cells: self.built.hlod.len(),
            drawn: 0,
            triangles: 0,
            plants: 0,
            plant_triangles: 0,
        };
        // The blocks beyond the horizon: their merged meshes draw for their cells. One that
        // waits for its meshes, or has none to draw, draws nothing: its cells are counted
        // instead.
        let mut taken_over: BTreeSet<Cell> = BTreeSet::new();
        for block in self.built.horizon.values() {
            if block.pending.is_some() || block.item.is_none() {
                continue;
            }
            let count = culling::count(
                &[Mat4::IDENTITY],
                &[0, block.triangles],
                block.bounds,
                &[block.near_m, FAR_M],
                view_proj,
                distance,
                lod_scale,
            );
            if let Some(&(instances, triangles)) = count.levels.get(1)
                && instances > 0
            {
                taken_over.insert(block.key.0);
                stats.drawn += block.cells;
                stats.triangles += triangles;
                stats.plants += block.plant_count;
                stats.plant_triangles += block.plant_triangles;
            }
        }
        for cell in self.built.hlod.values() {
            if taken_over.contains(&cell.key.0.block()) {
                continue;
            }
            let count = culling::count(
                &[Mat4::IDENTITY],
                &[0, cell.triangles],
                cell.bounds,
                &[cell.near_m, FAR_M],
                view_proj,
                distance,
                lod_scale,
            );
            if let Some(&(instances, triangles)) = count.levels.get(1)
                && instances > 0
            {
                stats.drawn += 1;
                stats.triangles += triangles;
                stats.plants += cell.plant_count;
                stats.plant_triangles += cell.plant_triangles;
            }
        }
        stats
    }

    /// What each model item drew through the view projection, counted again by the renderer's
    /// rule ([`culling`]).
    fn account(&self, view_proj: Mat4, distance: LodDistance, lod_scale: f32) -> Vec<ModelStats> {
        // The cells whose merged mesh draws in the place of their own items.
        let stood_in: BTreeSet<(i32, i32)> = (self.built.hlod.values())
            .filter(|cell| {
                let ends = [cell.near_m as f32, FAR_M as f32];
                cell.item.is_some()
                    && culling::level_from(distance, cell.bounds, &ends, lod_scale, None) > 0
            })
            .map(|cell| block_of(cell.key.0))
            .collect();
        self.model_items()
            .map(|item| {
                let (mut instances, mut until_m) =
                    (Cow::from(&item.instances), item.until_m.clone());
                if let Some(by) = item.stand_in {
                    instances
                        .to_mut()
                        .retain(|at| !stood_in.contains(&stood_in_by(by, at)));
                    if let Some(last) = until_m.last_mut() {
                        *last = f64::INFINITY;
                    }
                }
                let mut count = culling::count(
                    &instances,
                    &item.triangles,
                    item.bounds,
                    &until_m,
                    view_proj,
                    distance,
                    lod_scale,
                );
                count.culled += item.instances.len().saturating_sub(instances.len());
                // What the instances drawn leave out to a layer over them, before the counts
                // are given to the levels.
                let covered_triangles: u64 = count
                    .levels
                    .iter()
                    .zip(&item.covered)
                    .map(|(&(instances, _), &covered)| {
                        u64::try_from(instances)
                            .unwrap_or(u64::MAX)
                            .saturating_mul(covered)
                    })
                    .sum();
                ModelStats {
                    asset: item.asset.clone(),
                    instances: item.instances.len(),
                    drawn: count.drawn,
                    culled: count.culled,
                    levels: count
                        .levels
                        .into_iter()
                        .zip(&item.drawn)
                        .map(|((instances, triangles), &level)| LevelCount {
                            level,
                            instances,
                            triangles,
                        })
                        .collect(),
                    covered_triangles,
                    until_m: item.until_m.clone(),
                    own_until_m: item.own_until_m.clone(),
                }
            })
            .collect()
    }

    /// Every build of the scene that draws entities: the scene's own and, while cells are
    /// streamed, each resident cell's part ([`WorldRenderer::stream_parts`]).
    fn entity_builts(&self) -> impl Iterator<Item = &Built> {
        std::iter::once(&self.built).chain(
            self.stream_parts
                .iter()
                .flat_map(|parts| parts.cells.values().map(|part| &part.built)),
        )
    }

    /// The model items of every build of the scene ([`Self::entity_builts`]).
    fn model_items(&self) -> impl Iterator<Item = &ModelItem> {
        self.entity_builts().flat_map(|built| built.models.iter())
    }

    /// How many instance lists were given to the renderer whole since it was made: each a
    /// scene change to it (the bounds made again, every shadow cache dropped for the frame
    /// drawn next), where an instance given in its place costs what it moved. A count for
    /// tests and measurements: a frame in which nothing was built and nobody moved gives
    /// none, and a walking character or a turning wheel gives none either.
    pub fn instance_lists(&self) -> u64 {
        self.instance_lists.lists.load(Ordering::Relaxed)
    }

    /// What the last sync and the last live frame took, in milliseconds ([`FrameTimings`]):
    /// for a window's frame line and `view.stats`. Zeros before any.
    pub fn last_timings(&self) -> FrameTimings {
        self.timings
    }

    /// What the last picture ([`Self::render_view_over`]) took, in milliseconds: its scene
    /// posed for the view (the same work as [`FrameTimings::pose_ms`] of a live frame), and
    /// its drawing: the commands recorded, the GPU's work on them and the read of its
    /// pixels, which a picture waits for and a live frame does not. Zeros before any. For a
    /// host without a window that says what its pictures cost (`view.stats`).
    pub fn last_picture_ms(&self) -> (f64, f64) {
        self.picture_ms
    }

    /// How many instances that follow the simulation were written in their place since the
    /// renderer was made (the model of a body that moved, a wheel that rolled on), where a
    /// whole list would have been given: each costs the bounds of its own item and the shadow
    /// maps its shadow can be seen in, and leaves every other list, its bounds and its shadow
    /// caches as they were. A count for tests and measurements ([`Self::instance_lists`] for
    /// the lists given whole).
    pub fn instance_writes(&self) -> u64 {
        self.instance_lists.writes.load(Ordering::Relaxed)
    }

    /// How many times the pose of a body that has fallen was made again since the renderer was
    /// made ([`Self::fallen_placed`], [`Self::instance_writes`]): a body at rest is made once.
    pub fn fallen_posed(&self) -> u64 {
        self.fallen_posed.get()
    }

    /// How many character groups [`Self::place_fallen`] looked at again since the renderer was
    /// made: every group of the scene, once for each picture in which a body is drawn
    /// otherwise than the lists were made for it (a box that moved, a body down in its seat or
    /// up from it); none while every body lies still.
    pub fn fallen_placed(&self) -> u64 {
        self.fallen_placed.get()
    }

    /// How many instance lists were given as a move since the renderer was made: the same
    /// instances, one of them in another ground cell, so the item is sorted and clustered
    /// again while every other list keeps its bounds and no shadow cache is dropped (where
    /// [`Self::instance_lists`] counts the lists given whole, each a change of the scene). A
    /// count for tests and measurements.
    pub fn instance_list_moves(&self) -> u64 {
        self.instance_lists.moves.load(Ordering::Relaxed)
    }

    /// How many entries of the list of what a play moved (put back at the next frame) were
    /// looked at since the renderer was made, to drop those of instances written in their
    /// place: the list is gone through once a sync, however many instances were written. A
    /// count of work for tests and measurements.
    pub fn put_back_checks(&self) -> u64 {
        self.instance_lists.checks.load(Ordering::Relaxed)
    }

    /// How many instance or palette matrices since the renderer was made were not given to
    /// VisionCraft ([`crate::renderer::door`]): not finite, or not affine beyond the last row
    /// the door writes as exactly 0, 0, 0, 1. The instance kept what it had, the list or the
    /// palette the one it had, and the renderer's problems say so once. A count for tests: a
    /// world drawn as meant gives none.
    pub fn instances_refused(&self) -> u64 {
        self.instance_lists.refused.load(Ordering::Relaxed)
    }

    /// Where the time of the last live frame's pose went ([`PoseTimings`]). Zeros before any.
    pub fn last_pose_timings(&self) -> PoseTimings {
        self.pose_timings
    }

    /// How many of the sun's shadow maps the frame or picture drawn last drew again: a
    /// count for tests and measurements. A frame in which nothing of the scene changed and
    /// nothing moved in a map's reach draws none of the cached ones again; an instance list
    /// given whole ([`Self::instance_lists`]) has every one drawn again.
    pub fn shadow_maps_drawn(&self) -> usize {
        self.renderer
            .shadow_cascades_drawn()
            .iter()
            .filter(|drawn| **drawn)
            .count()
    }

    /// How many terrain chunks were uploaded since the renderer was made: a count for tests
    /// ([`Self::rebuild_parts`] uploads a chunk once while a resident cell touches it; a dig
    /// uploads the chunks it touched, [`Self::rebuild_ground`]).
    pub fn terrain_chunk_uploads(&self) -> u64 {
        self.uploads.chunks
    }

    /// How many triangles the scene's builds uploaded since the renderer was made: those of
    /// every mesh a build adds through its scene (terrain chunks, the apron, the roads, the
    /// prisms, the shapes' and characters' meshes, ponds, decals and glows), not the models'
    /// and the far levels', which a rebuild keeps (AGENTS.md rule 18: count the work).
    pub fn scene_triangles_uploaded(&self) -> u64 {
        self.uploads.triangles
    }

    /// How many changes of the moved ground rebuilt the chunks they touched alone since the
    /// renderer was made ([`Self::rebuild_ground`]): a count for tests. A change that
    /// rebuilt the whole scene is [`Self::rebuild_count`]'s.
    pub fn ground_rebuild_count(&self) -> u64 {
        self.ground_rebuilds
    }

    /// How many near meshes of plants were uploaded since the renderer was made: a count for
    /// tests (a cell that enters uploads its plants' meshes; one that stands keeps them).
    pub fn plant_mesh_uploads(&self) -> u64 {
        self.plant_meshes.uploads()
    }

    /// How many item slots the walks of the last picture or frame looked at, all its passes
    /// together ([`vc::Renderer::item_slots_walked`]): it follows the items there are, so a
    /// scene built again costs a frame what it cost before. A count of work for tests.
    pub fn item_slots_walked(&self) -> u64 {
        self.renderer.item_slots_walked()
    }

    /// How many draw items the renderer holds (terrain chunks, shape groups, characters,
    /// plants, not the marks' own): for tests that a sync leaves nothing behind.
    pub fn item_count(&self) -> usize {
        self.renderer.item_count().saturating_sub(
            usize::from(self.flash_quad.is_some())
                + self
                    .mark_items
                    .as_ref()
                    .map_or(0, |items| 2 + items.dust.len()),
        )
    }

    /// How many loads of soil the scene heaps ([`Scene::loads`]), over the scene's own build
    /// and the resident cells' parts: a count for tests (a carrier without a load adds none).
    pub fn loads_drawn(&self) -> usize {
        self.entity_builts().map(|built| built.loads.len()).sum()
    }

    /// The far levels item by item, for tests: how many parts the one item of each cell has,
    /// in cell order (a part per colour of shapes, per material of a model or per material of
    /// a plant's part; never none). A
    /// cell whose meshes could not be uploaded has no item, and is not listed.
    pub fn far_parts(&self) -> Vec<usize> {
        self.built
            .hlod
            .values()
            .filter_map(|cell| cell.item.map(|_| cell.meshes.len()))
            .collect()
    }

    /// The draw calls of the last live frame per pass group (shadow, depth, reflection,
    /// forward, post): the renderer's own statistics, for measurements.
    pub fn frame_pass_draws(&self) -> Vec<(&'static str, u32)> {
        self.renderer.stats().pass_draws
    }

    /// The calls issued per pass group of the last live frame, as [`Self::frame_pass_draws`]
    /// counts draws: one per direct draw and one per indirect multi-draw, whose sub-draws the
    /// draws count one each. For measurements.
    pub fn frame_pass_calls(&self) -> Vec<(&'static str, u32)> {
        self.renderer.stats().pass_calls
    }

    /// The GPU time in milliseconds per pass label of the last live frames, when the device was
    /// created with timestamp queries (else empty): the renderer's own statistics. For
    /// measurements.
    pub fn frame_gpu_passes(&self) -> Vec<(&'static str, f32)> {
        self.renderer.stats().gpu_passes
    }

    /// How many materials of plain colours the scene holds, for tests: one per colour that
    /// a shape shows, near or far (or a character's body, or the stand-in of a model that
    /// cannot be drawn).
    pub fn colour_material_count(&self) -> usize {
        self.colour_materials.len()
    }

    /// How many variants of models' materials the far levels glow with, for tests: one per
    /// (asset, material, `emissive` override) that a merged mesh of a cell or a block shows.
    pub fn glow_material_count(&self) -> usize {
        self.glow_materials.len()
    }

    /// Sun, sky, the moon, clouds, mist, rain, wind, haze and exposure from the environment;
    /// `lamps` when lights shine (the exposure keeps dusk and night darker so their pools read).
    fn apply_environment(&mut self, env: &Environment, lamps: bool) {
        self.environment = Some((env.clone(), lamps));
        // The corners' occlusion follows the quality and the world's word on it: the live
        // quality is set again when the word changes ([`live_quality`]).
        if self.ambient_occlusion != env.ambient_occlusion {
            self.ambient_occlusion = env.ambient_occlusion;
            self.apply_quality();
        }
        let r = &mut self.renderer;
        let sun = env.sun();
        r.set_sun(&vc::Sun::from_angles(
            sun.azimuth_deg as f32,
            sun.elevation_deg as f32,
        ));
        r.set_sky_scale(1.0);
        // The renderer takes the clouds' share of the sun itself (`Clouds::sun_share`).
        // The rest of the clouds (their altitude, the wind's drift, the sun gap, lightning)
        // are the renderer's defaults: the cover and whether the layer is closed are the
        // world's.
        r.set_clouds(&vc::Clouds {
            cover: env.cloud_cover.clamp(0.0, 1.0) as f32,
            overcast: f32::from(u8::from(light::overcast(env.cloud_cover))),
            ..vc::Clouds::default()
        });
        // The ground's bounce into the shade: the world's own albedo, else the renderer's
        // (the endless ground's colour, a 0.2 grey without).
        r.set_bounce_albedo(
            env.ground_albedo
                .map(|a| a.map(|c| c.clamp(0.0, 1.0) as f32)),
        );
        // The haze of the air; unset is the renderer's clear day. The renderer redraws its sky
        // tables only when the value changes.
        r.set_turbidity(env.turbidity.unwrap_or(DEFAULT_TURBIDITY) as f32);
        r.set_mist(env.mist as f32);
        r.set_wet(env.rain as f32, env.rain as f32);
        let [x, y, z] = light::wind_towards(env.wind_direction_deg);
        r.set_wind(&vc::Wind {
            direction: Vec3::new(x as f32, y as f32, z as f32),
            speed_mps: env.wind_speed_mps.max(0.0) as f32,
            gustiness: light::WIND_GUSTINESS as f32,
            gusts: light::WIND_GUSTS as f32,
        });
        let night = light::night(sun.elevation_deg);
        r.set_atmosphere(&vc::Atmosphere {
            haze: light::haze_per_km(sun.elevation_deg) as f32,
            haze_height_m: light::AEROSOL_HEIGHT_M as f32,
            sun_glow: (SUN_GLOW * (1.0 - night)) as f32,
            clear_m: 0.0,
        });
        // The moon of the world's clock (`design/clock.md`): its disc and its light where the
        // world says it stands, nothing below the horizon. Its light on the ground is
        // `moon_illuminance` through the air of its elevation (`light::moon_lux`).
        let moon = light::moon_light(env);
        self.moon = moon;
        r.set_moon(moon.as_ref().map(vc_moon));
        // A dark night has no floor of night-sky light under it: a moonless night is black
        // but for the lamps and the stars.
        r.set_ambient_floor(if env.night_is_dark() { 0.0 } else { 1.0 });
        // The exposure the scene asks for at once; a live frame adapts to it as an eye does.
        r.set_exposure(light::exposure_ev(env, lamps) as f32);
        // A changed sky is met at once, not spread over the next frames (a live frame would
        // otherwise show the old sky in its haze and reflections for a while).
        r.finish_environment();
    }

    /// Frees the previous build and adds terrain, ground, shapes, characters and plants.
    fn rebuild(&mut self, world: &World, heights: Option<&HeightField>) {
        // A model that is resident without a node that is a part now ([`separable_of`]: the
        // wheel of a vehicle the model was made for, a held item's node) is read and uploaded
        // again with it: a model becomes a vehicle's, or a weapon's, after it was a plain
        // model in the world.
        let mut lap = Lap::start();
        self.build_timings = BuildTimings::default();
        let stale = self.models_to_read_again(world);
        for asset in stale {
            if let Some(Ok(m)) = self.models.remove(&asset) {
                m.free(&mut self.renderer, &mut self.model_textures);
            }
        }
        // The models are uploaded before the far levels are planned: a cell's plan needs each
        // model's levels and coarsest geometry.
        let mut hidden_problems = std::mem::take(&mut self.problems_ahead);
        hidden_problems.extend(upload_missing(
            &mut self.renderer,
            world,
            &self.held_separable,
            &mut self.models,
            &self.asset_files,
            &mut self.model_uploads,
            &mut self.model_textures,
            &mut self.reserved_meshes,
            &mut 0,
            &mut self.models_ahead,
            &mut self.images_ahead,
            &mut self.variants_ahead,
        ));
        self.build_timings.models_ms = lap.take();
        // The number of this build: what says which colours are still shown at its end.
        let build = self.rebuilds.saturating_add(1);
        let mut notes = Vec::new();
        self.coarsest.begin_build();
        // The plants the plan and the plants' own items will ask for, made in one go: read
        // from the host's files, or generated side by side. Its time is the plants'.
        self.plant_files.prepare(
            world,
            true,
            &mut self.coarsest,
            &mut self.plant_meshes,
            plant_files::folder(&mut self.plant_host, &mut self.far_cache),
        );
        let plants_ahead_ms = lap.take();
        let plan = HlodPlan::of(
            world,
            &self.models,
            self.assets_revision,
            &mut self.coarsest,
            &mut notes,
        );
        self.hlod_notes = notes;
        upload_decals(
            &mut self.renderer,
            world,
            &mut self.decal_images,
            &self.asset_files,
            &mut self.images_ahead,
        );
        upload_sheet_images(
            &mut self.renderer,
            world,
            &mut self.sheet_images,
            &self.asset_files,
            &mut self.images_ahead,
        );
        self.build_timings.plan_ms = lap.take();
        // The tile maps of the build before: kept where all but the tiles is the same.
        let old_maps = std::mem::take(&mut self.built.tile_maps);
        // The ruts and the tracks are not of the scene's build, so the build does not free
        // them: they go here and are made again below, on the new ground. The water on the
        // ground stays as it is drawn and is made again tile by tile by the sync
        // (`renderer/water_layer.rs`).
        self.clear_ruts();
        self.clear_tracks();
        self.unsettle_runoff();
        // The scene in parts, if cells were streamed: gone, as the world is drawn from one
        // build again. The generated plants and their meshes stay for this build
        // ([`PlantMeshes::settle`]): a build after a change of what stands generates and
        // uploads none of them again, and what the two last builds did not show goes.
        self.free_parts();
        free(&mut self.renderer, &mut self.built, &mut self.plant_meshes);
        self.plant_meshes.begin();
        self.stream_cost = None;
        // Everything of the ground was freed with the build: what this one draws is noted
        // anew (`renderer/ground.rs`).
        self.ground_drawn = GroundDrawn::default();
        // Every item of the scene is new: nothing posed is left to put back, and the items
        // that drew loose parts are gone ([`WorldRenderer::place_loose`] makes them again).
        self.posed.clear();
        self.part_poses.clear();
        self.loose_items.clear();
        let mut problems = self.setup_problems.clone();
        problems.extend(hidden_problems);
        problems.append(&mut self.hlod_notes.clone());
        self.scene = scene_box(world, heights, &self.models);
        // Without a host's field the ground is built here: the terrain's own, then the roads
        // that flatten it (`World::build_ground`).
        let field: Option<Cow<'_, HeightField>> = match (heights, &world.terrain) {
            (Some(h), _) => Some(Cow::Borrowed(h)),
            (None, Some(_)) => match world.build_ground().map(|g| g.map(|g| (*g.field).clone())) {
                Ok(Some(h)) => Some(Cow::Owned(h)),
                Ok(None) => None,
                Err(e) => {
                    problems.push(format!("The terrain is not drawn: {e}"));
                    None
                }
            },
            (None, None) => None,
        };
        let layers = world
            .terrain
            .as_ref()
            .map(|t| t.layers.clone())
            .unwrap_or_default();
        if layers != self.layers || self.layers_stale {
            match set_terrain_layers(
                &mut self.renderer,
                &layers,
                &mut self.layer_details,
                &self.asset_files,
                &mut self.images_ahead,
            ) {
                Ok(()) => {
                    self.layers = layers.clone();
                    self.layers_stale = false;
                }
                Err(e) => problems.push(format!(
                    "The terrain's painted layers could not be set up: {e}."
                )),
            }
        }
        // A layer whose images could not be read is drawn in its flat colour: said by every
        // build, as a road's missing image is, until its file is handed over.
        for l in &layers {
            let Some(material) = &l.material else {
                continue;
            };
            if let Some(Err(failed)) = self.layer_details.get(&terrain_surface::images(material)) {
                problems.push(format!(
                    "The terrain layer `{}` is drawn in its flat colour: {}.",
                    l.name, failed.why
                ));
            }
        }
        let ground_color = ground_color(&layers);
        upload_surfaces(
            &mut self.renderer,
            world,
            &mut self.surfaces,
            &self.asset_files,
            &mut self.images_ahead,
        );
        self.build_timings.prepare_ms = lap.take();
        let mut cells = std::mem::take(&mut self.built.hlod);
        self.take_levels_ahead(&mut cells);
        let mut blocks = std::mem::take(&mut self.built.horizon);
        let mut scene = Scene {
            r: &mut self.renderer,
            built: &mut self.built,
            bodies: &self.bodies,
            problems: &mut problems,
            colors: &mut self.colour_materials,
            glows: &mut self.glow_materials,
            plants: &mut self.plant_species,
            coarsest: &mut self.coarsest,
            build,
            revision: self.assets_revision,
            cascades: self.cascades,
            cache: &mut self.far_cache,
            plant_meshes: &mut self.plant_meshes,
            uploads: &mut self.uploads,
            counts: &self.instance_lists,
        };
        let natural = self.natural.clone();
        scene.roads(
            world,
            field.as_deref(),
            natural.as_deref(),
            &self.surfaces,
            &self.decal_images,
            Some(&mut self.ground_drawn),
        );
        match field.as_deref() {
            Some(h) => {
                let plane = border_mean(h);
                scene.terrain(
                    h,
                    plane,
                    self.terrain_material,
                    self.streaming.as_ref(),
                    &mut self.stream_counts,
                    Some(&mut self.ground_drawn),
                );
                scene.r.set_ground(Some(vc::Ground {
                    height: plane as f32,
                    color: ground_color,
                    ..Default::default()
                }));
                self.ground = Some(plane);
            }
            None => {
                scene.r.set_ground(None);
                self.ground = None;
            }
        }
        self.build_timings.ground_ms = lap.take();
        if let Some(units) = self.units {
            scene.shapes(world, units, &plan);
            scene.cables(world, units.tube);
        }
        scene.loads(world);
        scene.prisms(world, field.as_deref(), &plan);
        if let Some(wheel) = self.wheel_meshes {
            scene.wheels(world, wheel);
        }
        scene.models(world, &self.models, self.units, self.followed, &plan);
        scene.ponds(world, self.pond_material);
        scene.characters(world);
        self.build_timings.entities_ms = lap.take();
        scene.plants(world, &plan);
        self.build_timings.plants_ms = lap.take() + plants_ahead_ms;
        self.timings.plants_ms = self.build_timings.plants_ms;
        scene.decals(world, &self.decal_images);
        scene.glows(world, &mut self.room_atlases);
        scene.sheets(world, &self.sheet_images, old_maps);
        let mut built = 0_usize;
        scene.far_levels(
            &plan.cells,
            &mut cells,
            world,
            &self.models,
            &plan.models,
            &mut built,
            &mut 0,
            false,
        );
        self.hlod_builds += built as u64;
        scene.far_levels(
            &plan.blocks,
            &mut blocks,
            world,
            &self.models,
            &plan.models,
            &mut built,
            &mut 0,
            true,
        );
        // A block that waits for its merged meshes is placed, and counted, by its cells': the
        // same geometry merged once more. Its item, without a part, is there from the sync on,
        // wherever a cell of the block has one; a block that waited through the build before
        // keeps the one it has.
        for block in blocks.values_mut().filter(|block| block.pending.is_some()) {
            block.triangles = 0;
            block.plant_count = 0;
            block.plant_triangles = 0;
            block.bounds = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        }
        for cell in cells.values() {
            if let Some(block) = blocks.get_mut(&cell.key.0.block())
                && block.pending.is_some()
            {
                block.bounds = (
                    block.bounds.0.min(cell.bounds.0),
                    block.bounds.1.max(cell.bounds.1),
                );
                block.triangles += cell.triangles;
                block.plant_count += cell.plant_count;
                block.plant_triangles += cell.plant_triangles;
            }
        }
        for block in blocks
            .values_mut()
            .filter(|block| block.pending.is_some() && block.triangles > 0 && block.item.is_none())
        {
            block.item = Some(door::add_lod_item(
                &mut self.renderer,
                &self.instance_lists,
                &[],
                &[],
            ));
        }
        self.built.hlod = cells;
        self.built.horizon = blocks;
        self.build_timings.far_ms = lap.take();
        // A colour nothing shows any more, near or far: its material goes with this build.
        let stale: Vec<([u32; 3], vc::MaterialId)> = self
            .colour_materials
            .iter()
            .filter(|(_, material)| material.build != build)
            .map(|(color, material)| (*color, material.id))
            .collect();
        for (color, id) in stale {
            self.colour_materials.remove(&color);
            self.renderer.remove_material(id);
        }
        self.find_carriers(world);
        // A glowing variant no far level shows any more goes with this build too.
        let stale: Vec<GlowKey> = self
            .glow_materials
            .iter()
            .filter(|(_, material)| material.build != build)
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            if let Some(material) = self.glow_materials.remove(&key) {
                self.renderer.remove_material(material.id);
            }
        }
        // The ruts on the ground of this build; without a host's field the one built here is
        // what they are laid on between rebuilds.
        self.own_field = match &field {
            Some(Cow::Owned(built)) if heights.is_none() => {
                Some(std::sync::Arc::new(built.clone()))
            }
            _ => None,
        };
        let own = self.own_field.clone();
        let field = heights.or(own.as_deref());
        self.place_ruts(field, &mut problems);
        self.place_tracks(world, field, &mut problems);
        // A species nothing shows any more goes with this build too: its materials and its
        // textures. A plant the world no longer has is not kept for the next build either.
        let stale: Vec<String> = self
            .plant_species
            .iter()
            .filter(|(_, species)| species.build != build)
            .map(|(name, _)| name.clone())
            .collect();
        for name in stale {
            if let Some(species) = self.plant_species.remove(&name) {
                for (_, id) in species.materials {
                    self.renderer.remove_material(id);
                }
                if let Some(t) = species.textures {
                    for id in [
                        Some(t.atlas),
                        t.atlas_normal,
                        Some(t.bark),
                        Some(t.bark_normal),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        self.renderer.remove_texture(id);
                    }
                }
            }
        }
        self.coarsest.end_of_build();
        self.plant_meshes.settle(&mut self.renderer);
        self.build_timings.other_ms = lap.take();
        self.problems = problems;
    }

    /// Finds, in the models the vehicles show, the nodes the simulation moves
    /// ([`Self::place_wheels`]): every wheel's `wheel_<i>` and `hub_<i>`, every seat
    /// mount's `ring` and `cradle` and every steering wheel a seat names, with the parts that hang under them (parts of the model
    /// since the upload read it so, [`separable_of`]).
    fn find_carriers(&mut self, world: &World) {
        let mut wanted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for vehicle in crate::wheels::vehicles_of(world) {
            let Some(model) = vehicle.model else {
                continue;
            };
            let names = wanted.entry(model.asset).or_default();
            for index in 0..vehicle.wheels.len() {
                names.insert(gamecraft_world::vehicle_nodes::wheel_node(index));
                names.insert(gamecraft_world::vehicle_nodes::hub_node(index));
            }
        }
        for vehicle in crate::mounts::vehicles_of(world) {
            let Some(model) = vehicle.model else {
                continue;
            };
            let names = wanted.entry(model.asset).or_default();
            for mount in vehicle.mounts {
                names.insert(mount.ring);
                names.insert(mount.cradle);
            }
        }
        for e in world.entities() {
            let (Some(vehicle), Some(model)) = (e.vehicle(), e.visible_model()) else {
                continue;
            };
            for (_, node) in steering_nodes(vehicle) {
                let names = wanted.entry(model.asset.clone()).or_default();
                names.insert(node.to_owned());
            }
        }
        self.built.carriers = wanted
            .into_iter()
            .filter_map(|(asset, names)| {
                let model = self.models.get(&asset)?.as_ref().ok()?;
                let animation = model.animation.as_ref()?;
                Some(Carrier::of(asset, &names, animation))
            })
            .collect();
    }

    /// How many far levels were built since the renderer was made, one per cell: a cell's
    /// again only when its content, assets or take-over distance changed. A block of the
    /// horizon level is not counted here: its meshes are made when it first takes over
    /// ([`WorldRenderer::horizon_merged`]).
    pub fn hlod_builds(&self) -> u64 {
        self.hlod_builds
    }

    /// How many blocks of the horizon level have their merged meshes, for tests and
    /// measurements: none right after a sync (the sync makes the cells'; a block keeps its
    /// entities placed), then one more each time a frame first looks from beyond the horizon
    /// at a block.
    pub fn horizon_merged(&self) -> usize {
        self.built
            .horizon
            .values()
            .filter(|block| block.pending.is_none() && block.item.is_some())
            .count()
    }

    /// Makes the merged meshes of the block at `cell` from what its plan kept for it, and
    /// gives its item its parts in their place: what a sync did for every block before, now
    /// the first frame the block takes over ([`to_merge`]). One that cannot be merged (more
    /// vertices of one colour or material than a mesh takes) has no level from then on: its
    /// cells' merged meshes draw on, and a problem says so.
    fn merge_block(&mut self, cell: Cell) {
        let build = self.rebuilds;
        let cascades = self.cascades;
        let revision = self.assets_revision;
        let Self {
            renderer,
            built,
            models,
            colour_materials,
            glow_materials,
            plant_species,
            coarsest,
            problems,
            instance_lists,
            ..
        } = self;
        let Some(block) = built.horizon.get_mut(&cell) else {
            return;
        };
        let Some(pending) = block.pending.take() else {
            return;
        };
        let meshes = self
            .far_cache
            .meshes(cell, true, &pending.placed, models, coarsest);
        let old = block.item.take();
        if meshes.over {
            problems.push(format!(
                "Block ({}, {}) has no far level: its shapes, models and plants hold more than {} \
                 vertices of one colour or material together, so its cells' merged meshes draw \
                 on instead",
                cell.x,
                cell.z,
                hlod::MAX_CELL_VERTICES
            ));
            if let Some(old) = old {
                renderer.remove_item(old);
            }
            // No level from now on, as for a block too dense at the sync: nothing of it is
            // drawn or counted.
            block.triangles = 0;
            block.plant_count = 0;
            block.plant_triangles = 0;
            block.bounds = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            block.level = None;
            return;
        }
        let mut level = upload_level(
            renderer,
            &mut KeptMaterials {
                colors: colour_materials,
                glows: glow_materials,
                plants: plant_species,
                build,
                revision,
            },
            problems,
            cell,
            HlodBuilt::empty(block.key, block.near_m, block.cells),
            meshes,
            models,
        );
        let first = cascades.map(|c| c.first_for(level.near_m));
        stand_up(renderer, instance_lists, first, &mut level);
        if let Some(old) = old {
            renderer.remove_item(old);
        }
        // Its level stays: the block takes over in this frame. Its item has no instance yet
        // and the block was never shown, so `shown` stays `false` until a frame places it.
        level.level = block.level;
        *block = level;
    }
}

/// The built-in layers of a terrain without painted ones: grass, bare earth and rock.
fn default_layers() -> [vc::TerrainLayer; mesh::TERRAIN_LAYERS] {
    LAYER_COLORS.map(|base_color| vc::TerrainLayer {
        base_color,
        roughness: 0.9,
        variation: LAYER_VARIATION,
        ..Default::default()
    })
}

/// A painted layer for the renderer: its colour and roughness, and over them near the eye
/// its material's images ([`terrain_surface`]).
fn vc_layer(l: &TerrainLayer, detail: Option<vc::TerrainDetail>) -> vc::TerrainLayer {
    let [r, g, b] = l.color.map(|c| c as f32);
    vc::TerrainLayer {
        base_color: [r, g, b, 1.0],
        roughness: l.roughness as f32,
        variation: LAYER_VARIATION,
        detail,
        ..Default::default()
    }
}

/// Hands the terrain's painted layers to the renderer (`layers` empty: the built-in grass,
/// earth and rock), each with the images of its `material` as VisionCraft's detail of the
/// layer. The images of a layer's material that are not on the GPU yet are read from `files`
/// and uploaded; one that cannot be is remembered ([`layer_detail`]) and the layer is drawn in
/// its flat colour. A layer whose images are not wanted any longer is freed. The error is
/// VisionCraft's own, when it refuses the layers.
fn set_terrain_layers(
    r: &mut vc::Renderer,
    layers: &[TerrainLayer],
    details: &mut LayerDetails,
    files: &BTreeMap<String, Vec<u8>>,
    decoded: &mut ImagesAhead,
) -> Result<(), String> {
    let set: Vec<vc::TerrainLayer> = if layers.is_empty() {
        default_layers().to_vec()
    } else {
        layers
            .iter()
            .map(|l| vc_layer(l, layer_detail(r, l, details, files, decoded)))
            .collect()
    };
    r.set_terrain_layers(&set)?;
    // What no layer shows any longer is freed.
    let wanted: BTreeSet<LayerImages> = layers
        .iter()
        .filter_map(|l| l.material.as_ref().map(terrain_surface::images))
        .collect();
    let stale: Vec<LayerImages> = details
        .keys()
        .filter(|k| !wanted.contains(*k))
        .cloned()
        .collect();
    for key in stale {
        if let Some(Ok(made)) = details.remove(&key) {
            made.free(r);
        }
    }
    Ok(())
}

/// The images of the layer's `material` as the renderer shows them: `None` for a layer
/// without one, and for one whose images could not be read (kept in `details` as the error,
/// for the caller to say on every build until its file arrives).
fn layer_detail(
    r: &mut vc::Renderer,
    l: &TerrainLayer,
    details: &mut LayerDetails,
    files: &BTreeMap<String, Vec<u8>>,
    decoded: &mut ImagesAhead,
) -> Option<vc::TerrainDetail> {
    let material = l.material.as_ref()?;
    let key = terrain_surface::images(material);
    if !details.contains_key(&key) {
        let made = terrain_surface::upload_with(r, material, files, decoded);
        details.insert(key.clone(), made);
    }
    match details.get(&key) {
        Some(Ok(resident)) => Some(resident.detail(material)),
        _ => None,
    }
}

/// Whether the draw distance of a model is one given in metres, by the component or else by the
/// file, and not one that follows its size: what a file says to stop drawing is not drawn
/// beyond it, by the model's own item or merged.
fn stops_in_metres(file: Option<&LodOverride>, component: &LodOverride) -> bool {
    component
        .draw_m
        .or_else(|| file.and_then(|f| f.draw_m))
        .is_some_and(|d| d.is_finite() && d > 0.0)
}

/// A cell of the ground as the renderer names its blocks, which are the same 128 m
/// ([`hlod::CELL_M`], `vc::BLOCK_M`).
fn block_of(cell: Cell) -> (i32, i32) {
    let of = |v: i64| i32::try_from(v.clamp(i32::MIN.into(), i32::MAX.into())).unwrap_or(0);
    (of(cell.x), of(cell.z))
}

/// The block whose stand-in draws in the place of an instance, as the renderer finds it.
fn stood_in_by(by: vc::StandIn, at: &Mat4) -> (i32, i32) {
    let place = |v: f32| (v / vc::BLOCK_M).floor() as i32;
    match by {
        vc::StandIn::Placed => (place(at.w_axis.x), place(at.w_axis.z)),
        vc::StandIn::Of(x, z) => (x, z),
    }
}

/// Whose merged mesh draws in the place of the instance at `at` of entity `e`: that of
/// the block the renderer finds it in, unless that is another (a mount that reaches over the
/// border, a coordinate that rounds over it), which is said then.
fn stand_in(e: &Entity, at: &Mat4) -> vc::StandIn {
    let (x, z) = block_of(Cell::of(e.position[0], e.position[2]));
    if stood_in_by(vc::StandIn::Placed, at) == (x, z) {
        vc::StandIn::Placed
    } else {
        vc::StandIn::Of(x, z)
    }
}

/// What the entity's model is drawn without ([`dressed_of`]): the nodes its mounts and its
/// gear hide of its own model, the body regions its gear covers, and of each item it wears
/// the regions the layers above it cover. From what the gear read from its files when it was
/// read and uploaded; a gear model that is not resident yet, or that could not be read, says
/// nothing. A reader's thread answers the same from the same files
/// ([`crate::variants_ahead::read_dressed_ahead`]).
fn dressed(
    model: &Model,
    sockets: &Sockets,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
) -> Dressed {
    dressed_of(model, hidden_nodes(model, sockets, &[]), &|asset: &str| {
        resident.get(asset).and_then(|made| match made {
            Ok(gear) => Some(GearFile::resident(gear.wearable, &gear.gear_hides)),
            Err(_) => None,
        })
    })
}

/// Every model an entity's `model` shows, with the nodes the mounts on it hide: the entity's
/// own model (an empty path), then each attachment ([`shown`]), as its asset, its path and
/// the names hidden on it ([`hidden_nodes`]).
fn shown_with_hidden(model: &Model, sockets: &Sockets) -> Vec<(String, Vec<String>, Vec<String>)> {
    std::iter::once((
        model.asset.clone(),
        Vec::new(),
        hidden_nodes(model, sockets, &[]),
    ))
    .chain(shown(model).into_iter().map(|s| {
        let hidden = hidden_nodes(model, sockets, &s.path);
        (s.asset, s.path, hidden)
    }))
    .collect()
}

/// The separable nodes of every model a world shows, by asset
/// ([`gamecraft_world::Launcher::part_nodes`] of the launcher on an entity whose model it is,
/// and the top round and its variants the host measured in it
/// [`gamecraft_world::TOP_ROUND_NODE`]): what the model is read with, so that the parts are
/// lists of their own. `held` adds the launchers' nodes of the items characters hold, by their
/// model's asset ([`crate::held_item::separable`]): those items are not in the scene's world.
pub(crate) fn separable_of(
    world: &World,
    held: &[(String, Vec<String>)],
) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // The magazine's visible top round is drawn and put out by the simulation, node by node:
    // its nodes are parts too, where the host measured them.
    let top_round = |out: &mut BTreeMap<String, Vec<String>>, asset: String| {
        let top: Vec<String> = world
            .model_nodes(&asset)
            .into_iter()
            .flat_map(|measured| measured.keys())
            .filter(|name| {
                name.as_str() == gamecraft_world::TOP_ROUND_NODE
                    || name.starts_with(gamecraft_world::TOP_ROUND_VARIANT_PREFIX)
            })
            .cloned()
            .collect();
        out.entry(asset).or_default().extend(top);
    };
    for (asset, nodes) in held {
        out.entry(asset.clone())
            .or_default()
            .extend(nodes.iter().cloned());
        top_round(&mut out, asset.clone());
    }
    for e in world.entities() {
        let Some(model) = e.visible_model() else {
            continue;
        };
        let mut assets = Vec::new();
        // The wheels of a vehicle are drawn where the simulation has them, node by node
        // (`crate::wheels`): the file's `wheel_<i>` and `hub_<i>` are parts too.
        if let Some(vehicle) = e.vehicle() {
            let nodes = out.entry(model.asset.clone()).or_default();
            for index in 0..vehicle.wheels.len() {
                nodes.push(gamecraft_world::vehicle_nodes::wheel_node(index));
                nodes.push(gamecraft_world::vehicle_nodes::hub_node(index));
            }
            // The ring and the cradle of a seat's mount turn as the simulation has them
            // (`crate::mounts`): they are parts too.
            for seat in &vehicle.seats {
                if let Some(mount) = &seat.mount {
                    nodes.push(mount.ring.clone());
                    nodes.push(mount.cradle.clone());
                }
                nodes.extend(seat.steering_wheel.as_ref().and_then(|w| w.node.clone()));
            }
        }
        if let Some(launcher) = e.launcher() {
            out.entry(model.asset.clone())
                .or_default()
                .extend(launcher.part_nodes().into_iter().map(str::to_string));
            assets.push(model.asset.clone());
        }
        if let Some(weapons) = e.weapons() {
            for slot in &weapons.slots {
                if let Some(asset) = &slot.model {
                    out.entry(asset.clone())
                        .or_default()
                        .extend(slot.launcher.part_nodes().into_iter().map(str::to_string));
                    assets.push(asset.clone());
                }
            }
        }
        for asset in assets {
            top_round(&mut out, asset);
        }
    }
    // A round's own case comes loose of its own model.
    for (asset, nodes) in round_cases(world) {
        out.entry(asset).or_default().extend(nodes);
    }
    // The nodes a reload by hand moves, where the file has them: the magazine's and the
    // charging handle's ([`crate::reload`]), for a weapon without a clip for it.
    for nodes in out.values_mut() {
        nodes.push(crate::reload::MAGAZINE_NODE.to_owned());
        nodes.push(crate::reload::HANDLE_NODE.to_owned());
        nodes.sort();
        nodes.dedup();
    }
    out
}

/// The set of levels that draw prim `at` of `data`. With the prim's material, it is the key
/// the material of an uploaded prim is kept under ([`ResidentModel::prim_materials`]): what a
/// variant of the model draws its prims with.
pub(crate) fn drawn_at(data: &model::ModelData, at: usize) -> u8 {
    data.lods.drawn_at.get(at).copied().unwrap_or(0)
}

/// The vertices and indices a set of mesh uploads takes: what to reserve room for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MeshRoom {
    vertices: u64,
    indices: u64,
}

impl MeshRoom {
    /// `true` when nothing is to be uploaded.
    fn is_empty(&self) -> bool {
        self.vertices == 0 && self.indices == 0
    }

    /// Adds what `more` takes.
    fn add(&mut self, more: MeshRoom) {
        self.vertices = self.vertices.saturating_add(more.vertices);
        self.indices = self.indices.saturating_add(more.indices);
    }
}

/// The room of the prims of `data` at the indices `draws` keeps: their vertices and their
/// indices, as the uploads hand them to the renderer.
fn room_of(data: &model::ModelData, mut draws: impl FnMut(usize) -> bool) -> MeshRoom {
    let mut room = MeshRoom::default();
    for (at, prim) in data.prims.iter().enumerate() {
        if draws(at) {
            room.add(MeshRoom {
                vertices: prim.positions.len() as u64,
                indices: prim.indices.len() as u64,
            });
        }
    }
    room
}

/// The room [`upload_model`] takes for `data`: one mesh per prim with a material.
fn model_room(data: &model::ModelData) -> MeshRoom {
    room_of(data, |at| {
        data.prims
            .get(at)
            .is_some_and(|prim| data.materials.get(prim.material).is_some())
    })
}

/// The keys of the materials of `data`'s prims as [`upload_model`] keeps them: of each prim
/// with a material, its material and the levels that draw it ([`drawn_at`]).
pub(crate) fn model_keys(data: &model::ModelData) -> BTreeSet<(usize, u8)> {
    data.prims
        .iter()
        .enumerate()
        .filter(|(_, prim)| data.materials.get(prim.material).is_some())
        .map(|(at, prim)| (prim.material, drawn_at(data, at)))
        .collect()
}

/// The room [`build_variant`] takes for `data`, a model read with nodes left out: one mesh per
/// prim whose material the model keeps under the key of it.
pub(crate) fn variant_room(data: &model::ModelData, keys: &BTreeSet<(usize, u8)>) -> MeshRoom {
    room_of(data, |at| {
        data.prims
            .get(at)
            .is_some_and(|prim| keys.contains(&(prim.material, drawn_at(data, at))))
    })
}

/// The room the uploads of [`upload_missing`] take for the assets of `wanted`, each model read
/// as its upload reads it: a model `resident` does not hold yet, as it is ([`model_room`]), and
/// each set of nodes to leave out that is not built yet ([`variant_room`]): from a variant read
/// ahead when there is one that holds ([`VariantsAhead`]), else read here, once, and kept for
/// the upload. A model that cannot be read takes nothing: its upload fails the same way. What a
/// build asks the renderer for, once, before the first of these uploads
/// ([`WorldRenderer::reserved_meshes`]).
fn missing_room(
    wanted: &BTreeMap<String, BTreeSet<Vec<String>>>,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    files: &BTreeMap<String, Vec<u8>>,
    separable: &BTreeMap<String, Vec<String>>,
    ahead: &ModelsAhead,
    variants: &mut VariantsAhead,
) -> MeshRoom {
    let mut room = MeshRoom::default();
    for (asset, sets) in wanted {
        room.add(asset_room(
            asset, sets, resident, files, separable, ahead, variants,
        ));
    }
    room
}

/// The room of one asset of [`missing_room`], with the sets of nodes to leave out of it.
#[allow(clippy::too_many_arguments)] // what the uploads read, each by name
fn asset_room(
    asset: &str,
    sets: &BTreeSet<Vec<String>>,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    files: &BTreeMap<String, Vec<u8>>,
    separable: &BTreeMap<String, Vec<String>>,
    ahead: &ModelsAhead,
    variants: &mut VariantsAhead,
) -> MeshRoom {
    let mut room = MeshRoom::default();
    let parts = separable.get(asset).map_or(&[][..], Vec::as_slice);
    let model = match resident.get(asset) {
        // A model that could not be read or uploaded is not tried again: nothing is uploaded.
        Some(Err(_)) => return room,
        Some(Ok(model)) => Some(model),
        None => None,
    };
    // What a variant of the model draws with: the keys of its prims' materials.
    let keys: BTreeSet<(usize, u8)> = match model {
        Some(model) => model.prim_materials.keys().copied().collect(),
        None => match ahead.read(asset, files, &[], parts) {
            Ok((data, _)) => {
                room.add(model_room(&data));
                model_keys(&data)
            }
            Err(_) => return room,
        },
    };
    for hidden in sets.iter().filter(|hidden| !hidden.is_empty()) {
        if model.is_some_and(|model| model.variants.contains_key(hidden)) {
            continue;
        }
        // The room of the variant: asked of the read made ahead when there is one that
        // holds, else of a read made here, which the upload takes then (one read, not two).
        if let Some(room_of_variant) = variants.room_of(asset, hidden, parts, files) {
            room.add(room_of_variant);
        } else if let Ok((data, _)) = variants.read_here(asset, files, hidden, Regions::NONE, parts)
        {
            room.add(variant_room(&data, &keys));
        }
    }
    room
}

/// The models of the spent cases of the rounds `world`'s entities fire and hold
/// ([`gamecraft_world::named::visit_cases`]), each with the nodes that come loose of it.
fn round_cases(world: &World) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for component in world.entities().flat_map(|e| &e.components) {
        gamecraft_world::named::visit_cases(world, component, &mut |_, case, ejected| {
            let nodes = out.entry(case.asset.clone()).or_default();
            nodes.extend(case.node.as_deref().or(ejected).map(str::to_string));
        });
    }
    out
}

/// Uploads every model the world shows that is not resident yet (one upload per asset, and
/// again after its files change), its images as shared textures of `textures`, and builds how
/// each is drawn with the nodes hidden by the mounts on it ([`ResidentModel::shown`]), once per
/// set of names. A model with `visible: false` is not shown: its asset is uploaded by the
/// rebuild that shows it. The cases of the rounds the world names ([`round_cases`]) go with
/// them, though no entity shows one: a shot throws it at once. Before the first upload, the
/// room of all of them is asked for once ([`missing_room`]; VisionCraft's
/// `Renderer::reserve_meshes`), so that no arena of the renderer grows by copy while a world
/// opens; `reserved` tells what was asked for. Returns a sentence for each set of nodes that
/// could not be hidden (they are drawn then).
// The held items' nodes are one more input of the uploads, beside the world they are not in.
#[allow(clippy::too_many_arguments)]
fn upload_missing(
    r: &mut vc::Renderer,
    world: &World,
    held: &[(String, Vec<String>)],
    resident: &mut BTreeMap<String, Result<ResidentModel, FailedModel>>,
    files: &BTreeMap<String, Vec<u8>>,
    uploads: &mut u64,
    textures: &mut TextureCache,
    reserved: &mut Option<MeshRoom>,
    bytes: &mut u64,
    ahead: &mut ModelsAhead,
    decoded: &mut ImagesAhead,
    variants: &mut VariantsAhead,
) -> Vec<String> {
    let wanted = wanted_models(world);
    let sockets = world.all_model_sockets();
    let separable = separable_of(world, held);
    let mut problems = Vec::new();
    // A model with parts of its own is read here once, for its room and for its upload.
    for asset in wanted.keys().filter(|asset| !resident.contains_key(*asset)) {
        if let Some(parts) = separable.get(asset) {
            ahead.keep(asset, files, parts);
        }
    }
    // Room for every mesh the uploads below take, asked for once before the first of them.
    *reserved = None;
    let room = missing_room(&wanted, resident, files, &separable, ahead, variants);
    if !room.is_empty() {
        r.reserve_meshes(room.vertices, room.indices);
        *reserved = Some(room);
    }
    for (asset, sets) in wanted {
        problems.extend(upload_asset(
            r, &asset, sets, &separable, resident, files, uploads, textures, bytes, ahead, decoded,
            variants,
        ));
    }
    for e in world.entities() {
        upload_worn(
            r,
            e,
            sockets,
            resident,
            files,
            &mut problems,
            bytes,
            variants,
        );
    }
    problems
}

/// The models `world` shows: per asset, the sets of nodes to leave out of it.
fn wanted_models(world: &World) -> BTreeMap<String, BTreeSet<Vec<String>>> {
    // Per asset, the sets of nodes to leave out: the empty set is the model as it is.
    let mut wanted: BTreeMap<String, BTreeSet<Vec<String>>> = BTreeMap::new();
    let sockets = world.all_model_sockets();
    for e in world.entities() {
        let Some(m) = e.visible_model() else {
            continue;
        };
        for (asset, _, hidden) in shown_with_hidden(m, sockets) {
            wanted.entry(asset).or_default().insert(hidden);
        }
        if e.character().is_some() {
            for item in gamecraft_world::gear::resolve(&m.wears).items {
                wanted
                    .entry(item.mesh.to_string())
                    .or_default()
                    .insert(Vec::new());
            }
        }
        if e.character().is_some()
            && let Some(weapons) = e.weapons()
        {
            for slot in &weapons.slots {
                if let Some(asset) = &slot.model {
                    wanted.entry(asset.clone()).or_default().insert(Vec::new());
                }
                // What is mounted on the slot's model, below it: uploaded with its slot, not
                // once another world shows the same asset elsewhere.
                for shown in gamecraft_world::attachments::shown_in(&slot.attachments) {
                    wanted
                        .entry(shown.asset.clone())
                        .or_default()
                        .insert(Vec::new());
                }
            }
        }
    }
    for asset in round_cases(world).into_keys() {
        wanted.entry(asset).or_default().insert(Vec::new());
    }
    wanted
}

/// Uploads the model `asset` where it is not resident, and builds how it is drawn without each
/// of `sets`: the part of [`upload_missing`] that is one model's.
#[allow(clippy::too_many_arguments)]
fn upload_asset(
    r: &mut vc::Renderer,
    asset: &str,
    sets: BTreeSet<Vec<String>>,
    separable: &BTreeMap<String, Vec<String>>,
    resident: &mut BTreeMap<String, Result<ResidentModel, FailedModel>>,
    files: &BTreeMap<String, Vec<u8>>,
    uploads: &mut u64,
    textures: &mut TextureCache,
    bytes: &mut u64,
    ahead: &mut ModelsAhead,
    decoded: &mut ImagesAhead,
    variants: &mut VariantsAhead,
) -> Vec<String> {
    let mut problems = Vec::new();
    if !resident.contains_key(asset) {
        let parts = separable.get(asset).map_or(&[][..], Vec::as_slice);
        let made = upload_model(r, asset, files, textures, parts, ahead, decoded);
        // The read made ahead is spent: the model is on the GPU, or said why not.
        ahead.models.remove(asset);
        if let Ok(model) = &made {
            *uploads += 1;
            *bytes = bytes.saturating_add(model.bytes);
        }
        resident.insert(asset.to_string(), made);
    }
    let Some(Ok(model)) = resident.get_mut(asset) else {
        return problems;
    };
    for hidden in sets {
        if hidden.is_empty() || model.variants.contains_key(&hidden) {
            continue;
        }
        let made = build_variant(model, r, asset, files, &hidden, Regions::NONE, variants);
        if let Ok(variant) = &made {
            *bytes = bytes.saturating_add(variant.bytes);
        }
        if let Err(why) = &made {
            let names: Vec<String> = hidden.iter().map(|h| format!("`{h}`")).collect();
            problems.push(format!(
                "Model `{asset}`: its nodes {} could not be left out ({why}); they are \
                 drawn",
                names.join(", ")
            ));
        }
        model.variants.insert(hidden, made);
    }
    problems
}

/// The body of a character that wears gear is drawn without the nodes the gear hides and
/// without the triangles of the regions it covers ([`dressed`]): the gear's own files are
/// resident now, and name theirs. And since 2026-12-08 each worn item is without the
/// triangles a layer over it covers. The variants are built here, where the files are: from
/// a read a host's thread made ahead when there is one that holds, else read here
/// ([`build_variant`]).
#[allow(clippy::too_many_arguments)] // what the uploads read, each by name
fn upload_worn(
    r: &mut vc::Renderer,
    e: &Entity,
    sockets: &Sockets,
    resident: &mut BTreeMap<String, Result<ResidentModel, FailedModel>>,
    files: &BTreeMap<String, Vec<u8>>,
    problems: &mut Vec<String>,
    bytes: &mut u64,
    variants: &mut VariantsAhead,
) {
    let Some(m) = e.visible_model() else { return };
    if e.character().is_none() || m.wears.is_empty() {
        return;
    }
    let dressed = dressed(m, sockets, resident);
    let Dressed {
        hidden,
        regions,
        items,
    } = &dressed;
    if hidden.is_empty() && regions.is_empty() {
        return;
    }
    let Some(Ok(model)) = resident.get_mut(&m.asset) else {
        return;
    };
    if !hidden.is_empty() && !model.variants.contains_key(hidden) {
        let made = build_variant(model, r, &m.asset, files, hidden, Regions::NONE, variants);
        if let Ok(variant) = &made {
            *bytes = bytes.saturating_add(variant.bytes);
        }
        if let Err(why) = &made {
            problems.push(format!(
                "Model `{}`: its nodes could not be left out ({why}); they are drawn",
                m.asset
            ));
        }
        model.variants.insert(hidden.clone(), made);
    }
    if !regions.is_empty() {
        build_covered(
            model, r, &m.asset, files, hidden, *regions, problems, bytes, variants,
        );
    }
    for item in gamecraft_world::gear::resolve(&m.wears).items {
        let Some(&regions) = items.get(&item.index) else {
            continue;
        };
        let Some(Ok(model)) = resident.get_mut(item.mesh) else {
            continue;
        };
        build_covered(
            model,
            r,
            item.mesh,
            files,
            &[],
            regions,
            problems,
            bytes,
            variants,
        );
    }
}

/// Builds how `model` is drawn with the nodes `hidden` and the regions `regions` left out
/// ([`build_variant`]), once per pair, and keeps it under both ([`ResidentModel::covered`]);
/// a pair already built is kept, and one that could not be is said (the triangles are drawn).
#[allow(clippy::too_many_arguments)]
fn build_covered(
    model: &mut ResidentModel,
    r: &mut vc::Renderer,
    asset: &str,
    files: &BTreeMap<String, Vec<u8>>,
    hidden: &[String],
    regions: Regions,
    problems: &mut Vec<String>,
    bytes: &mut u64,
    variants: &mut VariantsAhead,
) {
    if model
        .covered
        .get(&regions)
        .is_some_and(|sets| sets.contains_key(hidden))
    {
        return;
    }
    let made = build_variant(model, r, asset, files, hidden, regions, variants);
    if let Ok(variant) = &made {
        *bytes = bytes.saturating_add(variant.bytes);
    }
    if let Err(why) = &made {
        let names: Vec<String> = regions.names().map(|n| format!("`{n}`")).collect();
        problems.push(format!(
            "Model `{asset}`: the triangles of its regions {} could not be left out ({why}); \
             they are drawn",
            names.join(", ")
        ));
    }
    model
        .covered
        .entry(regions)
        .or_default()
        .insert(hidden.to_vec(), made);
}

/// Leaves a far item at the level of this frame by its box and its ends: the level of the
/// frame before is kept within a metre of its ends unless the frame is settled. Nothing for an
/// item that has none.
fn place_far_level(
    item: &mut HlodBuilt,
    ends: &[f32],
    distance: LodDistance,
    lod_scale: f32,
    settled: bool,
) {
    if item.item.is_none() {
        return;
    }
    let current = if settled { None } else { item.level };
    let stood_in = !settled && item.stands_in();
    item.level = Some(culling::level_from(
        distance,
        item.bounds,
        ends,
        lod_scale,
        current,
    ));
    item.leaving = if settled || item.stands_in() {
        0
    } else if stood_in {
        vc::FADE_FRAMES
    } else {
        item.leaving.saturating_sub(1)
    };
}

/// Gives a far item its instance, or takes it, when that changed.
fn set_far_shown(lists: &mut Lists<'_>, item: &mut HlodBuilt, shown: bool) {
    let Some(id) = item.item else { return };
    if item.shown != shown {
        let instances: &[Mat4] = if shown { &[Mat4::IDENTITY] } else { &[] };
        lists.instances(id, instances);
        item.shown = shown;
    }
}

/// Makes every road material the world shows that is not resident yet (one per look,
/// however many roads have it, and again after one of its files changes).
fn upload_surfaces(
    r: &mut vc::Renderer,
    world: &World,
    resident: &mut BTreeMap<crate::roads::RoadSurface, Result<ResidentSurface, FailedSurface>>,
    files: &BTreeMap<String, Vec<u8>>,
    decoded: &mut ImagesAhead,
) {
    for surface in wanted_surfaces(world) {
        if resident.contains_key(&surface) {
            continue;
        }
        let made = road_surface::upload_with(r, &surface, files, decoded);
        resident.insert(surface, made);
    }
}

/// The road materials `world` shows, one per look ([`crate::roads::surfaces_of`]).
fn wanted_surfaces(world: &World) -> BTreeSet<crate::roads::RoadSurface> {
    crate::roads::surfaces_of(world.entities())
}

/// Uploads every image the world's decals and road markings show that is not resident yet
/// (one upload per image, and again after its file changes), and again an image whose way of
/// sampling must change: an image that a decal tiles (its `repeat_m` repeats it along the quad)
/// is uploaded to repeat outside 0..1, every other one to clamp to its edge.
fn upload_decals(
    r: &mut vc::Renderer,
    world: &World,
    images: &mut BTreeMap<String, Result<ResidentImage, FailedImage>>,
    files: &BTreeMap<String, Vec<u8>>,
    decoded: &mut ImagesAhead,
) {
    for (image, repeat) in wanted_decals(world) {
        match images.get(&image) {
            // Resident as it must be: kept.
            Some(Ok(resident)) if resident.repeat == repeat => continue,
            // Resident another way: freed, and uploaded again below.
            Some(Ok(resident)) => {
                let texture = resident.texture;
                images.remove(&image);
                r.remove_texture(texture);
            }
            // A failed upload is tried again only when its file changes (`forget_asset`).
            Some(Err(_)) => continue,
            None => {}
        }
        let made = upload_image(r, &image, files, repeat, decoded);
        images.insert(image, made);
    }
}

/// The images `world`'s decals and road markings show, and whether one of them is tiled (the
/// first tiled decal's repeat count stands for the image: the texture only needs to wrap or
/// not).
fn wanted_decals(world: &World) -> BTreeMap<String, bool> {
    let mut wanted: BTreeMap<String, bool> = BTreeMap::new();
    for e in world.entities() {
        if let Some(d) = e.decal() {
            let tiles = wanted.entry(d.image.clone()).or_default();
            *tiles |= DecalKey::of(d).repeats_image();
        }
    }
    for image in crate::roads::marking_images(world) {
        wanted.entry(image).or_insert(false);
    }
    wanted
}

/// Reads the image `path` from the handed-over `files` and uploads it as an sRGB texture
/// that repeats outside 0..1 when `repeat` is set and otherwise clamps to its edge. Errors
/// say why it cannot be drawn.
fn upload_image(
    r: &mut vc::Renderer,
    path: &str,
    files: &BTreeMap<String, Vec<u8>>,
    repeat: bool,
    decoded: &mut ImagesAhead,
) -> Result<ResidentImage, FailedImage> {
    let Some(bytes) = files.get(path) else {
        return Err(
            "its file was not handed to the renderer (the host reads it from the open \
             project's packs; asset.list shows what they hold)"
                .to_string(),
        );
    };
    // Decoded ahead when a host's thread saw these bytes, else here: the same pixels.
    let image = decoded
        .decode(bytes)
        .map_err(|e| format!("the image cannot be read: {e}"))?;
    let texture = r
        .add_texture(&vc::TextureDesc {
            width: image.width,
            height: image.height,
            rgba8: &image.pixels,
            color_space: vc::ColorSpace::Srgb,
            repeat,
        })
        .map_err(|e| format!("the image could not be uploaded: {e}"))?;
    Ok(ResidentImage { texture, repeat })
}

/// Uploads every image the world's sheets show that is not resident yet (one upload per
/// image, however many sheets and entities show it, and again after its file changes).
fn upload_sheet_images(
    r: &mut vc::Renderer,
    world: &World,
    images: &mut BTreeMap<String, Result<ResidentImage, FailedImage>>,
    files: &BTreeMap<String, Vec<u8>>,
    decoded: &mut ImagesAhead,
) {
    let wanted: BTreeSet<&str> = world.sheets.values().map(|s| s.image.as_str()).collect();
    for image in wanted {
        if images.contains_key(image) {
            continue;
        }
        images.insert(
            image.to_string(),
            upload_image(r, image, files, false, decoded),
        );
    }
}

/// A sheet with no image and one frame: what [`SheetLookups::sheet_of`] gives for a name the
/// world does not define, which nothing reaches (it is asked after [`SheetLookups::texture`]
/// found the sheet).
static NO_SHEET: Sheet = Sheet {
    image: String::new(),
    grid: [1, 1],
};

/// What a build counts a sprite as, in [`SheetProblems::shown_by`].
const SPRITE: usize = 0;
/// What it counts a tile map as.
const TILE_MAP: usize = 1;

/// The sheets of a build and what could not be drawn of them, as the build goes.
struct SheetLookups<'a> {
    world: &'a World,
    images: &'a BTreeMap<String, Result<ResidentImage, FailedImage>>,
    seen: SheetProblems,
}

/// What could not be drawn of the sheets in a build: how many sprites and tile maps show each
/// image that cannot be drawn, and which sheets missing from the world were said already.
#[derive(Default)]
struct SheetProblems {
    shown_by: BTreeMap<String, [usize; 2]>,
    said: BTreeSet<String>,
}

impl SheetProblems {
    /// One line per image that cannot be drawn and has something to lose: names it, how many
    /// sprites and tile maps show it and why.
    fn say(
        &self,
        images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
        problems: &mut Vec<String>,
    ) {
        for (image, [sprites, maps]) in &self.shown_by {
            if sprites + maps == 0 {
                continue;
            }
            let why = match images.get(image) {
                Some(Err(why)) => why.clone(),
                // Drawable after all (its file came during the build): the next build shows it.
                Some(Ok(_)) => continue,
                None => "its file was not handed to the renderer (the host reads it from the \
                         open project's packs; asset.list shows what they hold)"
                    .to_string(),
            };
            problems.push(format!(
                "Sheet image `{image}` cannot be drawn, so the {sprites} sprite{} and {maps} \
                 tile map{} that show it are not drawn: {why}",
                if *sprites == 1 { "" } else { "s" },
                if *maps == 1 { "" } else { "s" },
            ));
        }
    }
}

impl SheetLookups<'_> {
    /// The sheet of `name` as the world defines it. Only asked of a sheet [`Self::texture`]
    /// found, so it is one the world defines.
    fn sheet_of(&self, name: &str) -> &Sheet {
        self.world.sheet(name).unwrap_or(&NO_SHEET)
    }

    /// The uploaded texture of the sheet `name` that `e` (a sprite, or a tile map: `kind`)
    /// shows, when the world defines it and its image can be drawn. A sheet the world does
    /// not define is said once, naming the entity; an image that cannot be drawn is counted
    /// among what it costs ([`SheetProblems::say`]).
    fn texture(
        &mut self,
        name: &str,
        e: &Entity,
        kind: usize,
        problems: &mut Vec<String>,
    ) -> Option<vc::TextureId> {
        let Some(sheet) = self.world.sheet(name) else {
            if self.seen.said.insert(name.to_string()) {
                problems.push(format!(
                    "Entity {} \"{}\" shows the sheet \"{name}\", which the world does not \
                     define (sheet.add), so it is not drawn.",
                    e.id, e.name
                ));
            }
            return None;
        };
        match self.images.get(&sheet.image) {
            Some(Ok(image)) => Some(image.texture),
            Some(Err(_)) | None => {
                if let Some(count) = self
                    .seen
                    .shown_by
                    .entry(sheet.image.clone())
                    .or_default()
                    .get_mut(kind)
                {
                    *count += 1;
                }
                None
            }
        }
    }
}

/// The renderer material of a marking look: the paint's colour, or its image tinted by it,
/// blended, matte, one side. Blended with alpha 1, not opaque: the transparent pass tests the
/// depth with greater-or-equal over the reversed-Z buffer, so paint a lift above its road wins
/// every tie with it, where opaque paint would speckle from some 60 m (the buffer tells
/// surfaces apart by 2^-24 of their distance; `docs/decisions.md`, 2026-12-06). A blended
/// material casts no shadow, which paint this thin should not.
fn marking_material(
    look: &crate::roads::MarkingLook,
    texture: Option<vc::TextureId>,
) -> vc::Material {
    vc::Material {
        base_color: look.factor(),
        base_color_map: texture,
        metallic: 0.0,
        roughness: MARKING_ROUGHNESS,
        projection: vc::Projection::Uv,
        alpha_mode: vc::AlphaMode::Blend,
        double_sided: false,
        puddles: false,
        ..Default::default()
    }
}

/// The renderer material of a decal item: the image times the tint, the opacity as alpha,
/// blended or cut out, matte, one side.
fn decal_material(key: &DecalKey, texture: vc::TextureId) -> vc::Material {
    let [r, g, b] = key.tint.map(f32::from_bits);
    vc::Material {
        base_color: [r, g, b, f64::from_bits(key.opacity) as f32],
        base_color_map: Some(texture),
        metallic: 0.0,
        roughness: decals::DECAL_ROUGHNESS,
        projection: vc::Projection::Uv,
        alpha_mode: if key.blend == DecalBlend::Cutout {
            vc::AlphaMode::Cutout {
                threshold: decals::CUTOUT_ALPHA,
            }
        } else {
            vc::AlphaMode::Blend
        },
        double_sided: false,
        puddles: false,
        ..Default::default()
    }
}

/// The blocks of the horizon level that first take over in this frame and so make their
/// merged meshes in it, in block order: those beyond the horizon that wait for their meshes.
/// A settled frame (a picture) takes every one; a live frame the first, however big, and more
/// while their vertices stay within [`LAZY_VERTICES_PER_FRAME`]. The others follow in the
/// frames after: their cells' merged meshes draw meanwhile, the same triangles.
fn to_merge(horizon: &BTreeMap<Cell, HlodBuilt>, settled: bool) -> Vec<Cell> {
    let mut out: Vec<Cell> = Vec::new();
    let mut vertices = 0_usize;
    for block in horizon.values() {
        if block.level != Some(1) {
            continue;
        }
        let Some(pending) = &block.pending else {
            continue;
        };
        let all = vertices.saturating_add(pending.vertices);
        if !settled && !out.is_empty() && all > LAZY_VERTICES_PER_FRAME {
            break;
        }
        out.push(block.key.0);
        vertices = all;
    }
    out
}

/// Removes a far cell's item and its merged meshes (a colour's material is the world's, a
/// model's the model's own: they stay).
fn free_hlod(r: &mut vc::Renderer, built: HlodBuilt) {
    if let Some(item) = built.item {
        r.remove_item(item);
    }
    for id in built.meshes {
        r.remove_mesh(id);
    }
}

/// What one level of detail of a model draws of its uploaded prims: with `node` `None` the
/// parts at rest (those of no mover, and of the movers in `at_rest`, which could not be made),
/// else the parts that move with that animated node.
/// `material` as an entity's emissive override `glow` varies it ([`Scene::glowing`]); the
/// material itself without an override.
fn shining(
    scene: &mut Scene<'_>,
    m: &ResidentModel,
    material: vc::MaterialId,
    glow: Option<&Emissive>,
    variants: &mut [Option<vc::MaterialId>],
) -> vc::MaterialId {
    match glow {
        Some(glow) => scene.glowing(m, material, glow, variants),
        None => material,
    }
}

fn level_parts(
    uploaded: &[Option<(vc::MeshId, vc::MaterialId, u64)>],
    data: &model::ModelData,
    level: usize,
    node: Option<usize>,
    at_rest: &[usize],
) -> ResidentLevel {
    let mut parts = Vec::new();
    let mut skinned = Vec::new();
    let mut triangles = 0u64;
    for (i, (part, &mask)) in uploaded.iter().zip(&data.lods.drawn_at).enumerate() {
        let prim = data.prims.get(i);
        let mover = prim.and_then(|p| p.mover);
        let mine = match node {
            None => mover.is_none_or(|m| at_rest.contains(&m)),
            Some(node) => mover == Some(node),
        };
        if let Some((mesh, material, count)) = part
            && mine
            && mask >> level & 1 == 1
        {
            // A skinned prim is drawn by an item of its own when a character wears the model
            // ([`Scene::add_model_item`]); its triangles count at the level all the same.
            if let Some(skin) = prim.and_then(|p| p.skin) {
                skinned.push((*mesh, *material, skin));
            } else {
                parts.push((*mesh, *material));
            }
            triangles += count;
        }
    }
    ResidentLevel {
        parts,
        skinned,
        triangles,
    }
}

/// One instance of a row of a model, with what poses it.
#[derive(Clone, Copy)]
struct RowRef<'a> {
    asset: &'a str,
    items: &'a [RowItem],
    instances: &'a [Mat4],
    /// Where the instance sits in the list: for an entry of a character group its place in
    /// the list ([`CharacterGroup::listed_at`]), which is not always its place among the ids.
    at: usize,
    slot: Option<usize>,
}

impl Built {
    /// The instances of `entity` that a play (`plays`) or a kick shows on: a character's
    /// attachments (what it holds), and for a kick also the entity's own model when the
    /// entity is not a character (a mounted weapon); for a play every model of the entity,
    /// the character's own body included. Only rows with parts that move; the character's
    /// attachments only when `carried` says so (they are kicked whole while held). An entry
    /// a group's list leaves out (a hidden character's own body) is nobody's row: it is not
    /// drawn, so no play poses it and nobody else's is posed in its place.
    fn rows_of(
        &self,
        entity: EntityId,
        plays: bool,
        carried: bool,
        slot: Option<usize>,
    ) -> impl Iterator<Item = RowRef<'_>> + '_ {
        let held = self.characters.iter().flat_map(move |g| {
            let asset = g
                .model
                .and_then(|i| self.models.get(i))
                .map_or("", |row| row.asset.as_str());
            g.ids
                .iter()
                .enumerate()
                .filter(move |(_, id)| **id == entity)
                .filter(move |&(at, _)| {
                    carried
                        && g.items.iter().any(|i| i.mover.is_some())
                        && (plays || g.mounts.get(at).is_some_and(|m| !m.is_own()))
                        && g.mounts
                            .get(at)
                            .is_none_or(|m| m.slot().is_none_or(|i| Some(i) == slot))
                })
                .filter_map(move |(at, _)| {
                    // Its place in the list, not among the ids.
                    Some((g.listed_at(at)?, g.mounts.get(at).and_then(Mount::slot)))
                })
                .map(move |(at, slot)| RowRef {
                    asset,
                    items: &g.items,
                    instances: &g.instances,
                    at,
                    slot,
                })
        });
        let own = self.models.iter().flat_map(move |row| {
            row.ids
                .iter()
                .enumerate()
                .filter(move |(_, id)| **id == entity)
                .filter(move |&(_, _)| {
                    !row.items.is_empty() && (plays || row.items.iter().any(|i| i.mover.is_none()))
                })
                .map(move |(at, _)| RowRef {
                    asset: &row.asset,
                    items: &row.items,
                    instances: &row.instances,
                    at,
                    slot: None,
                })
        });
        held.chain(own)
    }
}

/// A clip playing: the rig, the clip, how many seconds in, and whether it loops.
type Playing<'a> = (&'a keyframes::Rig, &'a keyframes::Clip, f64, bool);

/// Moves instance `at` of a row ([`RowRef`]): by the kick, and, where a clip plays, the parts
/// of every mover by how far the play turned its node. An instance put anywhere but where its
/// list has it is remembered in `put_back`, with where that is ([`part_poses::PutBack::push`]).
fn pose_row(
    r: &mut vc::Renderer,
    counts: &ListCounts,
    row: RowRef<'_>,
    movers: &[Mover],
    playing: Option<Playing<'_>>,
    kick: Option<Mat4>,
    put_back: &mut part_poses::PutBack<'_, vc::ItemId>,
) {
    let RowRef {
        items,
        instances,
        at,
        ..
    } = row;
    let Some(&rest) = instances.get(at) else {
        return;
    };
    let with_kick = kick.map_or(rest, |k| rest * k);
    let space = playing
        .filter(|(_, _, since, _)| since.is_finite() && *since >= 0.0)
        .map(|(rig, clip, since, looped)| rig.space(&keyframes::sample(rig, clip, since, looped)));
    for item in items {
        let Some(&index) = item.order.get(at) else {
            continue;
        };
        let matrix = match (item.mover, space.as_ref()) {
            (None, _) => with_kick,
            (Some(node), Some(space)) => match movers.iter().find(|m| m.node == node) {
                Some(mover) => with_kick * mover.motion(space),
                None => with_kick,
            },
            (Some(_), None) => with_kick,
        };
        if matrix != rest {
            door::set_instance(r, counts, item.item, index as usize, matrix);
            put_back.push(item.item, index, rest);
        }
    }
}

/// Puts every item of `row` that moves with an animated node where the rig's nodes at
/// `space` have them (the rest with the nodes moved, as [`Mover::motion`] turns them); the
/// other items as they are. An instance put anywhere but where its list has it is remembered
/// in `put_back`.
fn pose_row_in_space(
    r: &mut vc::Renderer,
    counts: &ListCounts,
    row: RowRef<'_>,
    movers: &[Mover],
    space: &[Mat4],
    put_back: &mut part_poses::PutBack<'_, vc::ItemId>,
) {
    let Some(&rest) = row.instances.get(row.at) else {
        return;
    };
    for item in row.items {
        let Some(node) = item.mover else {
            continue;
        };
        let Some(mover) = movers.iter().find(|m| m.node == node) else {
            continue;
        };
        let Some(&index) = item.order.get(row.at) else {
            continue;
        };
        let matrix = rest * mover.motion(space);
        if matrix.is_finite() && matrix != rest {
            door::set_instance(r, counts, item.item, index as usize, matrix);
            put_back.push(item.item, index, rest);
        }
    }
}

/// Puts the parts of the row that move with the animated node `node` where `moved`, a
/// displacement in the model's own axes, takes them from their rest. Whether any was put
/// elsewhere (`put_back`): what the picture then shows.
fn pose_row_node(
    r: &mut vc::Renderer,
    counts: &ListCounts,
    row: RowRef<'_>,
    node: usize,
    moved: Mat4,
    put_back: &mut part_poses::PutBack<'_, vc::ItemId>,
) -> bool {
    let Some(&rest) = row.instances.get(row.at) else {
        return false;
    };
    let matrix = rest * moved;
    if !matrix.is_finite() || matrix == rest {
        return false;
    }
    let mut any = false;
    for item in row.items {
        if item.mover != Some(node) {
            continue;
        }
        let Some(&index) = item.order.get(row.at) else {
            continue;
        };
        door::set_instance(r, counts, item.item, index as usize, matrix);
        put_back.push(item.item, index, rest);
        any = true;
    }
    any
}

fn switch_clip(switch: held::Switch) -> (&'static str, f64) {
    if switch.progress < 0.5 {
        ("holster", switch.progress.clamp(0.0, 0.5) * 2.0)
    } else {
        ("draw", (switch.progress.clamp(0.5, 1.0) - 0.5) * 2.0)
    }
}

/// How big the instance of a node that is out still is, as a share of the model's: small
/// enough that nothing of it shows (the renderer wants an affine matrix, so not zero).
const OUT_SCALE: f32 = 1e-5;

/// Whether a play of `entity` live at `time_s` has a channel on the node `node` of
/// `animation`: the clip of the play, in this model, keys the node and is not over (a clip
/// that has not started does not count). What the simulation holds for the node waits for it.
pub(crate) fn playing_node(
    playback: &Playback,
    entity: EntityId,
    animation: &model::Animation,
    node: usize,
    time_s: f64,
) -> bool {
    playback.plays().iter().any(|play| {
        if play.entity != entity {
            return false;
        }
        let since = time_s - play.start_s;
        if !since.is_finite() || since < 0.0 {
            return false;
        }
        let name = play.clip.name(|n| animation.clip(n).is_some());
        let Some(clip) = animation.clip(name).and_then(|c| animation.clips.get(c)) else {
            return false;
        };
        let fit = playback::fit(f64::from(clip.duration), play.fit_s);
        (play.looped || !fit.over(since))
            && clip.channels.iter().any(|channel| channel.node == node)
    })
}

/// A node's rest turn: its rest matrix with its place left out ([`CarrierNode::axes`]).
fn rest_axes(rest: DMat4) -> DMat4 {
    DMat4::from_cols(rest.x_axis, rest.y_axis, rest.z_axis, glam::DVec4::W)
}

/// The mover an item's parts move with, among the model's; `None` for the parts at rest, a
/// skinned prim, or a mover the model has not (a variant that leaves its node out).
fn mover_of<'a>(m: &'a ResidentModel, item: &RowItem) -> Option<&'a Mover> {
    let node = item.mover?;
    m.movers.iter().find(|mover| mover.node == node)
}

/// Whether a mover draws a node among `nodes` (by base name): its own node, or a node under
/// one of them (the mover's chain ends with that node).
fn mover_is(m: &ResidentModel, mover: &Mover, nodes: &[String]) -> bool {
    let Some(animation) = &m.animation else {
        return false;
    };
    let named = |i: usize| {
        animation
            .names
            .get(i)
            .is_some_and(|name| nodes.iter().any(|n| n == parts::base_name(name)))
    };
    named(mover.node) || mover.chain.iter().any(|&i| named(i))
}

/// The parts of `mover` for an item of its own: a mesh, its material as `of` gives it (the
/// asset's own, or the variant an emissive override makes of it) and where its level ends.
fn mover_parts(
    mover: &Mover,
    until_m: &[f64],
    mut of: impl FnMut(vc::MaterialId) -> vc::MaterialId,
) -> Vec<(vc::MeshId, vc::MaterialId, f32)> {
    let mut out = Vec::new();
    for (level, &end) in mover.levels.iter().zip(until_m) {
        for &(mesh, material) in &level.parts {
            out.push((mesh, of(material), end as f32));
        }
    }
    out
}

impl Mover {
    /// How far the play has turned the parts when the rig's nodes are at `space` (the rig's
    /// model-space matrices at the time): the rest pose is the identity.
    fn motion(&self, space: &[Mat4]) -> Mat4 {
        self.chain
            .iter()
            .zip(&self.rest)
            .fold(Mat4::IDENTITY, |m, (&k, &rest)| {
                m * space.get(k).copied().unwrap_or(Mat4::IDENTITY) * rest
            })
    }

    /// The mover of animated `node` of `animation`, whose rig's rest matrices are `space`:
    /// the chain of animated nodes above it, with the inverses of their rest matrices. `Err`
    /// (and why) when one of them has no inverse.
    fn of(node: usize, animation: &model::Animation, space: &[Mat4]) -> Result<Mover, String> {
        let mut chain = Vec::new();
        let mut next = Some(node);
        // Bounded: every node of the file once.
        for _ in 0..=animation.rig.parents.len() {
            let Some(i) = next else {
                break;
            };
            if animation.animated.contains(&i) {
                chain.push(i);
            }
            next = animation.rig.parents.get(i).copied().flatten();
        }
        chain.reverse();
        let mut rest = Vec::with_capacity(chain.len());
        for &k in &chain {
            let inverse = space.get(k).copied().unwrap_or(Mat4::IDENTITY).inverse();
            if !inverse.is_finite() {
                return Err(format!(
                    "node {k} moves, but its rest transform cannot be turned around (a scale of zero)"
                ));
            }
            rest.push(inverse);
        }
        Ok(Mover {
            node,
            chain,
            rest,
            levels: Vec::new(),
        })
    }
}

/// How bright a muzzle flash's quad glows, cd/m2 per unit of its emissive colour: a fire's.
const FLASH_EMISSIVE_STRENGTH: f32 = 50_000.0;
/// How bright the flash's image glows at its brightest, cd/m2 per unit of its emissive colour:
/// brighter than the plain quad, so that the body burns white and only the rim shows the
/// orange of the image.
const FLASH_SPRITE_EMISSIVE_STRENGTH: f32 = 1_000_000.0;

/// What a picture made of a body that lies still, to make no more of it
/// ([`WorldRenderer::fallen_poses`]).
struct FallenPose {
    fall: collapse_pose::Fall,
    scale: f32,
    /// The model the pose was made for, and which upload of it: another model on the entity,
    /// or the file provided again while the body lies there, makes the pose anew.
    asset: String,
    upload: u64,
    placed: collapse_pose::Placed,
}

/// The counts of how the renderer was given instances since the host's renderer was made:
/// the lists given whole ([`WorldRenderer::instance_lists`]) and the instances written in
/// their place ([`WorldRenderer::instance_writes`]).
#[derive(Default)]
pub(crate) struct ListCounts {
    lists: AtomicU64,
    writes: AtomicU64,
    /// Lists given as a move ([`WorldRenderer::instance_list_moves`]).
    moves: AtomicU64,
    /// Entries of the list of what to put back that were looked at for instances written in
    /// place ([`WorldRenderer::put_back_checks`]).
    checks: AtomicU64,
    /// Instance or palette matrices the door ([`door`]) did not give the renderer: not finite,
    /// or not affine beyond what it writes ([`WorldRenderer::instances_refused`]).
    pub(crate) refused: AtomicU64,
}

/// An item's instance list whole ([`vc::Renderer::set_instances`]), counted in `lists`: a
/// scene change to the renderer, so what a frame gives is counted, not guessed.
fn give_instances(
    lists: &ListCounts,
    renderer: &mut vc::Renderer,
    item: vc::ItemId,
    instances: &[Mat4],
) {
    lists.lists.fetch_add(1, Ordering::Relaxed);
    door::set_instances(renderer, lists, item, instances, false);
}

/// VisionCraft's renderer with the count of the instance lists it was given whole since the
/// host's renderer was made ([`WorldRenderer::instance_lists`]): what a function that walks
/// the scene with needs to give an item's instances whole and count it.
struct Lists<'a> {
    count: &'a ListCounts,
    renderer: &'a mut vc::Renderer,
}

impl Lists<'_> {
    /// An item's instance list whole, counted ([`give_instances`]).
    fn instances(&mut self, item: vc::ItemId, instances: &[Mat4]) {
        give_instances(self.count, self.renderer, item, instances);
    }

    /// The list `held` of an item made `now`: each instance that moved written where it is,
    /// or the list whole ([`move_models::place_list`]).
    fn place(&mut self, item: vc::ItemId, held: &mut Vec<Mat4>, now: &[Mat4]) {
        move_models::place_list(self.count, self.renderer, item, held, now);
    }

    /// The same for a skinned item's instances with their palettes
    /// ([`vc::Renderer::set_skinned_instances`]), or as a move
    /// ([`vc::Renderer::move_skinned_instances`], [`Give::Move`]).
    fn skinned(
        &mut self,
        item: vc::ItemId,
        instances: &[Mat4],
        palettes: &[&[Mat4]],
        give: Give,
    ) -> Result<(), String> {
        let moved = give == Give::Move;
        door::set_skinned_instances(self.renderer, self.count, item, instances, palettes, moved)?;
        if moved {
            self.count.moves.fetch_add(1, Ordering::Relaxed);
        } else {
            self.count.lists.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

/// Milliseconds since `clock`.
fn elapsed_ms(clock: Instant) -> f64 {
    clock.elapsed().as_secs_f64() * 1000.0
}

/// A running clock of a whole build: each [`Lap::take`] says how long the part before it
/// took ([`BuildTimings`]).
struct Lap(Instant);

impl Lap {
    fn start() -> Lap {
        Lap(Instant::now())
    }

    fn take(&mut self) -> f64 {
        let now = Instant::now();
        let ms = (now - self.0).as_secs_f64() * 1000.0;
        self.0 = now;
        ms
    }
}

/// The triangles the view pass of a frame submitted, of the renderer's statistics.
fn forward_triangles(stats: &vc::RenderStats) -> u64 {
    stats
        .pass_triangles
        .iter()
        .find(|(pass, _)| *pass == "forward")
        .map_or(0, |(_, triangles)| *triangles)
}

/// What the renderer divides the distances of the levels by at a quality: its
/// `lod_distance_percent` over 100 (40 low, 50 medium, 100 high, 200 ultra), as its own
/// The renderer's quality for live frames of `quality` with `filter` over the preset's shadow
/// filter and the world's `word` on ambient occlusion. The presets' fast-shading shaders leave
/// holes in surfaces on Intel's Mesa Vulkan driver (seen 2026-11-18 on Iris Xe, Mesa 26.2: the
/// sky shows through a box), and compile the 9- and 16-tap filters as 4 taps, so live frames
/// use the full shaders at every quality. High filters with 16 taps over 3 cm (where it
/// filtered softly with 9 before); low and medium with 4, as they did.
pub(crate) fn live_quality(
    quality: Quality,
    filter: Option<ShadowFilter>,
    word: Option<bool>,
) -> vc::Quality {
    let preset = match quality {
        Quality::Low => vc::Quality::LOW,
        Quality::Medium => vc::Quality::MEDIUM,
        Quality::High => vc::Quality {
            shadow_filter: vc::ShadowFilter::Pcf {
                taps: 16,
                radius_m: crate::shadows::DEFAULT_RADIUS_M as f32,
            },
            ..vc::Quality::HIGH
        },
    };
    let preset = vc::Quality {
        fast_shading: false,
        shadow_filter: filter.map_or(preset.shadow_filter, ShadowFilter::vc),
        ..preset
    };
    with_ambient_occlusion(preset, quality, word)
}

/// `quality` with what a player lays over it ([`LiveTuning`]). The shadows' own filter goes
/// with their level unless one `is_filtered` by hand.
pub(crate) fn tuned(
    mut quality: vc::Quality,
    tuning: &LiveTuning,
    is_filtered: bool,
) -> vc::Quality {
    if let Some(scale) = tuning.render_scale.filter(|s| s.is_finite()) {
        quality.render_scale = scale.clamp(0.5, 1.0) as f32;
    }
    if let Some(level) = tuning.shadows {
        (quality.shadow_resolution, quality.cascades) = match level {
            Quality::Low => (1024, 2),
            Quality::Medium => (2048, 3),
            Quality::High => (2048, 4),
        };
        if !is_filtered {
            quality.shadow_filter = live_quality(level, None, None).shadow_filter;
        }
    }
    quality
}

/// `quality` with the ambient occlusion of frames at GameCraft's `at` under the world's
/// `word` (`Environment::ambient_occlusion`; docs/decisions.md, *Ambient occlusion follows
/// the quality*): none at low, and above it what the renderer's own presets draw, 8 taps at
/// half the resolution at medium and 16 with the sun's contact shadows at high. The world's
/// word wins both ways: `Some(true)` draws the medium preset's at low too, `Some(false)`
/// none anywhere. The radius and the strength stay the renderer's.
pub(crate) fn with_ambient_occlusion(
    mut quality: vc::Quality,
    at: Quality,
    word: Option<bool>,
) -> vc::Quality {
    let (samples, contact_shadows) = if word.unwrap_or(at != Quality::Low) {
        let preset = if at == Quality::High {
            &vc::Quality::HIGH
        } else {
            &vc::Quality::MEDIUM
        };
        (preset.ao_samples, preset.contact_shadows)
    } else {
        (0, false)
    };
    quality.ao_samples = samples;
    quality.contact_shadows = contact_shadows;
    quality
}

/// The renderer's quality for a picture of its own (a shadow `filter` of its own, or no
/// ambient occlusion under the world's `word`): the highest quality's, with the full shaders
/// (the 9- and 16-tap filters and PCSS are compiled only there), the highest preset's shadow
/// filter unless the request names one, and the occlusion the word says at the highest quality.
/// Unused in the browser, where no picture is drawn; kept there so it is checked.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn still_quality(filter: Option<ShadowFilter>, word: Option<bool>) -> vc::Quality {
    let preset = vc::Quality {
        fast_shading: false,
        shadow_filter: filter.map_or(vc::Quality::HIGH.shadow_filter, ShadowFilter::vc),
        ..vc::Quality::HIGH
    };
    with_ambient_occlusion(preset, Quality::High, word)
}

/// `lod_scale` figures it; the view distance (a multiple of every distance, as the quality's
/// share is) is set for each view from its field instead
/// ([`WorldRenderer::view_field_scale`]).
fn quality_lod_scale(quality: &vc::Quality) -> f32 {
    quality.lod_distance_percent.max(1) as f32 / 100.0
}

/// The moon for the renderer: its direction as the world gives it, its phase, and its light on
/// the ground in lux (`light::moon_lux`), which scales its light, its disc and its sky.
fn vc_moon(m: &light::MoonLight) -> vc::Moon {
    let [x, y, z] = m.direction;
    vc::Moon {
        direction: Vec3::new(x as f32, y as f32, z as f32),
        illuminated: m.illuminated as f32,
        waxing: m.waxing,
        illuminance_lux: m.lux as f32,
    }
}

/// A light for the renderer.
fn vc_light(s: &light::Spot) -> vc::Light {
    let [x, y, z] = s.position;
    let [r, g, b] = s.color;
    vc::Light {
        position: Vec3::new(x as f32, y as f32, z as f32),
        kind: match s.cone {
            None => vc::LightKind::Point,
            Some(([x, y, z], cone_deg)) => {
                // Full intensity inside half the cone's half angle, fading to nothing at the
                // cone's edge.
                let outer = (cone_deg / 2.0).to_radians() as f32;
                vc::LightKind::Spot {
                    direction: Vec3::new(x as f32, y as f32, z as f32),
                    inner: outer / 2.0,
                    outer,
                }
            }
        },
        color: Vec3::new(r, g, b),
        intensity: s.lumens as f32,
        range_m: s.range_m as f32,
    }
}

/// Removes everything a build added. The near meshes of the plants it showed stay in the
/// cache until nothing shows them ([`PlantMeshes::settle`]).
fn free(r: &mut vc::Renderer, built: &mut Built, plants: &mut PlantMeshes) {
    built.ponds.clear();
    built.characters.clear();
    built.shapes.clear();
    built.cables.clear();
    built.wheel_cylinders = None;
    built.carriers.clear();
    built.models.clear();
    // The rows that declared reticles are gone with the rows: kept, each rebuild would count
    // a red dot once more (its dot drawn as many times, `tests/slots.rs`).
    built.reticles.clear();
    built.decals.clear();
    built.marking_items = 0;
    built.loads.clear();
    built.stand_ins = None;
    built.followers = None;
    built.glows.clear();
    built.sprites.clear();
    built.sprite_list.clear();
    built.prisms.clear();
    for mut map in built.tile_maps.drain(..) {
        hide_map(r, &mut map);
    }
    for id in built.items.drain(..) {
        r.remove_item(id);
    }
    for id in built.meshes.drain(..) {
        r.remove_mesh(id);
    }
    for id in built.materials.drain(..) {
        r.remove_material(id);
    }
    for id in built.textures.drain(..) {
        r.remove_texture(id);
    }
    for recipe in built.plant_meshes.drain(..) {
        plants.release(&recipe);
    }
    built.colours.clear();
    built.plant_parts.clear();
    built.uploaded = 0;
}

impl Built {
    /// Asks again for the colours and the species' materials the build's items draw with, by
    /// `build`: a part of the scene that stands through a change of the streamed cells was not
    /// built again, and what it shows would go as stale at the end of the change
    /// ([`WorldRenderer::rebuild_parts`]). The far levels do the same for a cell they keep.
    fn ask_again(
        &self,
        r: &mut vc::Renderer,
        colors: &mut BTreeMap<[u32; 3], ColourMaterial>,
        species: &mut BTreeMap<String, PlantMaterials>,
        problems: &mut Vec<String>,
        build: u64,
    ) {
        for color in &self.colours {
            colour_material(r, colors, build, color.map(f32::from_bits));
        }
        for part in &self.plant_parts {
            plant_part_material(
                r,
                species,
                problems,
                build,
                &part.species,
                part.kind,
                part.tint.map(f32::from_bits),
            );
        }
    }
}

/// Uploads a plain mesh.
/// The mesh of a prim as the renderer takes it: with its skin when it has one
/// ([`model::Prim::skin`]), the joints and weights of every vertex against a palette of its
/// skin's joint count, and the triangles `indices` (the prim's own unless a variant leaves
/// some out). An error, never a panic, for a prim whose skin is not the file's or
/// too large for a palette (the reader refuses such a skin before, so its primitives are
/// rigid ones).
fn mesh_of<'a>(
    prim: &'a model::Prim,
    skins: &'a [model::SkinData],
    indices: &'a [u32],
) -> Result<vc::Mesh<'a>, String> {
    let skin = if let Some(at) = prim.skin {
        let joints = skins
            .get(at)
            .ok_or_else(|| format!("a primitive's skin {at} is not among the file's skins"))?
            .joints
            .len();
        if joints == 0 || joints > usize::from(vc::MAX_JOINTS) {
            return Err(format!(
                "a skin of {joints} joints, where a palette holds 1 to {}",
                vc::MAX_JOINTS
            ));
        }
        Some(vc::MeshSkin {
            palette: u16::try_from(joints).unwrap_or(vc::MAX_JOINTS),
            joints: &prim.joints,
            weights: &prim.weights,
        })
    } else {
        None
    };
    // glTF `TANGENT` is not passed on yet: the frame of a normal map comes from the
    // picture's derivatives, as it did before VisionCraft took tangents.
    Ok(vc::Mesh {
        positions: &prim.positions,
        normals: &prim.normals,
        indices,
        face_ids: None,
        uvs: Some(&prim.uvs),
        wind: None,
        skin,
        // The file's `TANGENT` when the whole list came with one: the normal map's frame.
        tangents: (!prim.tangents.is_empty()).then_some(prim.tangents.as_slice()),
    })
}

fn upload_mesh(r: &mut vc::Renderer, m: &MeshData) -> Result<vc::MeshId, String> {
    // No file's tangents here: the mesh's normal map (if any) is shaded in a frame built
    // per pixel from screen-space derivatives.
    r.add_mesh(&ground::vc_mesh(m))
}

/// How a texture is used, which decides its colour space and what is done to it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    /// Base colour: sRGB.
    Base,
    /// Normal map: linear.
    Normal,
    /// Metallic-roughness packed as occlusion-roughness-metallic, the occlusion in red kept.
    OrmWithOcclusion,
    /// Metallic-roughness packed as occlusion-roughness-metallic, red set to 1.
    Orm,
    /// Occlusion in red: linear.
    Occlusion,
    /// Emissive map (glTF's `emissiveTexture`): sRGB.
    Emissive,
}

/// The textures of the models on the GPU, each uploaded once: the same encoded image, used
/// the same way ([`Role`], repeat), is one texture however many models show it, whether the
/// image is a file of the pack's texture store (which the store names by the same hash) or
/// embedded in a `.glb` of its own. VisionCraft's renderer lets many materials use one
/// texture; a model takes a texture in use when it is uploaded ([`TextureCache::take`]) and
/// gives it back when it is freed ([`TextureCache::release`]), and a texture no model uses
/// is removed from the renderer.
#[derive(Default)]
struct TextureCache {
    /// The textures in use by the content hash of their encoded image
    /// ([`gamecraft_project::textures::content_hash`]): another image whose hash collides is
    /// another entry, told apart by its bytes.
    by_hash: BTreeMap<u64, Vec<SharedTexture>>,
    /// Uploads so far: one per distinct image and use.
    uploads: u64,
}

/// A texture on the GPU that models share.
struct SharedTexture {
    /// The encoded image (PNG or JPEG).
    bytes: Vec<u8>,
    /// Repeat outside 0..1; otherwise clamp to the edge.
    repeat: bool,
    /// How it is used, which decides its colour space and what is done to it.
    role: Role,
    id: vc::TextureId,
    /// The models that use it now.
    users: usize,
}

impl TextureCache {
    /// The texture for the image `bytes` used as `role`, repeating or clamping: taken in use
    /// by one more model, and decoded and uploaded when no model uses it yet.
    fn take(
        &mut self,
        r: &mut vc::Renderer,
        bytes: &[u8],
        repeat: bool,
        role: Role,
        decoded: &mut ImagesAhead,
    ) -> Result<vc::TextureId, String> {
        let hash = gamecraft_project::textures::content_hash(bytes);
        let bucket = self.by_hash.entry(hash).or_default();
        if let Some(t) = bucket
            .iter_mut()
            .find(|t| t.bytes == bytes && t.repeat == repeat && t.role == role)
        {
            t.users += 1;
            return Ok(t.id);
        }
        // Decoded ahead when a host's thread saw these bytes, else here: the same pixels.
        let img = decoded.decode(bytes)?;
        let img = if role == Role::Orm {
            model::orm_from_metal_rough(img, false)
        } else {
            img
        };
        let id = r.add_texture(&vc::TextureDesc {
            width: img.width,
            height: img.height,
            rgba8: &img.pixels,
            color_space: if matches!(role, Role::Base | Role::Emissive) {
                vc::ColorSpace::Srgb
            } else {
                vc::ColorSpace::Linear
            },
            repeat,
        })?;
        bucket.push(SharedTexture {
            bytes: bytes.to_vec(),
            repeat,
            role,
            id,
            users: 1,
        });
        self.uploads += 1;
        Ok(id)
    }

    /// A model stops using `id`: the texture is removed from the renderer when no model uses
    /// it. A texture the cache does not hold is left alone.
    fn release(&mut self, r: &mut vc::Renderer, id: vc::TextureId) {
        for bucket in self.by_hash.values_mut() {
            let Some(at) = bucket.iter().position(|t| t.id == id) else {
                continue;
            };
            if let Some(t) = bucket.get_mut(at) {
                t.users = t.users.saturating_sub(1);
                if t.users == 0 {
                    r.remove_texture(id);
                    bucket.remove(at);
                }
            }
            return;
        }
    }

    /// The textures in use.
    fn ids(&self) -> impl Iterator<Item = vc::TextureId> + '_ {
        self.by_hash.values().flatten().map(|t| t.id)
    }
}

/// Reads the model `path` from the handed-over `files`, with the nodes `hidden` left out
/// ([`model::parse_hidden`]): what to upload, and the files it was read from (a new version of
/// one reads it again). The error says why it cannot be drawn, and from which files it was
/// being read.
fn read_model(
    path: &str,
    files: &BTreeMap<String, Vec<u8>>,
    hidden: &[String],
    parts: &[String],
) -> Result<(model::ModelData, Vec<String>), FailedModel> {
    read_model_from(path, &|key: &str| files.get(key), hidden, parts)
}

/// [`read_model`] over any way to look a file up by its path: every file the read asks for
/// goes through `file`, found or not, so that a read made ahead can say what it saw
/// ([`read_model_ahead`]).
pub(crate) fn read_model_from<'a>(
    path: &str,
    file: &dyn Fn(&str) -> Option<&'a Vec<u8>>,
    hidden: &[String],
    parts: &[String],
) -> Result<(model::ModelData, Vec<String>), FailedModel> {
    let not_handed = |why: String, files: Vec<String>| Err(FailedModel { why, files });
    let bytes = match file(path) {
        Some(bytes) => bytes,
        None => {
            return not_handed(
                "its file was not handed to the renderer (the host reads it from the open \
                 project's packs; asset.list shows what they hold)"
                    .to_string(),
                vec![path.to_string()],
            );
        }
    };
    let folder = gamecraft_project::model::folder_of(path);
    let used = std::cell::RefCell::new(vec![path.to_string()]);
    // Why a file the model refers to could not be had, for the error (the first reason wins).
    let missing = std::cell::RefCell::new(None::<String>);
    // The joint map beside the model, when the host handed one over (`rig_check`).
    let map_path = format!("{path}{}", gamecraft_project::rig_check::JOINT_MAP_SUFFIX);
    let joint_map = file(&map_path);
    if joint_map.is_some() {
        used.borrow_mut().push(map_path);
    }
    // The clip list beside the model (`gamecraft_project::retarget`): the motion files its
    // recipes name are read through the `resource` below, so they are files the model was
    // read from too.
    let list_path = format!("{path}{}", gamecraft_project::retarget::LIST_SUFFIX);
    let clip_list = file(&list_path);
    if clip_list.is_some() {
        used.borrow_mut().push(list_path);
    }
    let data = model::parse_with_clips(
        bytes,
        &|f: &str| {
            // A URI is against the model's folder; a texture of the store is `../textures/...`.
            let key = match resolve_uri(folder, f) {
                Ok(inside) => inside,
                Err(why) => {
                    *missing.borrow_mut() = Some(why);
                    format!("{folder}{f}")
                }
            };
            used.borrow_mut().push(key.clone());
            let found = file(&key).cloned();
            if found.is_none() && missing.borrow().is_none() {
                *missing.borrow_mut() = Some(format!(
                    "its file `{key}` was not handed to the renderer (the host reads the files a \
                 model refers to from the pack the world belongs to; asset.list shows what it \
                 holds)"
                ));
            }
            found
        },
        hidden,
        parts,
        joint_map.map(Vec::as_slice),
        clip_list.map(Vec::as_slice),
        // A state machine graph the model names (`asset.extras.gamecraft.locomotion_graph`),
        // handed over by its path in a pack: one the model is read from, so a new version of
        // it reads the model again. Not handed is no error here: the parse says it.
        &|id: &str| {
            let key = gamecraft_project::graphs::graph_path(id);
            let found = file(&key).cloned();
            if found.is_some() {
                used.borrow_mut().push(key);
            }
            found
        },
    );
    let data = match data {
        Ok(data) => data,
        Err(e) => return not_handed(missing.into_inner().unwrap_or(e), used.into_inner()),
    };
    Ok((data, used.into_inner()))
}

/// A model read before a frame needs it, by whoever had the time (a window's reader thread):
/// what [`read_model_ahead`] made of the files it was shown, and what it saw of each file it
/// asked for. The renderer takes it in the place of its own read only while every one of
/// those files is, in what the renderer holds, exactly what the read saw (the bytes, or no
/// file); otherwise it reads the model itself, as it always did. So a model read ahead is
/// drawn as the model read on the frame is, bit for bit, or not used.
#[derive(Clone)]
pub struct ModelAhead {
    path: String,
    /// Every file the read asked for, by its path: its bytes as they were, `None` for one
    /// that was not there.
    seen: BTreeMap<String, Option<Vec<u8>>>,
    /// The nodes it was read with apart ([`separable_of`]).
    parts: Vec<String>,
    read: Result<(model::ModelData, Vec<String>), FailedModel>,
}

impl ModelAhead {
    /// The asset path of the model that was read.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What the model's distinct images cost decoded, by their headers
    /// ([`crate::images_ahead::DecodeBudget::image_cost`]): `None` when the model could not
    /// be read or an image's header cannot be.
    pub fn images_cost(&self) -> Option<u64> {
        let Ok((data, _)) = &self.read else {
            return None;
        };
        let mut seen = BTreeSet::new();
        data.images
            .iter()
            .filter(|bytes| seen.insert(gamecraft_project::textures::content_hash(bytes)))
            .map(|bytes| crate::images_ahead::DecodeBudget::image_cost(bytes))
            .try_fold(0u64, |sum, cost| Some(sum.saturating_add(cost?)))
    }

    /// The model's own images, decoded ahead on plain data for a host's thread
    /// ([`crate::images_ahead::DecodeBudget::decode_image`]): one per distinct image the read
    /// names (two of the same bytes are one image), for the upload's textures, which take
    /// them by their bytes. All of them or none: the budget has room for the model's images
    /// together (`None` when it has not, or for a model that could not be read), as a build
    /// uploads a model whole.
    pub fn decode_images_ahead(
        &self,
        budget: &crate::images_ahead::SharedBudget,
    ) -> Option<Vec<crate::images_ahead::ImageAhead>> {
        let Ok((data, _)) = &self.read else {
            return None;
        };
        let mut seen = BTreeSet::new();
        let images: Vec<(String, Vec<u8>)> = data
            .images
            .iter()
            .filter(|bytes| seen.insert(gamecraft_project::textures::content_hash(bytes)))
            .map(|bytes| (self.path.clone(), bytes.clone()))
            .collect();
        // The sum is reserved once, before any is decoded: all of them or none.
        budget.decode_images(images)
    }

    /// Whether `files` holds every file the read asked for as the read saw it.
    fn holds(&self, files: &BTreeMap<String, Vec<u8>>) -> bool {
        self.seen
            .iter()
            .all(|(key, seen)| files.get(key) == seen.as_ref())
    }
}

/// Reads the model `path` from `files` (asset files by their paths inside a pack's `assets/`
/// folder, as [`WorldRenderer::provide_asset`] takes them), whole and with no node apart,
/// for [`WorldRenderer::provide_model_ahead`]. Plain data in, plain data out: it touches no
/// GPU and no renderer, so a host may call it on a thread of its own while frames are drawn
/// (`docs/design/streaming.md`, *Reading off the frame*).
pub fn read_model_ahead(path: &str, files: &BTreeMap<String, Vec<u8>>) -> ModelAhead {
    read_ahead_with(path, files, &[])
}

/// [`read_model_ahead`] with the nodes `parts` apart ([`crate::renderer::separable_of`]): the
/// read a build makes of a model with parts of its own, for its room and for its upload, made
/// on plain data for a host's thread that knows the parts (`gamecraft_render::makes_of` says
/// which a world gives).
pub fn read_model_ahead_with_parts(
    path: &str,
    files: &BTreeMap<String, Vec<u8>>,
    parts: &[String],
) -> ModelAhead {
    read_ahead_with(path, files, parts)
}

/// [`read_model_ahead`] with the nodes `parts` apart.
fn read_ahead_with(path: &str, files: &BTreeMap<String, Vec<u8>>, parts: &[String]) -> ModelAhead {
    let seen = std::cell::RefCell::new(BTreeMap::new());
    let read = read_model_from(
        path,
        &|key: &str| {
            let found = files.get(key);
            seen.borrow_mut()
                .entry(key.to_string())
                .or_insert_with(|| found.cloned());
            found
        },
        &[],
        parts,
    );
    ModelAhead {
        path: path.to_string(),
        seen: seen.into_inner(),
        parts: parts.to_vec(),
        read,
    }
}

/// Most models read ahead that wait for the build that shows them; one more is dropped, and
/// read by the frame that needs it.
const MAX_MODELS_AHEAD: usize = 256;

/// The models read ahead ([`ModelAhead`]) that no build took yet, and how the models were
/// read so far.
#[derive(Default)]
struct ModelsAhead {
    models: BTreeMap<String, ModelAhead>,
    /// Reads a build took from a read ahead.
    taken: std::cell::Cell<u64>,
    /// Reads a build made itself, of a model whose file was there.
    made: std::cell::Cell<u64>,
}

impl ModelsAhead {
    /// [`read_model`], from the read made ahead when there is one that saw `files` as they
    /// are and read the model whole and with the same nodes apart.
    fn read(
        &self,
        path: &str,
        files: &BTreeMap<String, Vec<u8>>,
        hidden: &[String],
        parts: &[String],
    ) -> Result<(model::ModelData, Vec<String>), FailedModel> {
        if hidden.is_empty()
            && let Some(ahead) = self.models.get(path)
            && ahead.parts == parts
            && ahead.holds(files)
        {
            self.taken.set(self.taken.get().saturating_add(1));
            return ahead.read.clone();
        }
        // A model whose file is not there is not read: there is nothing to count.
        if files.contains_key(path) {
            self.made.set(self.made.get().saturating_add(1));
        }
        read_model(path, files, hidden, parts)
    }

    /// Reads the model `path` with the nodes `parts` apart and keeps the read, for the room it
    /// takes and for its upload: a reader's threads know nothing of a world's parts. Nothing
    /// where the read there is does.
    fn keep(&mut self, path: &str, files: &BTreeMap<String, Vec<u8>>, parts: &[String]) {
        let held = self.models.get(path);
        if !files.contains_key(path)
            || held.is_some_and(|ahead| ahead.parts == parts && ahead.holds(files))
        {
            return;
        }
        self.made.set(self.made.get().saturating_add(1));
        self.models
            .insert(path.to_string(), read_ahead_with(path, files, parts));
    }
}

/// What moves in a model that was read and uploaded: per animated node with triangles of its
/// own, in node order, a [`Mover`] (a node whose chain cannot be turned around leaves its
/// triangles at rest, and is in the second list with why in `warnings`).
fn movers_of(
    data: &model::ModelData,
    uploaded: &[Option<(vc::MeshId, vc::MaterialId, u64)>],
    warnings: &mut Vec<String>,
) -> (Vec<Mover>, Vec<usize>) {
    let mut moving: Vec<usize> = data.prims.iter().filter_map(|p| p.mover).collect();
    moving.sort_unstable();
    moving.dedup();
    let mut at_rest: Vec<usize> = Vec::new();
    let mut movers: Vec<Mover> = Vec::new();
    if let Some(animation) = &data.animation {
        let space = animation.rig.rest_space();
        for &node in &moving {
            match Mover::of(node, animation, &space) {
                Ok(mut mover) => {
                    mover.levels = data
                        .lods
                        .read
                        .drawn
                        .iter()
                        .map(|&level| level_parts(uploaded, data, level, Some(node), &at_rest))
                        .collect();
                    movers.push(mover);
                }
                Err(why) => {
                    warnings.push(why);
                    at_rest.push(node);
                }
            }
        }
    }
    (movers, at_rest)
}

/// The levels of detail of a model that was read and uploaded: per level of the file that
/// draws, the uploaded parts that draw there (a mesh and its material) and their triangles,
/// the parts that move with the file's animation ([`movers_of`]) included; and the coarsest
/// level's parts on the CPU, for the far levels of cells, at rest. `uploaded` and `cpu` are
/// per prim of the data, in its order; `meshes` are the ids uploaded for it, in the order of
/// the `cpu` entries that are `Some`.
fn levels_of(
    data: &model::ModelData,
    uploaded: &[Option<(vc::MeshId, vc::MaterialId, u64)>],
    cpu: &[Option<CpuMesh>],
    meshes: &[vc::MeshId],
    movers: &[Mover],
    at_rest: &[usize],
) -> (Vec<ResidentLevel>, Vec<CpuPart>) {
    let levels: Vec<ResidentLevel> = data
        .lods
        .read
        .drawn
        .iter()
        .enumerate()
        .map(|(at, &level)| {
            let mut rest = level_parts(uploaded, data, level, None, at_rest);
            // The count of what the level draws, the moving parts' included.
            for mover in movers {
                if let Some(moving) = mover.levels.get(at) {
                    rest.triangles += moving.triangles;
                }
            }
            rest
        })
        .collect();
    // The coarsest level's geometry stays on the CPU for the far levels of cells: the parts at
    // rest and the moving ones, as the model stands at rest.
    let coarsest = levels
        .last()
        .into_iter()
        .flat_map(|level| {
            level.parts.iter().copied().chain(
                level
                    .skinned
                    .iter()
                    .map(|&(mesh, material, _)| (mesh, material)),
            )
        })
        .chain(
            movers
                .iter()
                .filter_map(|mover| mover.levels.last())
                .flat_map(|level| level.parts.iter().copied()),
        )
        .filter_map(|(mesh, material)| {
            let at = meshes.iter().position(|&m| m == mesh)?;
            let (positions, normals, uvs, indices) = cpu.get(at).cloned().flatten()?;
            Some(CpuPart {
                positions,
                normals,
                uvs,
                indices,
                material,
            })
        })
        .collect();
    (levels, coarsest)
}

/// Reads the model `path` from the handed-over `files` and uploads it: one mesh and one
/// material per glTF material and set of levels that share them; its images are textures of
/// `textures`, shared with every model that shows them, each taken in use once per role; its
/// levels of detail as the file says them. Errors say why it cannot be drawn, and what it took
/// is given back; a texture that cannot be decoded is left out with a note.
fn upload_model(
    r: &mut vc::Renderer,
    path: &str,
    files: &BTreeMap<String, Vec<u8>>,
    textures: &mut TextureCache,
    parts: &[String],
    ahead: &ModelsAhead,
    decoded: &mut ImagesAhead,
) -> Result<ResidentModel, FailedModel> {
    let (data, used) = ahead.read(path, files, &[], parts)?;
    let mut out = ResidentModel {
        asset: path.to_string(),
        bytes: 0,
        separable: parts.to_vec(),
        levels: Vec::new(),
        bounds: (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        size_m: data.lods.size_m,
        coarsest: Vec::new(),
        read: data.lods.read.clone(),
        movers: Vec::new(),
        animation: data.animation.clone(),
        skins: data.skins.clone(),
        rig: data.rig.clone(),
        rig_missing: data.rig_missing.clone(),
        wearable: data.wearable,
        gear_hides: data.gear_hides.clone(),
        rig_verdict: data.rig_verdict(),
        rig_problems: data.rig_problems(),
        reticles: data.reticles.clone(),
        warnings: data.warnings.clone(),
        meshes: Vec::new(),
        materials: Vec::new(),
        cpu_materials: Vec::new(),
        textures: Vec::new(),
        files: used,
        note: None,
        prim_materials: BTreeMap::new(),
        variants: BTreeMap::new(),
        covered: BTreeMap::new(),
    };
    let mut per_model: BTreeMap<(usize, bool, Role), Option<vc::TextureId>> = BTreeMap::new();
    let mut notes: Vec<String> = Vec::new();
    let mut texture = |r: &mut vc::Renderer,
                       out: &mut ResidentModel,
                       slot: Option<TexRef>,
                       role: Role|
     -> Option<vc::TextureId> {
        let slot = slot?;
        let key = (slot.image, slot.repeat, role);
        if let Some(id) = per_model.get(&key) {
            return *id;
        }
        let made = data
            .images
            .get(slot.image)
            .ok_or_else(|| format!("image {} does not exist", slot.image))
            .and_then(|b| textures.take(r, b, slot.repeat, role, decoded));
        let id = match made {
            Ok(id) => {
                out.textures.push(id);
                Some(id)
            }
            Err(e) => {
                notes.push(format!("image {}: {e}", slot.image));
                None
            }
        };
        per_model.insert(key, id);
        id
    };
    // One mesh and one material per prim (a glTF material and the levels that draw it), as
    // before the levels; each level then lists the prims it draws.
    let mut uploaded: Vec<Option<(vc::MeshId, vc::MaterialId, u64)>> = Vec::new();
    let mut cpu: Vec<Option<CpuMesh>> = Vec::new();
    let mut fail = None;
    for (i, prim) in data.prims.iter().enumerate() {
        let Some(m) = data.materials.get(prim.material) else {
            uploaded.push(None);
            cpu.push(None);
            continue;
        };
        let orm_role = if m.occlusion_image.is_some()
            && m.occlusion_image.map(|t| t.image) == m.metal_rough_image.map(|t| t.image)
        {
            Role::OrmWithOcclusion
        } else {
            Role::Orm
        };
        let maps = MaterialMaps {
            base: texture(r, &mut out, m.base_image, Role::Base),
            normal: texture(r, &mut out, m.normal_image, Role::Normal),
            orm: texture(r, &mut out, m.metal_rough_image, orm_role),
            occlusion: if orm_role == Role::OrmWithOcclusion {
                None
            } else {
                texture(r, &mut out, m.occlusion_image, Role::Occlusion)
            },
            emissive: texture(r, &mut out, m.emissive_image, Role::Emissive),
        };
        let made = model_material(m, maps);
        out.cpu_materials.push(made);
        let material = r.add_material(&made);
        out.materials.push(material);
        // What this prim draws with when some of the model's nodes are hidden.
        let mask = drawn_at(&data, i);
        out.prim_materials.insert((prim.material, mask), material);
        let mesh = mesh_of(prim, &data.skins, &prim.indices).and_then(|mesh| r.add_mesh(&mesh));
        match mesh {
            Ok(mesh) => {
                out.meshes.push(mesh);
                out.bytes += mesh::packed_bytes(prim.positions.len(), prim.indices.len());
                // The box of the mesh as the renderer holds it (its vertices), for the count.
                for p in &prim.positions {
                    let p = Vec3::from(*p);
                    out.bounds.0 = out.bounds.0.min(p);
                    out.bounds.1 = out.bounds.1.max(p);
                }
                cpu.push(Some((
                    prim.positions.clone(),
                    prim.normals.clone(),
                    prim.uvs.clone(),
                    prim.indices.clone(),
                )));
                uploaded.push(Some((mesh, material, (prim.indices.len() / 3) as u64)));
            }
            Err(e) => {
                fail = Some(format!("a mesh could not be uploaded: {e}"));
                break;
            }
        }
    }
    if let Some(why) = fail {
        let files = out.files.clone();
        out.free(r, textures);
        return Err(FailedModel { why, files });
    }
    // What moves: the animated nodes with triangles of their own, in node order. A node
    // whose chain cannot be turned around leaves its triangles at rest.
    let (movers, at_rest) = movers_of(&data, &uploaded, &mut out.warnings);
    out.movers = movers;
    out.bytes += out
        .textures
        .iter()
        .map(|&id| r.texture_bytes(id))
        .fold(0_u64, u64::saturating_add);
    let (levels, coarsest) = levels_of(&data, &uploaded, &cpu, &out.meshes, &out.movers, &at_rest);
    out.levels = levels;
    out.coarsest = coarsest;
    if !notes.is_empty() {
        out.note = Some(format!(
            "some textures could not be read and are left out ({})",
            notes.join("; ")
        ));
    }
    Ok(out)
}

/// Builds how `model` is drawn with the nodes `hidden` left out, and with the triangles of
/// the skinned prims that lie in the body regions `regions` ([`gamecraft_world::gear`]:
/// what a layer worn over the model covers of it): the model read without the nodes, each
/// part that is left is uploaded with the material the model already has for it. A skinned
/// prim keeps its vertices and loses the indices of the triangles whose region is covered
/// ([`gamecraft_world::gear::triangle_regions`]); a rigid prim has no region and stays whole.
/// For no region nothing is filtered, and the variant is as it was before 2026-12-08.
///
/// The read, and the cut of its triangles, come from a variant a host's thread read ahead
/// ([`VariantsAhead::take`]) when there is one that saw the files as the renderer holds them
/// and read the model with the same nodes apart; otherwise the model is read here, as before
/// 2026-12-28, and the read is kept for the cuts that follow of it ([`VariantsAhead::read_here`]).
/// The same read either way, so the picture is the same. The meshes are the model's, to free
/// with it. `Err` says why they could not be left out.
fn build_variant(
    model: &mut ResidentModel,
    r: &mut vc::Renderer,
    path: &str,
    files: &BTreeMap<String, Vec<u8>>,
    hidden: &[String],
    regions: Regions,
    variants: &mut VariantsAhead,
) -> Result<Variant, String> {
    let (data, cut) = match variants.take(path, hidden, regions, &model.separable, files) {
        Some(Taken::Read { data, cut }) => (data, cut),
        Some(Taken::Failed(why)) => return Err(why),
        None => variants
            .read_here(path, files, hidden, regions, &model.separable)
            .map_err(|failed| failed.why)?,
    };
    let data = &*data;
    let mut uploaded: Vec<Option<(vc::MeshId, vc::MaterialId, u64)>> = Vec::new();
    let mut cpu: Vec<Option<CpuMesh>> = Vec::new();
    let mut meshes: Vec<vc::MeshId> = Vec::new();
    // Per level of detail, the triangles the regions cover.
    let covered: Vec<u64> = cut.covered;
    let mut bytes = 0_u64;
    let mut fail = None;
    for (i, prim) in data.prims.iter().enumerate() {
        let mask = drawn_at(data, i);
        let Some(&material) = model.prim_materials.get(&(prim.material, mask)) else {
            uploaded.push(None);
            cpu.push(None);
            continue;
        };
        // The triangles of a skinned prim that are drawn: those of a region nobody covers
        // ([`crate::variants_ahead::cut_of`]); the file's own for the rest.
        let indices: &[u32] = cut
            .indices
            .get(i)
            .and_then(Option::as_deref)
            .unwrap_or(&prim.indices);
        let mesh = mesh_of(prim, &data.skins, indices).and_then(|mesh| r.add_mesh(&mesh));
        match mesh {
            Ok(mesh) => {
                meshes.push(mesh);
                bytes += mesh::packed_bytes(prim.positions.len(), indices.len());
                cpu.push(Some((
                    prim.positions.clone(),
                    prim.normals.clone(),
                    prim.uvs.clone(),
                    indices.to_vec(),
                )));
                uploaded.push(Some((mesh, material, (indices.len() / 3) as u64)));
            }
            Err(e) => {
                fail = Some(format!("a mesh could not be uploaded: {e}"));
                break;
            }
        }
    }
    if let Some(why) = fail {
        for id in meshes {
            r.remove_mesh(id);
        }
        return Err(why);
    }
    model.meshes.extend(meshes.iter().copied());
    let (movers, at_rest) = movers_of(data, &uploaded, &mut model.warnings);
    let (levels, coarsest) = levels_of(data, &uploaded, &cpu, &meshes, &movers, &at_rest);
    Ok(Variant {
        levels,
        coarsest,
        bytes,
        movers,
        covered,
    })
}

/// The indices of the skinned prim `prim` whose triangles are drawn under `regions`, the set
/// a layer worn over it covers: a triangle lies in the region whose joints weigh most on its
/// corners, by the names the skin's rows follow, and one in a region of the set is left out
/// ([`Regions::hides`]). The order of the rest is the file's.
pub(crate) fn kept_triangles(
    data: &model::ModelData,
    prim: &model::Prim,
    regions: Regions,
) -> Vec<u32> {
    let names = prim
        .skin
        .and_then(|skin| data.skins.get(skin))
        .map_or(&[][..], |skin| skin.follows.as_slice());
    let of_triangle =
        gamecraft_world::gear::triangle_regions(names, &prim.joints, &prim.weights, &prim.indices);
    let mut kept = Vec::with_capacity(prim.indices.len());
    for (triangle, region) in prim.indices.as_chunks::<3>().0.iter().zip(of_triangle) {
        if !regions.hides(region) {
            kept.extend_from_slice(triangle);
        }
    }
    kept
}

/// The uploaded textures of a model's material.
struct MaterialMaps {
    base: Option<vc::TextureId>,
    normal: Option<vc::TextureId>,
    orm: Option<vc::TextureId>,
    occlusion: Option<vc::TextureId>,
    emissive: Option<vc::TextureId>,
}

/// The renderer material of a glTF material. Ported from `model_material` of VisionCraft's
/// `apps/visioncraft/src/library.rs` (MIT): glass as the renderer's thin glass, a masked
/// double-sided material lit as leaves, blending as blending; here also the normal map's scale,
/// a separate occlusion map, the emissive colour in cd/m2 ([`GLTF_EMISSIVE_CD_M2`]), the
/// occlusion map's strength and a transmission as thin glass (`design/projects.md`, *What a
/// glTF file may assume*).
fn model_material(m: &ModelMaterial, maps: MaterialMaps) -> vc::Material {
    let mut out = vc::Material {
        base_color: m.base_color,
        metallic: m.metallic,
        roughness: m.roughness,
        projection: vc::Projection::Uv,
        double_sided: m.double_sided,
        ..Default::default()
    };
    if m.transmission > 0.0 {
        // `KHR_materials_transmission` as the renderer's thin glass: the base colour is the
        // tint and the opacity is what is not transmitted (times the coverage alpha of a
        // blended material). A transmission texture is not read, said when the file was read.
        let coverage = if m.alpha == Alpha::Blend {
            m.base_color[3]
        } else {
            1.0
        };
        out.base_color[3] = ((1.0 - m.transmission) * coverage).clamp(0.0, 1.0);
        out.surface = vc::Surface::Glass;
        out.metallic = 0.0;
        out.roughness = m.roughness.min(0.15);
        return out;
    }
    if m.glass {
        // The renderer's glass: `base_color.rgb` is the tint, alpha the opacity.
        let opacity = if m.alpha == Alpha::Blend {
            m.base_color[3]
        } else {
            0.12
        };
        out.base_color[3] = opacity.clamp(0.05, 0.6);
        out.surface = vc::Surface::Glass;
        out.metallic = 0.0;
        out.roughness = m.roughness.min(0.15);
        return out;
    }
    out.base_color_map = maps.base;
    out.normal_map = maps.normal;
    out.relief = m.normal_scale;
    out.orm_map = maps.orm;
    out.occlusion_map = maps.occlusion;
    out.occlusion_strength = m.occlusion_strength;
    out.emissive = m.emissive;
    out.emissive_strength = m.emissive_strength * GLTF_EMISSIVE_CD_M2;
    // The file's `emissiveTexture`: the surface emits `emissive * strength * texel` (sRGB).
    out.emissive_map = maps.emissive;
    match m.alpha {
        Alpha::Opaque => {}
        Alpha::Mask(t) => {
            out.alpha_mode = vc::AlphaMode::Cutout { threshold: t };
            out.foliage = m.double_sided;
        }
        Alpha::Blend => out.alpha_mode = vc::AlphaMode::Blend,
    }
    out
}

/// The box of everything with a place that a build of `world` draws: [`camera::world_bounds`]
/// (the terrain and every entity from its base to its top) grown by the box of every model
/// entity whose file is resident, since how tall a model is is in its file, not in the
/// document. A model is turned about y only, so its reach across is its greater half-width
/// on every side. A failed model draws a small box at its base: inside the document's box.
/// Corners that overflow are left out; the camera treats a box that is not finite as no scene.
fn scene_box(
    world: &World,
    heights: Option<&HeightField>,
    models: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
) -> Option<(DVec3, DVec3)> {
    let (mut lo, mut hi) = camera::world_bounds(world, heights);
    if !lo.is_finite() || !hi.is_finite() {
        return None;
    }
    for e in world.entities() {
        let Some(m) = e.model() else {
            continue;
        };
        let Some(Ok(model)) = models.get(&m.asset) else {
            continue;
        };
        let (b0, b1) = model.bounds;
        let across = b0.x.abs().max(b1.x.abs()).max(b0.z.abs()).max(b1.z.abs());
        let (across, y0, y1) = (
            f64::from(across) * e.scale.x.abs().max(e.scale.z.abs()),
            f64::from(b0.y) * e.scale.y,
            f64::from(b1.y) * e.scale.y,
        );
        let base = DVec3::from_array(e.position);
        if !across.is_finite() || !y0.is_finite() || !y1.is_finite() {
            continue;
        }
        let low = base + DVec3::new(-across, y0.min(y1).min(0.0), -across);
        let high = base + DVec3::new(across, y0.max(y1).max(0.0), across);
        if low.is_finite() && high.is_finite() {
            lo = lo.min(low);
            hi = hi.max(high);
        }
    }
    Some((lo, hi))
}

/// The mean height of the height field's border samples: the endless ground's height, so the
/// land runs on at the level the terrain ends.
fn border_mean(h: &HeightField) -> f64 {
    let (cols, rows) = (h.cols(), h.rows());
    let (last_col, last_row) = (cols.saturating_sub(1), rows.saturating_sub(1));
    let mut sum = 0.0;
    let mut n = 0usize;
    let mut add = |c: usize, r: usize| {
        if let Some(v) = h.sample(c, r) {
            sum += f64::from(v);
            n += 1;
        }
    };
    for c in 0..cols {
        add(c, 0);
        add(c, last_row);
    }
    for r in 1..last_row {
        add(0, r);
        add(last_col, r);
    }
    if n == 0 { 0.0 } else { sum / n as f64 }
}

/// What a shape draws as along the entity's own axes: a box by its size times the entity's
/// scale, axis by axis; a sphere or a cylinder, which has one width, by the middle of the three
/// scales for its width (and the y scale for a cylinder's height), as the simulation collides
/// with it.
pub(crate) fn shape_size(e: &Entity, shape: &Shape) -> [f64; 3] {
    let round = e.scale.middle() * shape.size[0];
    match shape.kind {
        ShapeKind::Box => e.scale.times(shape.size),
        ShapeKind::Cylinder => [round, shape.size[1] * e.scale.y, round],
        ShapeKind::Sphere => [round; 3],
        // A prism's mesh is in metres already: it is placed unscaled.
        ShapeKind::Prism => [1.0; 3],
    }
}

/// The walls and roof of `e`'s prism, in metres in the entity's own frame (its rings scaled by
/// its scale, its height by the scale along y; a prism on the terrain with its walls down to
/// the ground under their corners, over `ground`: the surface the physics and the navigation
/// read, [`gamecraft_world::Shape::surface`]), and how far it reaches along its own axes,
/// which the far levels inset it by. `None` for rings the document should have refused.
fn prism_surface(
    e: &Entity,
    shape: &Shape,
    ground: Option<&HeightField>,
) -> Option<(MeshData, [f32; 3])> {
    let surface = shape.surface(e, ground, false).ok()?;
    let positions: Vec<[f32; 3]> = surface
        .positions
        .iter()
        .map(|p| p.map(|v| v as f32))
        .collect();
    let normals: Vec<[f32; 3]> = surface
        .normals
        .iter()
        .map(|n| n.map(|v| v as f32))
        .collect();
    let indices: Vec<u32> = surface.indices;
    if positions.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let size = e.scale.times(shape.extent());
    Some((
        MeshData {
            positions,
            normals,
            indices,
            uvs: None,
        },
        size.map(|v| v as f32),
    ))
}

/// Merges the walls and the roof of the prism `e` draws into `merged`, where the entity
/// places them: what an item of the prisms holds ([`Scene::prisms`]), made again where the
/// ground under its corners moved ([`WorldRenderer::rebuild_ground`]). `None` when the walls
/// could not be made; else whether they went in (`false` when the mesh is full).
fn merge_prism(
    merged: &mut hlod::Merged,
    e: &Entity,
    ground: Option<&HeightField>,
) -> Option<bool> {
    let shape = e.visible_shape()?;
    let (mesh, size) = prism_surface(e, shape, ground)?;
    Some(merged.push_mesh_sized(&mesh, placement_of(e, [1.0; 3]), size))
}

/// Why `e`'s prism has no walls: the sentence of the surface that could not be made.
fn prism_problem(e: &Entity, shape: &Shape, ground: Option<&HeightField>) -> String {
    shape
        .surface(e, ground, false)
        .err()
        .unwrap_or_else(|| "its rings are not finite".to_owned())
}

/// What a model draws as along the entity's own axes: the model's own scale times the entity's,
/// axis by axis.
pub(crate) fn model_size(e: &Entity, model: &Model) -> [f64; 3] {
    e.scale.times([model.scale; 3])
}

/// A model-to-world transform: scale, then a turn of `yaw_deg` about +Y, then a move to the
/// base `position`. What an upright entity draws with ([`placement_of`]).
pub(crate) fn placement(position: [f64; 3], yaw_deg: f64, scale: [f64; 3]) -> Mat4 {
    glam::DMat4::from_scale_rotation_translation(
        DVec3::from_array(scale),
        DQuat::from_rotation_y(deg_to_rad(yaw_deg)),
        DVec3::from_array(position),
    )
    .as_mat4()
}

/// Where entity `e` draws a source scaled by `scale` along its own axes: at its position,
/// turned as it is (yaw, pitch and roll) and scaled. An upright entity gets the transform of
/// its yaw, to the bit, as before it could be tilted; a tilted one the same quaternion the
/// simulation turns its collider with (glTF's and VisionCraft's `[x, y, z, w]`).
pub(crate) fn placement_of(e: &Entity, scale: [f64; 3]) -> Mat4 {
    let orientation = e.orientation();
    if orientation.is_upright() {
        return placement(e.position, orientation.yaw_deg, scale);
    }
    glam::DMat4::from_scale_rotation_translation(
        DVec3::from_array(scale),
        orientation.quaternion(),
        DVec3::from_array(e.position),
    )
    .as_mat4()
}

/// Which of the two instances a character item takes: `posed` on a skeleton of the engine's, or
/// drawn as a whole.
fn instance_by(posed: bool) -> fn(&Entity, Body, Option<&BodyMotion>) -> Mat4 {
    if posed {
        posed_instance
    } else {
        whole_instance
    }
}

/// The instance of what is **posed on a skeleton** of the engine's: a body drawn by its own rig,
/// the gear skinned on that skeleton, and everything placed by a joint of the pose (its
/// sockets, a rigid item on one, what its hands hold, its elbows, the picture it gets up
/// from). One that has fallen stands in the box of its fall alone (`docs/design/death.md`,
/// *The picture*): its fit puts the pose in the box's own coordinates. `motion` is what the
/// host handed over for the body; `None` is one the host says nothing of.
///
/// What is **not** posed takes [`whole_instance`], and a group of characters says which of the
/// two its items take ([`CharacterGroup::instance_of`]). There is no third function and no
/// flag: until 2026-12-31 one function served both and gave the second where nothing else was
/// asked for, so the helmet and the rifle of a body that fell were drawn half its length off.
fn posed_instance(e: &Entity, body: Body, motion: Option<&BodyMotion>) -> Mat4 {
    match fall_of(e, motion) {
        Some(fall) => fall.instance(),
        None => unfallen_instance(e, body, motion),
    }
}

/// The instance of a character drawn **as a whole**, by no skeleton of the engine's: a capsule,
/// a stand-in, a model the engine cannot pose, and what stands on such a body or on a posed one
/// by a place at rest (a socket under no joint). One that has fallen turns with the box of its
/// fall as one piece, its feet at the box's sole end and no taller than the box is long
/// ([`collapse_pose::Fall::whole`]), so a rigid item on it stays where it sits on the model.
/// Never for a matrix that a joint, a fit or a palette is multiplied with: that is
/// [`posed_instance`].
fn whole_instance(e: &Entity, body: Body, motion: Option<&BodyMotion>) -> Mat4 {
    match fall_of(e, motion) {
        Some(fall) => {
            let (scale, _) = drawn_size(e, body);
            fall.instance()
                * fall.whole(
                    Vec3::splat(scale as f32),
                    e.character().map_or(0.0, |c| c.height_m) as f32,
                )
        }
        None => unfallen_instance(e, body, motion),
    }
}

/// The fall the character `e` is drawn in: the record the host handed over, for one that is
/// down. Not for a body in a seat, which slumps there and never falls
/// ([`crate::seated::Skeleton::slumps`]).
fn fall_of(e: &Entity, motion: Option<&BodyMotion>) -> Option<collapse_pose::Fall> {
    motion
        .filter(|m| !m.seat.is_seated())
        .and_then(|m| m.fall)
        .filter(|_| e.is_down())
}

/// Where a character that has no fall is drawn, posed or not. A body in a seat stands upright
/// where the seat has it, down or not: one that goes down in a seat slumps in it (since
/// 2026-12-28: until then it lay on its side from the seat's base, through the wall of the
/// car), and its helmet, its sockets and what it holds are where it is (review 2 of the slump).
/// One dragged by its shoulders lies on its back under its holder's hands, its head towards the
/// holder, its pelvis and its heels on the ground ([`crate::drag`]): not on its side as one
/// that is down for any other reason, whose upper shoulder and heel hang in the air.
fn unfallen_instance(e: &Entity, body: Body, motion: Option<&BodyMotion>) -> Mat4 {
    let (scale, radius_m) = drawn_size(e, body);
    if e.is_down() && !motion.is_some_and(|m| m.seat.is_seated()) {
        return match motion.filter(|m| m.dragged) {
            Some(m) => lying_back(e.position, e.rotation_y_deg, scale, m.dragged_normal),
            None => lying(e.position, e.rotation_y_deg, radius_m, scale),
        };
    }
    placement_of(e, [scale; 3])
}

/// The scale a character item draws `e` at, and the radius its body lies on, metres.
fn drawn_size(e: &Entity, body: Body) -> (f64, f64) {
    match body {
        Body::Capsule { radius_m } => (1.0, radius_m),
        Body::Model { size } => (
            size * e.model().map_or(1.0, |m| m.scale) * e.scale.middle(),
            e.character().map_or(0.0, |c| c.radius_m),
        ),
    }
}

/// A downed character's transform: the body, scaled by `scale`, lies on its side, its feet at
/// `position`, its head to the left of where it faced, and its side resting on the ground.
fn lying(position: [f64; 3], yaw_deg: f64, radius_m: f64, scale: f64) -> Mat4 {
    glam::DMat4::from_scale_rotation_translation(
        DVec3::splat(scale),
        DQuat::from_rotation_y(deg_to_rad(yaw_deg)) * DQuat::from_rotation_z(deg_to_rad(LYING_DEG)),
        DVec3::from_array(position) + DVec3::new(0.0, radius_m, 0.0),
    )
    .as_mat4()
}

/// A body on its back, dragged by its shoulders ([`crate::drag`]): its feet at `position`,
/// its head along the way the simulation's lying yaw says (the left of that yaw, as for a
/// body on its side), its face up, its axis [`crate::drag::DRAGGED_AXIS_M`] over the ground,
/// turned about its feet onto the plane whose upward normal is `normal`
/// ([`gamecraft_sim::Sim::lying_normal`]), so it lies on a slope; level without one.
fn lying_back(position: [f64; 3], yaw_deg: f64, scale: f64, normal: Option<[f64; 3]>) -> Mat4 {
    // The body's up (its feet to its head) is to lie along the left of the lying yaw: with
    // the body turned onto its back about its own x, its up is its local +z, which a yaw of
    // `yaw_deg - 90` sends there. The turn onto the slope's plane comes last: it takes the
    // body's up (its face, the sky's way) onto the normal.
    let onto = normal
        .map(DVec3::from_array)
        .filter(|n| n.is_finite() && n.length_squared() > 1e-12)
        .map(|n| DQuat::from_rotation_arc(DVec3::Y, n.normalize()));
    glam::DMat4::from_scale_rotation_translation(
        DVec3::splat(scale),
        onto.unwrap_or(DQuat::IDENTITY)
            * DQuat::from_rotation_y(deg_to_rad(yaw_deg - 90.0))
            * DQuat::from_rotation_x(deg_to_rad(LYING_DEG)),
        DVec3::from_array(position) + DVec3::new(0.0, crate::drag::DRAGGED_AXIS_M, 0.0),
    )
    .as_mat4()
}

/// The two line vertices of a segment, as the renderer wants them.
fn line_pair(s: &Segment) -> [vc::LineVertex; 2] {
    let vertex = |p: [f64; 3]| vc::LineVertex {
        position: [p[0] as f32, p[1] as f32, p[2] as f32],
        color: s.rgba,
        width: s.width_px,
    };
    [vertex(s.from), vertex(s.to)]
}

/// [`line_pair`] of a piece whose colour runs from its start's to its end's.
fn fading_pair(t: &effects::Fading) -> [vc::LineVertex; 2] {
    let [start, end] = line_pair(&t.start);
    [
        start,
        vc::LineVertex {
            color: t.end_rgba,
            ..end
        },
    ]
}

/// What a round's fire is drawn against ([`effects::Seen`]) in a picture `height_px` tall from
/// `eye` through the projection `proj`, exposed at `ev`.
fn seen_from(proj: Mat4, eye: [f64; 3], height_px: u32, ev: f64) -> effects::Seen {
    effects::Seen {
        eye: DVec3::from_array(eye),
        px_per_m: f64::from(proj.y_axis.y.abs()) * 0.5 * f64::from(height_px),
        height_px,
        ev,
    }
}

/// One rebuild in progress.
struct Scene<'a> {
    r: &'a mut vc::Renderer,
    built: &'a mut Built,
    /// What the simulation has of the characters' bodies ([`BodyMotion`]): a character that
    /// has fallen has its stand-in drawn in the box of its fall.
    bodies: &'a BTreeMap<EntityId, BodyMotion>,
    problems: &'a mut Vec<String>,
    /// The materials of plain colours, by the colour's bits: the world's
    /// ([`WorldRenderer::colour_materials`]), one made when a build first asks for the colour.
    colors: &'a mut BTreeMap<[u32; 3], ColourMaterial>,
    /// The variants of models' materials that glow with an `emissive` override for the far
    /// levels ([`WorldRenderer::glow_materials`]), made when a build first asks for one.
    glows: &'a mut BTreeMap<GlowKey, GlowMaterial>,
    /// Every species' textures and the materials of its plant parts
    /// ([`WorldRenderer::plant_species`]), made when a build first asks for the species.
    plants: &'a mut BTreeMap<String, PlantMaterials>,
    /// The farthest levels of the world's plants ([`WorldRenderer::coarsest`]): what a merge
    /// of a far level takes the plants' triangles from.
    coarsest: &'a mut plants::Coarsest,
    /// This build's number, stamped on every colour, every glowing variant and every species
    /// it asks for.
    build: u64,
    /// The revision of the assets ([`WorldRenderer::assets_revision`]): what a glowing
    /// variant is keyed by, so another file of an asset is another variant.
    revision: u64,
    /// The sun's shadow cascades of the last frame, when a frame was drawn: a far item made
    /// now is told at once from which cascade it casts, before its first frame.
    cascades: Option<shadows::Cascades>,
    /// The cooked far levels of the project ([`far_cache`]): a cell's merged meshes come from
    /// its file when the host keeps them and it matches.
    cache: &'a mut far_cache::FarCache,
    /// The near meshes of plant recipes, kept from one build to the next
    /// ([`WorldRenderer::plant_meshes`]).
    plant_meshes: &'a mut PlantMeshes,
    /// What the builds uploaded since the renderer was made
    /// ([`WorldRenderer::terrain_chunk_uploads`]).
    uploads: &'a mut UploadCounts,
    /// The renderer's counts ([`WorldRenderer::instance_lists`]): what the door counts a
    /// refused matrix in ([`door`]).
    counts: &'a ListCounts,
}

/// What the scene's builds uploaded since the renderer was made, counted (AGENTS.md rule 18):
/// terrain chunks, and the triangles of the meshes the scene added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadCounts {
    /// Terrain chunks uploaded, the apron among them.
    pub chunks: u64,
    /// Triangles of the meshes the scene uploaded ([`Scene::add_mesh`],
    /// [`Scene::terrain_chunk`]).
    pub triangles: u64,
}

impl Scene<'_> {
    fn add_mesh(&mut self, m: &MeshData, what: &str) -> Option<vc::MeshId> {
        match upload_mesh(self.r, m) {
            Ok(id) => {
                self.built.meshes.push(id);
                self.built.uploaded = self.built.uploaded.saturating_add(mesh::mesh_bytes(m));
                self.uploads.triangles = self
                    .uploads
                    .triangles
                    .saturating_add(m.triangle_count() as u64);
                Some(id)
            }
            Err(e) => {
                self.problems
                    .push(format!("The mesh of {what} could not be uploaded: {e}."));
                None
            }
        }
    }

    fn add_material(&mut self, material: &vc::Material) -> vc::MaterialId {
        let id = self.r.add_material(material);
        self.built.materials.push(id);
        id
    }

    fn add_item(
        &mut self,
        parts: &[(vc::MeshId, vc::MaterialId)],
        instances: &[Mat4],
    ) -> vc::ItemId {
        let lods: Vec<(vc::MeshId, vc::MaterialId, f32)> = parts
            .iter()
            .map(|&(mesh, material)| (mesh, material, f32::INFINITY))
            .collect();
        let id = door::add_lod_item(self.r, self.counts, &lods, instances);
        self.built.items.push(id);
        self.count_instances(instances.len());
        id
    }

    /// What the `n` instances an item is made with upload as ([`INSTANCE_BYTES`]).
    fn count_instances(&mut self, n: usize) {
        self.built.uploaded = self
            .built
            .uploaded
            .saturating_add(n as u64 * INSTANCE_BYTES);
    }

    /// The material of a plain linear colour: the world's, made the first time a build asks
    /// for the colour, and asked for by this build, so it stays
    /// ([`colour_material`]).
    fn color(&mut self, color: [f32; 3]) -> vc::MaterialId {
        let key = color.map(f32::to_bits);
        if !self.built.colours.contains(&key) {
            self.built.colours.push(key);
        }
        colour_material(self.r, self.colors, self.build, color)
    }

    /// The variant a far level's part glows with, asked for by this build so it stays
    /// ([`glow_material`]).
    fn glow(
        &mut self,
        resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
        key: &GlowKey,
    ) -> Option<vc::MaterialId> {
        glow_material(self.r, self.glows, self.build, resident, key)
    }

    /// The material of a plant's part of a far level, asked for by this build so the species
    /// stays ([`plant_part_material`]).
    fn plant(&mut self, part: &PlantPart) -> Option<vc::MaterialId> {
        plant_part_material(
            self.r,
            self.plants,
            self.problems,
            self.build,
            &part.species,
            part.kind,
            part.tint.map(f32::from_bits),
        )
    }

    /// The terrain chunks plus the apron that eases their edge down to the ground plane at
    /// `plane_height_m` (scenery, not walkable). While cells are streamed (`streamer`) only
    /// the chunks a resident cell touches are made and uploaded; the apron is the terrain
    /// border's, so it is drawn only when the whole field is. What was kept and left out is
    /// counted in `counts`.
    #[allow(clippy::too_many_arguments)]
    fn terrain(
        &mut self,
        h: &HeightField,
        plane_height_m: f64,
        material: vc::MaterialId,
        streamer: Option<&Streamer>,
        counts: &mut StreamingCounts,
        mut ground: Option<&mut GroundDrawn>,
    ) {
        let total = mesh::terrain_chunk_count(h);
        let mut kept =
            |[x0, z0, x1, z1]: [f64; 4]| streamer.is_none_or(|s| s.touches([x0, z0], [x1, z1]));
        let chunks = mesh::terrain_chunks_kept(h, &mut kept);
        counts.chunks = chunks.len();
        counts.chunks_left_out = total.saturating_sub(chunks.len());
        let whole = counts.chunks_left_out == 0;
        let apron = whole.then(|| mesh::terrain_apron(h, plane_height_m));
        let edge = chunks.len();
        let chunks: Vec<mesh::TerrainChunkMesh> = chunks
            .into_iter()
            .chain(apron.filter(|a| !a.mesh.positions.is_empty()))
            .collect();
        for (n, chunk) in chunks.iter().enumerate() {
            let drawn = self.terrain_chunk(chunk, material);
            // What the whole world's scene drew for the ground, for a change of the moved
            // ground to replace where it stands (`renderer/ground.rs`); the apron last.
            if let (Some(ground), Some(part)) = (ground.as_deref_mut(), drawn) {
                if n < edge {
                    ground
                        .chunks
                        .insert([chunk.first_col, chunk.first_row], part.mesh);
                } else {
                    ground.apron = Some(part.mesh);
                }
            }
        }
    }

    /// One terrain chunk: its mesh and its one item, which the terrain's `material` draws at
    /// the origin. What it uploaded is counted in [`Built::uploaded`].
    fn terrain_chunk(
        &mut self,
        chunk: &mesh::TerrainChunkMesh,
        material: vc::MaterialId,
    ) -> Option<ChunkPart> {
        let tc = vc::TerrainChunk {
            positions: &chunk.mesh.positions,
            normals: &chunk.mesh.normals,
            indices: &chunk.mesh.indices,
            weights: &chunk.weights,
        };
        match self.r.add_terrain_chunk(&tc) {
            Ok(mesh) => {
                let bytes = mesh::terrain_chunk_bytes(chunk);
                self.uploads.chunks = self.uploads.chunks.saturating_add(1);
                self.uploads.triangles = self
                    .uploads
                    .triangles
                    .saturating_add(chunk.mesh.triangle_count() as u64);
                self.built.uploaded = self.built.uploaded.saturating_add(bytes);
                self.built.meshes.push(mesh);
                let item = self.add_item(&[(mesh, material)], &[Mat4::IDENTITY]);
                Some(ChunkPart {
                    mesh,
                    item,
                    bytes: bytes.saturating_add(INSTANCE_BYTES),
                })
            }
            Err(e) => {
                self.problems.push(format!(
                    "The terrain chunk from sample ({}, {}) could not be uploaded and is \
                     missing: {e}.",
                    chunk.first_col, chunk.first_row
                ));
                None
            }
        }
    }

    /// Roads: one item per terrain chunk and look ([`crate::roads::road_meshes`]). A flat
    /// road is drawn as it always was; one with a material through its uploaded surface, or
    /// in its flat colour with a problem line while a file of it is missing. Then the
    /// markings ([`crate::roads::marking_meshes`]): one item per chunk and look, blended
    /// ([`marking_material`]), an image through its upload or in its colour with a problem
    /// line.
    fn roads(
        &mut self,
        world: &World,
        field: Option<&HeightField>,
        natural: Option<&HeightField>,
        surfaces: &BTreeMap<crate::roads::RoadSurface, Result<ResidentSurface, FailedSurface>>,
        images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
        mut ground: Option<&mut GroundDrawn>,
    ) {
        let built = crate::roads::road_meshes_over(world, field, natural);
        self.problems.extend(built.problems);
        let mut materials: BTreeMap<(RoadLook, Option<crate::roads::RutLook>), vc::MaterialId> =
            BTreeMap::new();
        self.walls(built.walls, surfaces, &mut materials, ground.as_deref_mut());
        for chunk in built.chunks {
            let what = format!("the roads of chunk {:?}", chunk.chunk);
            let Some(mesh) = self.add_mesh(&chunk.mesh, &what) else {
                continue;
            };
            let key = (chunk.look.clone(), chunk.ruts);
            let material = match materials.get(&key) {
                Some(&m) => m,
                None => {
                    let m = self.road_material(&chunk.look, chunk.ruts, surfaces);
                    materials.insert(key, m);
                    m
                }
            };
            self.add_item(&[(mesh, material)], &[Mat4::IDENTITY]);
            // For a change of the moved ground to replace it where it stands.
            if let Some(ground) = ground.as_deref_mut() {
                ground.roads.insert(RoadKey::of_road(&chunk), mesh);
            }
        }
        self.markings(built.markings, images, ground);
    }

    /// The wall chunks of [`Scene::roads`]: one item each, the material of their look, as a
    /// road's (a colour, or its uploaded surface).
    fn walls(
        &mut self,
        chunks: Vec<crate::roads::WallChunk>,
        surfaces: &BTreeMap<crate::roads::RoadSurface, Result<ResidentSurface, FailedSurface>>,
        materials: &mut BTreeMap<(RoadLook, Option<crate::roads::RutLook>), vc::MaterialId>,
        mut ground: Option<&mut GroundDrawn>,
    ) {
        for chunk in chunks {
            let what = format!("the retaining walls of chunk {:?}", chunk.chunk);
            let Some(mesh) = self.add_mesh(&chunk.mesh, &what) else {
                continue;
            };
            let key = (chunk.look.clone(), None);
            let material = match materials.get(&key) {
                Some(&m) => m,
                None => {
                    let m = self.road_material(&chunk.look, None, surfaces);
                    materials.insert(key, m);
                    m
                }
            };
            self.add_item(&[(mesh, material)], &[Mat4::IDENTITY]);
            // For a change of the moved ground to replace it where it stands.
            if let Some(ground) = ground.as_deref_mut() {
                ground.roads.insert(RoadKey::of_wall(&chunk), mesh);
            }
        }
    }

    /// The marking chunks of [`Scene::roads`]: one item each, a material per look.
    fn markings(
        &mut self,
        chunks: Vec<crate::roads::MarkingChunk>,
        images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
        mut ground: Option<&mut GroundDrawn>,
    ) {
        let mut materials: BTreeMap<crate::roads::MarkingLook, vc::MaterialId> = BTreeMap::new();
        let mut said: BTreeSet<String> = BTreeSet::new();
        for chunk in chunks {
            let what = format!("the road markings of chunk {:?}", chunk.chunk);
            let Some(mesh) = self.add_mesh(&chunk.mesh, &what) else {
                continue;
            };
            let material = match materials.get(&chunk.look) {
                Some(&m) => m,
                None => {
                    let m = self.marking_material(&chunk.look, images, &mut said);
                    materials.insert(chunk.look.clone(), m);
                    m
                }
            };
            self.add_item(&[(mesh, material)], &[Mat4::IDENTITY]);
            self.built.marking_items += 1;
            // For a change of the moved ground to replace it where it stands.
            if let Some(ground) = ground.as_deref_mut() {
                ground.roads.insert(RoadKey::of_marking(&chunk), mesh);
            }
        }
    }

    /// The material of a marking look: blended, an image through its upload or in its colour
    /// with a problem line (said once an image by `said`), for the markings of a whole build
    /// and for one chunk of them ([`Scene::roads_diffed`]).
    fn marking_material(
        &mut self,
        look: &crate::roads::MarkingLook,
        images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
        said: &mut BTreeSet<String>,
    ) -> vc::MaterialId {
        let texture = match look.file() {
            None => None,
            Some(file) => match images.get(file) {
                Some(Ok(image)) => Some(image.texture),
                Some(Err(why)) => {
                    if said.insert(file.to_string()) {
                        self.problems.push(format!(
                            "Marking image `{file}` cannot be drawn, so the markings that show \
                             it are drawn in their colour: {why}."
                        ));
                    }
                    None
                }
                None => {
                    if said.insert(file.to_string()) {
                        self.problems.push(format!(
                            "Marking image `{file}` was not handed to the renderer, so the \
                             markings that show it are drawn in their colour; the host reads it \
                             from the open project's packs (asset.list shows what they hold)."
                        ));
                    }
                    None
                }
            },
        };
        self.add_material(&marking_material(look, texture))
    }

    /// The material of a road look: a flat colour as before the material existed; a
    /// resident surface's images; or, for a surface that could not be made (said once per
    /// build), the flat colour. In a road's ruts (`ruts`) the colour, or the material's
    /// factor, is darkened by how deep they are.
    fn road_material(
        &mut self,
        look: &RoadLook,
        ruts: Option<crate::roads::RutLook>,
        surfaces: &BTreeMap<crate::roads::RoadSurface, Result<ResidentSurface, FailedSurface>>,
    ) -> vc::MaterialId {
        let darkened = |c: [f32; 3]| ruts.map_or(c, |r| c.map(|v| v * r.shade()));
        let surface = match look {
            RoadLook::Flat(color) => {
                return self.flat_road_material(darkened(color.map(f32::from_bits)));
            }
            RoadLook::Textured(surface) => surface,
        };
        match surfaces.get(surface) {
            Some(Ok(resident)) => {
                let mut material = road_surface::material(surface, resident, ROAD_ROUGHNESS);
                if let Some(r) = ruts {
                    for v in &mut material.base_color[..3] {
                        *v *= r.shade();
                    }
                }
                self.add_material(&material)
            }
            Some(Err(failed)) => {
                self.problems.push(format!(
                    "The roads with the material `{}` are drawn in their flat colour: {}.",
                    surface.name(),
                    failed.why
                ));
                self.flat_road_material(darkened(surface.color.map(f32::from_bits)))
            }
            None => self.flat_road_material(darkened(surface.color.map(f32::from_bits))),
        }
    }

    /// The material of a flat road: its colour, rough, puddles when wet, as before a road
    /// had a material.
    fn flat_road_material(&mut self, color: [f32; 3]) -> vc::MaterialId {
        let [r, g, b] = color;
        self.add_material(&vc::Material {
            base_color: [r, g, b, 1.0],
            roughness: ROAD_ROUGHNESS,
            puddles: true,
            ..Default::default()
        })
    }

    /// Shapes: one item per (kind, colour), an instance per entity.
    fn shapes(&mut self, world: &World, units: UnitMeshes, plan: &HlodPlan) {
        // Per (kind, colour): the instances and, where a cell's merged mesh takes over, how
        // far that is; otherwise zero, and the item never ends.
        let mut groups: ShapeGroups = BTreeMap::new();
        for e in world.entities() {
            let Some(s) = e.visible_shape() else { continue };
            // A prism has no unit mesh: `prisms` draws it.
            if s.kind == ShapeKind::Prism {
                continue;
            }
            let order = match s.kind {
                ShapeKind::Box => 0,
                ShapeKind::Sphere => 1,
                ShapeKind::Cylinder => 2,
                ShapeKind::Prism => 3,
            };
            // One item per take-over distance too: only where a cell's merged mesh takes
            // over does the item end, by the same switch.
            let near = plan.end_of(e.id).unwrap_or(f64::INFINITY);
            let at = placement_of(e, shape_size(e, s));
            let by = near.is_finite().then(|| stand_in(e, &at));
            let group = groups
                .entry((order, s.color.map(f32::to_bits), near.to_bits(), by))
                .or_insert_with(|| {
                    (
                        s.kind,
                        Vec::new(),
                        Vec::new(),
                        if near.is_finite() { near } else { 0.0 },
                    )
                });
            group.1.push(at);
            group.2.push(e.id);
        }
        for ((_, color, _, by), (kind, instances, ids, near)) in groups {
            let material = self.color(color.map(f32::from_bits));
            if near > 0.0 {
                let item = door::add_lod_item(
                    self.r,
                    self.counts,
                    &[(units.of(kind), material, near as f32)],
                    &instances,
                );
                self.r.set_item_cull_fade(item, MODEL_CULL_FADE);
                self.r.set_item_stand_in(item, by);
                self.built.items.push(item);
                self.count_instances(instances.len());
            } else {
                // A list that draws at every distance is kept with what stands in it: the
                // shapes the simulation moves are placed again in it
                // ([`WorldRenderer::move_shapes`]).
                let item = self.add_item(&[(units.of(kind), material)], &instances);
                self.built.shapes.push(ShapeGroup {
                    item,
                    ids,
                    instances,
                });
            }
        }
    }

    /// What each load of soil draws as ([`crate::mound`]): over the opening of every box that
    /// carries any, a heap of the soil in the colour of the ground it came from, one item for
    /// each, in id order. A carrier without a load costs nothing: no mesh, no item. A load
    /// that cannot be heaped (no drawn box to stand it on) is said, once a build.
    fn loads(&mut self, world: &World) {
        for e in world.entities() {
            let Some(load) = mound::carried(e) else {
                continue;
            };
            let mound = e.visible_shape().and_then(|shape| {
                Mound::of(load, e.tool(), shape, e.scale, world.soil(&load.soil))
            });
            let Some(mound) = mound else {
                if let Some(why) = mound::unheaped(e) {
                    self.problems.push(format!(
                        "Entity {} (\"{}\") carries {:.3} m3 of {} but {why}: the load is not drawn.",
                        e.id, e.name, load.volume_m3, load.soil
                    ));
                }
                continue;
            };
            let what = format!("the load of entity {} (\"{}\")", e.id, e.name);
            let Some(mesh) = self.add_mesh(&mound.mesh(), &what) else {
                continue;
            };
            let material = self.add_material(&soil_material(world, &load.soil));
            let at = placement_of(e, [1.0; 3]);
            let item = self.add_item(&[(mesh, material)], &[at]);
            self.built.loads.push(Heap {
                item,
                mesh,
                material,
                carrier: e.id,
                at,
            });
        }
    }

    /// Prisms: one item per cell and colour, the walls and roofs of the cell's prisms merged
    /// in world coordinates ([`prism_surface`]), as a far level merges them: a prism has no
    /// unit mesh to instance. Where the cell has a far level, the item draws until
    /// that takes over; otherwise it never ends. A mesh that could not take everything says
    /// so, and the prisms over it are missing. An item with a prism on the ground is noted with
    /// what it merged ([`Built::prisms`]): a change of the ground makes its mesh again.
    fn prisms(&mut self, world: &World, ground: Option<&HeightField>, plan: &HlodPlan) {
        // What each item merges, the entities it merged in that order, and whether one of them
        // stands on the ground.
        let mut groups: BTreeMap<(hlod::Cell, [u32; 3], u64), MergedPrisms> = BTreeMap::new();
        let mut counts: BTreeMap<(hlod::Cell, [u32; 3], u64), (f64, usize)> = BTreeMap::new();
        for e in world.entities() {
            let Some(s) = e.visible_shape() else {
                continue;
            };
            if s.kind != ShapeKind::Prism {
                continue;
            }
            let near = plan.end_of(e.id).unwrap_or(f64::INFINITY);
            let until = if near.is_finite() { near } else { 0.0 };
            let key = (
                hlod::Cell::of(e.position[0], e.position[2]),
                s.color.map(f32::to_bits),
                until.to_bits(),
            );
            let group = groups.entry(key).or_default();
            let Some(added) = merge_prism(&mut group.merged, e, ground) else {
                self.problems.push(format!(
                    "Entity {} (\"{}\") is a prism whose walls could not be made, so it is \
                     not drawn: {}.",
                    e.id,
                    e.name,
                    prism_problem(e, s, ground)
                ));
                continue;
            };
            if !added {
                let over = counts.entry(key).or_insert((until, 0));
                over.1 += 1;
            }
            group.entities.push(e.id);
            group.on_ground |= !s.base.is_flat();
        }
        for (
            (cell, color, until_bits),
            MergedPrisms {
                merged,
                entities,
                on_ground,
            },
        ) in groups
        {
            if merged.positions.is_empty() {
                continue;
            }
            let data = MeshData {
                positions: merged.positions,
                normals: merged.normals,
                indices: merged.indices,
                uvs: None,
            };
            let what = format!("the prisms of cell ({}, {})", cell.x, cell.z);
            let Some(mesh) = self.add_mesh(&data, &what) else {
                continue;
            };
            let material = self.color(color.map(f32::from_bits));
            let until = f64::from_bits(until_bits);
            let item = if until > 0.0 {
                let item = door::add_lod_item(
                    self.r,
                    self.counts,
                    &[(mesh, material, until as f32)],
                    &[Mat4::IDENTITY],
                );
                self.r.set_item_cull_fade(item, MODEL_CULL_FADE);
                // Its mesh is in world coordinates: the renderer cannot tell its cell.
                let (x, z) = block_of(cell);
                self.r.set_item_stand_in(item, Some(vc::StandIn::Of(x, z)));
                item
            } else {
                door::add_lod_item(
                    self.r,
                    self.counts,
                    &[(mesh, material, f32::INFINITY)],
                    &[Mat4::IDENTITY],
                )
            };
            self.built.items.push(item);
            if on_ground {
                self.built.prisms.push(PrismGroup { mesh, entities });
            }
            if let Some((_, over)) = counts.get(&(cell, color, until_bits)) {
                self.problems.push(format!(
                    "The prisms of cell ({}, {}) with one colour hold more than {} vertices \
                     together: {over} of them are missing from the picture.",
                    cell.x,
                    cell.z,
                    hlod::MAX_CELL_VERTICES
                ));
            }
        }
    }

    /// Cables: one item per colour, an instance per segment of every cable of that colour
    /// ([`crate::cables::plan`]). The item never ends by distance, so the far levels of the
    /// cells never take over from it; its instances follow the entities the cables hang
    /// between, without a rebuild ([`WorldRenderer::move_cables`]).
    fn cables(&mut self, world: &World, tube: vc::MeshId) {
        let plan = crate::cables::plan(world);
        for group in plan.groups {
            let material = self.color(group.color);
            let item = self.add_item(&[(tube, material)], &group.instances);
            self.built.cables.push(CableItem {
                item,
                cables: group.cables,
                instances: group.instances,
            });
        }
    }

    /// The one item that draws the wheels of the vehicles that have no node of their own as
    /// plain cylinders ([`crate::wheels`]), when the world has a vehicle with a wheel: one
    /// item for all of them, its instances placed again before every frame and picture
    /// ([`WorldRenderer::place_wheels`]). The tyre is dark rubber, what shows the rolling is
    /// a light metal.
    fn wheels(&mut self, world: &World, unit: WheelUnit) {
        if crate::wheels::vehicles_of(world).is_empty() {
            return;
        }
        let tyre = self.add_material(&vc::Material {
            base_color: [0.02, 0.02, 0.022, 1.0],
            roughness: 0.9,
            ..Default::default()
        });
        let spokes = self.add_material(&vc::Material {
            base_color: [0.55, 0.56, 0.58, 1.0],
            roughness: 0.45,
            metallic: 0.4,
            ..Default::default()
        });
        let item = self.add_item(&[(unit.tyre, tyre), (unit.spokes, spokes)], &[]);
        self.built.wheel_cylinders = Some(WheelItem {
            item,
            instances: Vec::new(),
        });
    }

    /// The far levels of the cells, or the blocks of the horizon level: each one's merged
    /// meshes as one item, a part per colour (or per material of a model, or of a plant's
    /// part), kept from the
    /// previous build in `kept` while its content, assets and take-over distance are the same.
    /// The item draws its meshes until [`FAR_M`], and has its instance only where it is far
    /// enough to take over ([`WorldRenderer::place_far_cells`]): what is near costs no draw, in
    /// any pass. It casts shadows only into the cascades that end at or beyond where it takes
    /// over (`set_item_shadow_cascades`), so a near cascade spends no draw on it; told again
    /// for every far item when the splits move ([`WorldRenderer::set_far_cascades`]). `built`
    /// counts the cells whose meshes were made. With `horizon` the plan is
    /// the horizon level's blocks: their merged meshes are not made here but the first frame
    /// each takes over, from what is kept for it meanwhile ([`Pending`]).
    #[allow(clippy::too_many_arguments)]
    fn far_levels(
        &mut self,
        planned: &BTreeMap<Cell, (CellPlan, Vec<EntityId>)>,
        kept: &mut BTreeMap<Cell, HlodBuilt>,
        world: &World,
        resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
        models: &FarModels,
        built: &mut usize,
        bytes: &mut u64,
        horizon: bool,
    ) {
        // Those that went, or whose plan changed: freed.
        let stale: Vec<Cell> = kept
            .iter()
            .filter(|(cell, built)| planned.get(cell).is_none_or(|(p, _)| p.key() != built.key))
            .map(|(cell, _)| *cell)
            .collect();
        for cell in stale {
            if let Some(old) = kept.remove(&cell) {
                free_hlod(self.r, old);
            }
        }
        for (cell, (cell_plan, members)) in planned {
            let key = cell_plan.key();
            // Only a cell stands up here: a block's meshes are made in a frame.
            let first = self.cascades.map(|c| c.first_for_cell(cell_plan.near_m));
            // One kept as it was asks for its colours and its glowing variants again, so
            // their materials stay. One made ahead has yet to stand up.
            if let Some(level) = kept.get_mut(cell).filter(|level| level.key == key) {
                for color in &level.colours {
                    self.color(color.map(f32::from_bits));
                }
                for glow in &level.glows {
                    self.glow(resident, glow);
                }
                for part in &level.plants {
                    self.plant(part);
                }
                if stand_up(self.r, self.counts, first, level) {
                    *built += 1;
                    *bytes = bytes.saturating_add(level.bytes);
                }
                continue;
            }
            if horizon {
                // A block's merged meshes are made the first frame it takes over
                // ([`WorldRenderer::place_far_cells`]), not here: its item stays without a
                // part until then.
                let (sources, vertices) = placed(members, world, resident, models, self.coarsest);
                let mut waiting = HlodBuilt::empty(key, cell_plan.near_m, cell_plan.cells);
                waiting.pending = Some(Pending {
                    placed: sources,
                    vertices,
                });
                kept.insert(*cell, waiting);
                continue;
            }
            let meshes = self
                .cache
                .cell(*cell, members, world, resident, models, self.coarsest);
            if meshes.over {
                self.problems.push(format!(
                    "Cell ({}, {}) has no far level: its shapes, models and plants hold more than {} \
                     vertices together, so its own items draw on instead",
                    cell.x,
                    cell.z,
                    hlod::MAX_CELL_VERTICES
                ));
                continue;
            }
            let mut level = upload_level(
                self.r,
                &mut KeptMaterials {
                    colors: self.colors,
                    glows: self.glows,
                    plants: self.plants,
                    build: self.build,
                    revision: self.revision,
                },
                self.problems,
                *cell,
                HlodBuilt::empty(key, cell_plan.near_m, cell_plan.cells),
                meshes,
                resident,
            );
            if stand_up(self.r, self.counts, first, &mut level) {
                *built += 1;
            }
            *bytes = bytes.saturating_add(level.bytes);
            kept.insert(*cell, level);
        }
    }

    /// Models: one upload per asset (kept from one rebuild to the next), one item per asset
    /// and set of distances (the component's; the scale, in buckets, where a distance follows
    /// it) with an instance per entity, its levels of detail and its draw distance from the
    /// file, the component or the asset's size. Characters with a model get an item of their
    /// own per set, whose instances follow them without a rebuild; the character the camera
    /// follows has an item of its own that is never culled by distance. A model that cannot
    /// be drawn is a small magenta box at each entity, with a problem line that names the
    /// asset, why and the entities. A model with `visible: false` is drawn nowhere, its
    /// attachments and its stand-in included.
    fn models(
        &mut self,
        world: &World,
        resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
        units: Option<UnitMeshes>,
        followed: Option<EntityId>,
        plan: &HlodPlan,
    ) {
        // Who the simulation moves: their models are in items of their own
        // ([`ModelKey::follows`]).
        let moved = moved_by_the_simulation(world);
        // Every model shown, by asset: the entities' own models and their attachments.
        let mut by_asset: BTreeMap<String, Vec<Source<'_>>> = BTreeMap::new();
        for e in world.entities() {
            let Some(m) = e.visible_model() else { continue };
            by_asset.entry(m.asset.clone()).or_default().push(Source {
                entity: e,
                mount: Mount::Own,
            });
            for shown in gamecraft_world::attachments::shown(m) {
                by_asset
                    .entry(shown.asset.clone())
                    .or_default()
                    .push(Source {
                        entity: e,
                        mount: Mount::Attached(shown.path),
                    });
            }
            if e.character().is_some() && !m.wears.is_empty() {
                let resolved = gamecraft_world::gear::resolve(&m.wears);
                for problem in &resolved.problems {
                    let line = format!("Entity {} \"{}\" wears: {problem}", e.id, e.name);
                    if !self.problems.contains(&line) {
                        self.problems.push(line);
                    }
                }
                for item in resolved.items {
                    by_asset
                        .entry(item.mesh.to_string())
                        .or_default()
                        .push(Source {
                            entity: e,
                            mount: Mount::Worn(item.index),
                        });
                }
            }
            if e.character().is_some()
                && let Some(weapons) = e.weapons()
            {
                for (index, slot) in weapons.slots.iter().enumerate() {
                    let Some(asset) = &slot.model else {
                        continue;
                    };
                    by_asset.entry(asset.clone()).or_default().push(Source {
                        entity: e,
                        mount: Mount::Slot(index, Vec::new()),
                    });
                    // What is mounted on the slot's model, each on its own path below it.
                    for shown in gamecraft_world::attachments::shown_in(&slot.attachments) {
                        by_asset
                            .entry(shown.asset.clone())
                            .or_default()
                            .push(Source {
                                entity: e,
                                mount: Mount::Slot(index, shown.path),
                            });
                    }
                }
            }
        }
        let mut missing: Vec<Mat4> = Vec::new();
        let mut missing_of: Vec<(EntityId, Mount)> = Vec::new();
        let mut missing_characters: Vec<Source<'_>> = Vec::new();
        for (asset, entities) in by_asset {
            let Some(Ok(m)) = resident.get(&asset) else {
                let Some(Err(failed)) = resident.get(&asset) else {
                    continue;
                };
                let why = &failed.why;
                let named: Vec<String> = entities
                    .iter()
                    .take(MAX_NAMED_ENTITIES)
                    .map(|s| format!("{} \"{}\"", s.entity.id, s.entity.name))
                    .collect();
                let more = match entities.len().saturating_sub(MAX_NAMED_ENTITIES) {
                    0 => String::new(),
                    n => format!(" and {n} more"),
                };
                self.problems.push(format!(
                    "Model `{asset}` of entity {}{more} cannot be drawn: {why}; it is \
                     drawn as a small magenta box.",
                    named.join(", ")
                ));
                for s in &entities {
                    let e = s.entity;
                    let Some(model) = e.model() else { continue };
                    // A character's stand-in is drawn by its item, where that draws the
                    // entity's own model (following it, lying with it).
                    if e.character().is_some() {
                        missing_characters.push(s.clone());
                        continue;
                    }
                    // A small magenta box where the model would stand: at the entity, or on
                    // its socket, where the engine places the attachment.
                    let Some(stand_in) = move_models::stand_in_pose(world, e, model, &s.mount)
                    else {
                        continue;
                    };
                    missing.push(stand_in);
                    missing_of.push((e.id, s.mount.clone()));
                }
                continue;
            };
            let entities = self.rig_refusal(&asset, m, entities, &mut missing_characters);
            if entities.is_empty() {
                continue;
            }
            if let Some(note) = &m.note {
                self.problems.push(format!("Model `{asset}`: {note}"));
            }
            for warning in &m.read.warnings {
                self.problems.push(format!("Model `{asset}`: {warning}"));
            }
            for warning in &m.warnings {
                self.problems.push(format!("Model `{asset}`: {warning}"));
            }
            // By what decides the levels, in a map: a thousand scattered copies, each its
            // own size, are a handful of items, found without a search per entity.
            // What the mounts on a model hide makes it another item too, whoever shows it,
            // and so does what a layer worn over it covers of its regions.
            let sockets = world.all_model_sockets();
            let mut sets: BTreeMap<SetKey, Vec<Source<'_>>> = BTreeMap::new();
            for s in &entities {
                let e = s.entity;
                let Some(model) = e.model() else { continue };
                let scale = s.scale(model);
                let component = if s.mount.is_own() {
                    LodOverride {
                        switch_m: model.lod_distances_m.clone(),
                        draw_m: model.draw_distance_m,
                        coverage: None,
                    }
                } else {
                    // An attachment has no distances of its own in the data. It changes level
                    // where its root entity's model does: the root's switch distances (what its
                    // component says, else its file, else the rule from its size in the world)
                    // are its own, as many as it has changes of level, so a small model mounted
                    // on a large one does not coarsen metres from the eye while its root stays
                    // fine. Its draw distance is its own (its file's, else the rule from its
                    // size), and never beyond its root's; an attachment that says
                    // `draw_distance: "root"` (a vehicle's weapon mount) is drawn as far as its
                    // root is. Without a resident root, the distances are those of its own
                    // extent.
                    match root_distances(resident, e, model) {
                        None => LodOverride::default(),
                        Some(root) => {
                            let as_root = model
                                .attachment(s.mount.path())
                                .is_some_and(|a| a.draw_distance == DrawDistance::Root);
                            let own = || {
                                LodDistances::resolve(
                                    m.read.levels,
                                    m.size_m * scale_bucket(scale),
                                    m.read.file.as_ref(),
                                    Some(&LodOverride::default()),
                                )
                                .0
                                .draw_m
                            };
                            LodOverride {
                                switch_m: Some(
                                    root.switch_m
                                        .iter()
                                        .copied()
                                        .take(m.read.levels.saturating_sub(1))
                                        .collect(),
                                ),
                                draw_m: Some(if as_root {
                                    root.draw_m
                                } else {
                                    own().min(root.draw_m)
                                }),
                                coverage: None,
                            }
                        }
                    }
                };
                let near = plan.model_near(e.id);
                let by = near
                    .and_then(|_| static_pose(world, e, model, &s.mount, &BTreeMap::new()))
                    .map(|at| stand_in(e, &at));
                let key = ModelKey {
                    lod_distances_m: component
                        .switch_m
                        .iter()
                        .flatten()
                        .map(|d| d.to_bits())
                        .collect(),
                    draw_distance_m: component.draw_m.map(f64::to_bits),
                    scale: follows_scale(m.read.levels, m.read.file.as_ref(), Some(&component))
                        .then(|| scale_bucket(scale).to_bits()),
                    followed: Some(e.id) == followed && e.character().is_some(),
                    cell_near: near.unwrap_or(f64::INFINITY).to_bits(),
                    stand_in: by,
                    emissive: s
                        .mount
                        .is_own()
                        .then_some(model.emissive)
                        .flatten()
                        .map(|glow| (glow.color.map(f32::to_bits), glow.strength.to_bits())),
                    follows: rolls(e, &moved),
                };
                // What the entity's gear hides of its own model and covers of its regions
                // ([`dressed`]), found once for the two below.
                let dressed = dressed(model, sockets, resident);
                // What the mounts on the model hide, and what gear skinned on the skeleton
                // that the entity wears hides of its body (declared in the gear's file).
                let hidden = if let Some((index, path)) = s.mount.slot_below() {
                    // What the mounts on the slot's model hide of it, or of the model at
                    // `path` below it.
                    e.weapons()
                        .and_then(|w| w.slots.get(index))
                        .and_then(|slot| {
                            let mounts: &[gamecraft_world::Attachment] = match path.split_last() {
                                None => &slot.attachments,
                                Some(_) => {
                                    &gamecraft_world::attachments::walk_in(&slot.attachments, path)?
                                        .last()?
                                        .attachments
                                }
                            };
                            let asset = match path.split_last() {
                                None => slot.model.as_deref()?,
                                Some(_) => {
                                    gamecraft_world::attachments::walk_in(&slot.attachments, path)?
                                        .last()?
                                        .asset
                                        .as_str()
                                }
                            };
                            Some(gamecraft_world::attachments::hidden_nodes_in(
                                asset, mounts, sockets,
                            ))
                        })
                        .unwrap_or_default()
                } else if matches!(s.mount, Mount::Worn(_)) {
                    Vec::new()
                } else if s.mount.is_own() {
                    dressed.hidden.clone()
                } else {
                    hidden_nodes(model, sockets, s.mount.path())
                };
                // What a layer worn over the model covers of its body regions
                // (`design/characters.md`, *Layers hide what they cover*): a character's own
                // model loses the union of what it wears, a worn item the regions of the items
                // above it; a static model and a mount lose nothing.
                let regions = match s.mount.worn() {
                    Some(index) => dressed.items.get(&index).copied().unwrap_or(Regions::NONE),
                    None if s.mount.is_own() && e.character().is_some() => dressed.regions,
                    None => Regions::NONE,
                };
                sets.entry((key, hidden, regions))
                    .or_default()
                    .push(s.clone());
            }
            // In the order of the first entity that shows the set, as the entities come.
            let mut sets: Vec<(SetKey, Vec<Source<'_>>)> = sets.into_iter().collect();
            sets.sort_by_key(|(_, entities)| entities.first().map(|s| s.entity.id));
            // What the distances say of this asset is said once, whatever the number of sets.
            let mut said: BTreeSet<String> = BTreeSet::new();
            for ((key, hidden, regions), entities) in sets {
                // The component's distances, else the file's, else the rule from the size the
                // model has in the world (its bucket's upper scale where they follow it).
                let component = key.distances();
                let (distances, notes) = LodDistances::resolve(
                    m.read.levels,
                    m.size_m * key.scale(),
                    m.read.file.as_ref(),
                    Some(&component),
                );
                for note in notes {
                    if said.insert(note.clone()) {
                        self.problems.push(format!("Model `{asset}`: {note}"));
                    }
                }
                // Where each level that draws ends; the last is the draw distance.
                // Where the merged mesh of the cell these entities lie in holds the model, its
                // instances draw until that mesh takes over, by the same switch
                // ([`WorldRenderer::place_far_cells`]). It does not hold what a distance in
                // metres (the component's, the file's, a mount's own) ends sooner: what the
                // file says to stop drawing is not drawn.
                let mut until_m = m.read.drawn_ends(&distances.ends_m());
                let own_until_m = until_m.clone();
                let near = key.cell_near();
                let mut by = None;
                if let Some(last) = until_m.last_mut()
                    && !key.followed
                    && near.is_finite()
                    && (*last >= near || !stops_in_metres(m.read.file.as_ref(), &component))
                {
                    *last = if last.is_finite() {
                        last.max(near)
                    } else {
                        near
                    };
                    by = key.stand_in;
                }
                if let Some(last) = until_m.last_mut()
                    && key.followed
                {
                    *last = f64::INFINITY;
                }
                // With the nodes the mounts hide left out ([`ResidentModel::shown`]) and the
                // triangles of the regions a layer covers ([`ResidentModel::shown_with`]); a
                // model of which nothing is left draws nothing.
                let (levels, _, movers, covered) = m.shown_with(&hidden, regions);
                let nothing_moves = movers
                    .iter()
                    .all(|m| m.levels.iter().all(|l| l.parts.is_empty()));
                if levels
                    .iter()
                    .all(|l| l.parts.is_empty() && l.skinned.is_empty())
                    && nothing_moves
                {
                    continue;
                }
                // The parts at rest, rigid: one per level, each until its level ends.
                let rigid: Vec<(vc::MeshId, vc::MaterialId, f32)> = levels
                    .iter()
                    .zip(&until_m)
                    .flat_map(|(level, &end)| {
                        level
                            .parts
                            .iter()
                            .map(move |&(mesh, material)| (mesh, material, end as f32))
                    })
                    .collect();
                // The skinned prims ([`model::Prim::skin`]). A static model draws them in its
                // bind pose, as parts of its item at every level as a rigid twin's would be. A
                // character's model draws each level's each through a skinned item of its own,
                // posed by a palette per instance ([`Scene::skinned_item`]); a character is in
                // the items of the level its distance asks for ([`crate::skinned_lod`]).
                let worn: Vec<(vc::MeshId, vc::MaterialId, usize, usize)> = levels
                    .iter()
                    .enumerate()
                    .flat_map(|(k, level)| {
                        level
                            .skinned
                            .iter()
                            .map(move |&(mesh, material, skin)| (mesh, material, skin, k))
                    })
                    .collect();
                // An emissive override: every material of these entities' model glows with it,
                // a variant of the asset's material for each.
                let glow = key.emissive.map(|(color, strength)| Emissive {
                    color: color.map(f32::from_bits),
                    strength: f64::from_bits(strength),
                });
                let mut variants = vec![None; m.materials.len()];
                let (characters, statics): (Vec<Source<'_>>, Vec<Source<'_>>) = entities
                    .iter()
                    .cloned()
                    .partition(|s| s.entity.character().is_some());
                if !statics.is_empty() {
                    let mut parts: Vec<(vc::MeshId, vc::MaterialId, f32)> = Vec::new();
                    for &(mesh, material, end) in &rigid {
                        parts.push((
                            mesh,
                            shining(self, m, material, glow.as_ref(), &mut variants),
                            end,
                        ));
                    }
                    for (level, &end) in levels.iter().zip(&until_m) {
                        for &(mesh, material, _) in &level.skinned {
                            parts.push((
                                mesh,
                                shining(self, m, material, glow.as_ref(), &mut variants),
                                end as f32,
                            ));
                        }
                    }
                    let instances: Vec<Mat4> = statics
                        .iter()
                        .filter_map(|s| {
                            static_pose(world, s.entity, s.model()?, &s.mount, &BTreeMap::new())
                        })
                        .collect();
                    let ids: Vec<EntityId> = statics.iter().map(|s| s.entity.id).collect();
                    let before = self.built.models.len();
                    let items = self.add_model_item(
                        RowSource {
                            ids: &ids,
                            parts: &parts,
                            levels,
                            movers,
                            skinned: &[],
                            ends: (until_m.clone(), own_until_m.clone()),
                            stand_in: by,
                            glow: glow.as_ref().map(|glow| (glow, variants.as_mut_slice())),
                            covered,
                        },
                        instances,
                        m,
                    );
                    if let Some(row) = self.built.models.get_mut(before) {
                        row.items = items;
                        row.mounts = statics.iter().map(|s| s.mount.clone()).collect();
                    }
                }
                if !characters.is_empty() {
                    let body = Body::Model { size: 1.0 };
                    // Gear on the skeleton stands in the wearer's frame; anything else on
                    // its socket.
                    let on_skeleton = m.wearable;
                    let on_rig = m.rig.is_some();
                    let instances: Vec<Mat4> = characters
                        .iter()
                        .map(|s| {
                            let motion = self.bodies.get(&s.entity.id);
                            if on_skeleton {
                                posed_instance(s.entity, body, motion)
                            } else {
                                source_pose(world, s, body, &BTreeMap::new(), motion, on_rig)
                                    .unwrap_or_else(|| instance_by(on_rig)(s.entity, body, motion))
                            }
                        })
                        .collect();
                    let ids: Vec<EntityId> = characters.iter().map(|s| s.entity.id).collect();
                    let mut parts: Vec<(vc::MeshId, vc::MaterialId, f32)> = Vec::new();
                    for &(mesh, material, end) in &rigid {
                        parts.push((
                            mesh,
                            shining(self, m, material, glow.as_ref(), &mut variants),
                            end,
                        ));
                    }
                    let mut skinned: Vec<(vc::MeshId, vc::MaterialId, usize, usize)> = Vec::new();
                    for &(mesh, material, skin, level) in &worn {
                        skinned.push((
                            mesh,
                            shining(self, m, material, glow.as_ref(), &mut variants),
                            skin,
                            level,
                        ));
                    }
                    // Said when a character wears the model as its own body (the model is
                    // never gear then, whatever joints its skin names); an attachment skinned
                    // on the canonical skeleton is posed by its wearer, and is not said.
                    let own_body = characters.iter().any(|s| s.mount.is_own());
                    // Gear on the skeleton whose file is not skinned on it is drawn at the
                    // wearer's origin, rigid: said, naming the model.
                    if !m.wearable
                        && characters.iter().any(|s| {
                            s.mount
                                .worn()
                                .and_then(|i| s.model()?.wears.get(i))
                                .is_some_and(gamecraft_world::gear::Worn::on_skeleton)
                        })
                    {
                        let why = m
                            .rig_missing
                            .as_deref()
                            .unwrap_or("its skin is not on the canonical skeleton or it has none");
                        self.problems.push(format!(
                            "Model `{asset}`: worn on the skeleton but not posed by it ({why}); \
                             it is drawn rigid at the character's origin"
                        ));
                    }
                    if !skinned.is_empty()
                        && (!m.wearable || own_body)
                        && let Some(why) = &m.rig_missing
                    {
                        self.problems.push(format!(
                            "Model `{asset}`: a character wears it, but it is not posed: {why}"
                        ));
                    }
                    let count = ids.len();
                    let items = self.add_model_item(
                        RowSource {
                            ids: &ids,
                            parts: &parts,
                            levels,
                            movers,
                            skinned: &skinned,
                            ends: (until_m, own_until_m),
                            stand_in: None,
                            glow: glow.as_ref().map(|glow| (glow, variants.as_mut_slice())),
                            covered,
                        },
                        instances.clone(),
                        m,
                    );
                    self.built.characters.push(CharacterGroup {
                        items,
                        ids,
                        mounts: characters.iter().map(|s| s.mount.clone()).collect(),
                        instances,
                        left_out: Vec::new(),
                        body,
                        model: Some(self.built.models.len().saturating_sub(1)),
                        locomotion: vec![LocomotionState::default(); count],
                        resend: false,
                        as_move: false,
                        last: Vec::new(),
                        on_skeleton,
                        on_rig,
                        posed: vec![None; count],
                        skin_levels: Vec::new(),
                    });
                }
            }
        }
        let Some(units) = units else { return };
        if !missing.is_empty() {
            let material = self.color(MISSING_MODEL_COLOR);
            let item = self.add_item(&[(units.cube, material)], &missing);
            self.built.stand_ins = Some(move_models::StandIns {
                item,
                of: missing_of,
                instances: missing,
            });
        }
        if !missing_characters.is_empty() {
            let material = self.color(MISSING_MODEL_COLOR);
            let body = Body::Model {
                size: MISSING_MODEL_SIZE_M,
            };
            let instances: Vec<Mat4> = missing_characters
                .iter()
                .map(|s| {
                    let motion = self.bodies.get(&s.entity.id);
                    source_pose(world, s, body, &BTreeMap::new(), motion, false)
                        .unwrap_or_else(|| whole_instance(s.entity, body, motion))
                })
                .collect();
            let item = self.add_item(&[(units.cube, material)], &instances);
            let order = vc::Renderer::instance_order(&instances);
            self.built.characters.push(CharacterGroup {
                items: vec![RowItem {
                    item,
                    mover: None,
                    order,
                    skin: None,
                }],
                ids: missing_characters.iter().map(|s| s.entity.id).collect(),
                mounts: missing_characters.iter().map(|s| s.mount.clone()).collect(),
                instances,
                left_out: Vec::new(),
                body,
                model: None,
                locomotion: Vec::new(),
                resend: false,
                as_move: false,
                last: Vec::new(),
                on_skeleton: false,
                on_rig: false,
                posed: Vec::new(),
                skin_levels: Vec::new(),
            });
        }
    }

    /// The asset's material `material` as it glows with the override `glow`: its emissive
    /// colour and strength replaced by the override's, everything else as the file says. A
    /// variant made for this build, one per material of the asset however many parts and
    /// levels draw it (`variants` remembers them); the asset's own material stays for every
    /// entity without the override. `material` as it is when it is not one of the asset's.
    fn glowing(
        &mut self,
        m: &ResidentModel,
        material: vc::MaterialId,
        glow: &Emissive,
        variants: &mut [Option<vc::MaterialId>],
    ) -> vc::MaterialId {
        let Some(at) = m.materials.iter().position(|&id| id == material) else {
            return material;
        };
        if let Some(Some(id)) = variants.get(at).copied() {
            return id;
        }
        let Some(mut lit) = m.cpu_materials.get(at).copied() else {
            return material;
        };
        lit.emissive = glow.color;
        lit.emissive_strength = glow.strength as f32 * GLTF_EMISSIVE_CD_M2;
        let id = self.add_material(&lit);
        if let Some(slot) = variants.get_mut(at) {
            *slot = Some(id);
        }
        id
    }

    /// Adds the items of a row of a model ([`RowSource`]) with `instances`: the parts at rest,
    /// and the items of the parts that move with the file's animation, every one with the
    /// row's instances; an emissive override glows the moving parts as [`Self::glowing`] did
    /// the ones at rest. Remembers what is needed to count what it draws. The items, for the
    /// row's posing.
    fn add_model_item(
        &mut self,
        source: RowSource<'_>,
        instances: Vec<Mat4>,
        m: &ResidentModel,
    ) -> Vec<RowItem> {
        let RowSource {
            ids,
            parts,
            levels,
            movers,
            skinned,
            ends: (until_m, own_until_m),
            stand_in,
            mut glow,
            covered,
        } = source;
        let mut items = Vec::new();
        if !parts.is_empty() {
            items.push(self.row_item(parts, &instances, None, stand_in));
        }
        // Each skinned prim an item of its own, with the row's instances and a palette of its
        // skin's size per instance ([`Scene::skinned_item`]).
        for &(mesh, material, skin, level) in skinned {
            let joints = m.skins.get(skin).map_or(0, |s| s.joints.len());
            // Every character starts at the finest level; the first frame places each at its own.
            let start: &[Mat4] = if level == 0 { &instances } else { &[] };
            if let Some(item) = self.skinned_item(
                mesh,
                material,
                SkinItem {
                    joints,
                    skin,
                    level,
                },
                start,
                &m.asset,
            ) {
                items.push(item);
            }
        }
        let mut moving: Vec<(vc::MeshId, vc::MaterialId, f32)> = Vec::new();
        for mover in movers {
            moving.clear();
            moving.extend(mover_parts(mover, &until_m, |material| {
                match glow.as_mut() {
                    Some((lit, variants)) => self.glowing(m, material, lit, variants),
                    None => material,
                }
            }));
            if !moving.is_empty() {
                items.push(self.row_item(&moving, &instances, Some(mover.node), stand_in));
            }
        }
        if !m.reticles.is_empty() {
            self.built.reticles.push(self.built.models.len());
        }
        self.built.models.push(ModelItem {
            asset: m.asset.clone(),
            own_until_m,
            ids: ids.to_vec(),
            items: Vec::new(),
            mounts: Vec::new(),
            instances,
            triangles: levels.iter().map(|l| l.triangles).collect(),
            covered: covered.to_vec(),
            drawn: m.read.drawn.clone(),
            bounds: m.bounds,
            until_m,
            stand_in,
        });
        items
    }

    /// One item of a row with `parts` and the row's `instances`, drawn until its levels' ends
    /// or until `by` draws in its place, as every model item ([`Self::add_item`]); where the
    /// renderer put each instance is kept.
    fn row_item(
        &mut self,
        parts: &[(vc::MeshId, vc::MaterialId, f32)],
        instances: &[Mat4],
        mover: Option<usize>,
        by: Option<vc::StandIn>,
    ) -> RowItem {
        let item = door::add_lod_item(self.r, self.counts, parts, instances);
        self.r.set_item_cull_fade(item, MODEL_CULL_FADE);
        self.r.set_item_stand_in(item, by);
        self.built.items.push(item);
        self.count_instances(instances.len());
        RowItem {
            item,
            mover,
            order: vc::Renderer::instance_order(instances),
            skin: None,
        }
    }

    /// What the check of a model's skins against the canonical skeleton does to the entities
    /// that show it (`gamecraft_project::rig_check`): a character wearing a refused rig goes
    /// to `missing_characters` (the magenta box, said with the reason), never drawn twisted; a
    /// character wearing one drawn with problems has them said. A static entity draws the
    /// model as before. The entities left to draw.
    fn rig_refusal<'w>(
        &mut self,
        asset: &str,
        m: &ResidentModel,
        entities: Vec<Source<'w>>,
        missing_characters: &mut Vec<Source<'w>>,
    ) -> Vec<Source<'w>> {
        use gamecraft_project::rig_check::Verdict;
        if m.rig_verdict == Verdict::Ok || entities.iter().all(|s| s.entity.character().is_none()) {
            return entities;
        }
        if m.rig_verdict == Verdict::DrawnWithProblems {
            for problem in &m.rig_problems {
                self.problems.push(format!("Model `{asset}`: {problem}"));
            }
            return entities;
        }
        let (worn, left): (Vec<Source<'w>>, Vec<Source<'w>>) = entities
            .into_iter()
            .partition(|s| s.entity.character().is_some());
        self.problems.push(format!(
            "Model `{asset}` cannot be drawn on a character: {}; it is drawn as a small magenta \
             box.",
            m.rig_problems.join("; ")
        ));
        missing_characters.extend(worn);
        left
    }

    /// One skinned item of a row: a skinned mesh with `instances`, each with a palette of
    /// `skin.joints` matrices, identity (the bind pose) until a frame poses it. The item has
    /// one level and no cull distance, as VisionCraft's skinned items do. `None`, and a
    /// problem, when the renderer could not make it (the mesh is not skinned, or the palette
    /// pool has no room): the row then draws without it.
    fn skinned_item(
        &mut self,
        mesh: vc::MeshId,
        material: vc::MaterialId,
        skin: SkinItem,
        instances: &[Mat4],
        asset: &str,
    ) -> Option<RowItem> {
        match door::add_skinned_item(self.r, self.counts, mesh, material, instances) {
            Ok(item) => {
                self.built.items.push(item);
                Some(RowItem {
                    item,
                    mover: None,
                    order: vc::Renderer::instance_order(instances),
                    skin: Some(skin),
                })
            }
            Err(e) => {
                self.problems.push(format!(
                    "Model `{asset}`: a skinned mesh of it is not drawn: {e}"
                ));
                None
            }
        }
    }

    /// Characters without a model: one body and visor mesh per distinct size, an instance per
    /// character. A character with a model is drawn by [`Scene::models`].
    /// Every area of water that is not the sea as a pond: a mesh with the water material, one
    /// item each ([`crate::water`]). An outlined area is a flat mesh at its level; an outline
    /// that is not a simple polygon is drawn as a fan from its first point and said. A river is
    /// the strip along its course ([`mesh::water_strip`]), where the simulation says its water
    /// is.
    fn ponds(&mut self, world: &World, material: vc::MaterialId) {
        for pond in crate::water::plan(world, &world.environment).ponds {
            let named = crate::water::named(world, pond.entity);
            let mesh = match &pond.course {
                Some(course) => mesh::water_strip(course),
                None => match mesh::water_polygon(&pond.outline, pond.level) {
                    Ok(mesh) => mesh,
                    Err(e) => {
                        self.problems.push(format!(
                            "Water {named} at {} m is drawn as a fan from its first point: {e}.",
                            pond.level
                        ));
                        mesh::water_fan(&pond.outline, pond.level)
                    }
                },
            };
            if mesh.triangle_count() == 0 {
                self.problems.push(format!(
                    "Water {named} is not drawn: its outline holds no surface."
                ));
                continue;
            }
            let Some(mesh) = self.add_mesh(&mesh, &format!("water {named}")) else {
                continue;
            };
            let item = door::add_item(self.r, self.counts, mesh, material, &[Mat4::IDENTITY]);
            self.built.items.push(item);
            self.built.ponds.push(PondItem {
                entity: pond.entity,
                name: pond.name,
                item,
            });
        }
    }

    fn characters(&mut self, world: &World) {
        // Per size: the body, the characters and their instances.
        type Group = (Character, Vec<EntityId>, Vec<Mat4>);
        let mut groups: BTreeMap<[u64; 3], Group> = BTreeMap::new();
        for e in world.entities() {
            let Some(c) = e.character() else { continue };
            // A character with a model is drawn by `Scene::models`; a hidden one by nothing.
            if e.model().is_some() || !c.visible {
                continue;
            }
            let key = [c.height_m, c.radius_m, c.eye_height_m].map(f64::to_bits);
            let (_, ids, instances) = groups
                .entry(key)
                .or_insert_with(|| (c.clone(), Vec::new(), Vec::new()));
            ids.push(e.id);
            instances.push(whole_instance(
                e,
                Body::Capsule {
                    radius_m: c.radius_m,
                },
                self.bodies.get(&e.id),
            ));
        }
        if groups.is_empty() {
            return;
        }
        let body_material = self.color(CHARACTER_COLOR);
        let visor_material = self.color(VISOR_COLOR);
        for (character, ids, instances) in groups.into_values() {
            let meshes = mesh::character(&character);
            let body = self.add_mesh(&meshes.body, "a character's body");
            let visor = self.add_mesh(&meshes.visor, "a character's visor");
            if let (Some(body), Some(visor)) = (body, visor) {
                let item = self.add_item(
                    &[(body, body_material), (visor, visor_material)],
                    &instances,
                );
                let mounts = ids.iter().map(|_| Mount::Own).collect();
                let order = vc::Renderer::instance_order(&instances);
                self.built.characters.push(CharacterGroup {
                    items: vec![RowItem {
                        item,
                        mover: None,
                        order,
                        skin: None,
                    }],
                    ids,
                    mounts,
                    instances,
                    left_out: Vec::new(),
                    body: Body::Capsule {
                        radius_m: character.radius_m,
                    },
                    model: None,
                    locomotion: Vec::new(),
                    resend: false,
                    as_move: false,
                    last: Vec::new(),
                    on_skeleton: false,
                    on_rig: false,
                    posed: Vec::new(),
                    skin_levels: Vec::new(),
                });
            }
        }
    }

    /// Plants: one generation and one item per distinct (species, seed, growth) and take-over
    /// distance; the species' textures and the materials of its parts once, the world's
    /// ([`plant_part_material`]). Where the entity's cell has a far level the item ends
    /// by the cell's take-over, as a shape's item does: the
    /// cell's merged meshes draw the plants on, at their farthest level. A plant of a cell
    /// without one (over the vertex cap) never ends by distance, as no plant did before the
    /// far levels merged them.
    fn plants(&mut self, world: &World, plan: &HlodPlan) {
        // Per (species, seed, growth, take-over): the instances, and the take-over itself.
        let mut groups: PlantGroups = BTreeMap::new();
        for e in world.entities() {
            let Some(p) = e.standing_plant() else {
                continue;
            };
            if !plants::known(&p.species) {
                let nearest = plants::nearest_species(&p.species).map_or_else(String::new, |id| {
                    format!(" The nearest known id is \"{id}\".")
                });
                self.problems.push(format!(
                    "Entity {} has plant species \"{}\", which the plant library does not \
                     know, so it is not drawn.{nearest}",
                    e.id, p.species
                ));
                continue;
            }
            let near = plan.end_of(e.id).unwrap_or(f64::INFINITY);
            let at = placement_of(e, [e.scale.middle(); 3]);
            let by = near.is_finite().then(|| stand_in(e, &at));
            groups
                .entry((
                    p.species.clone(),
                    p.seed,
                    p.growth.to_bits(),
                    near.to_bits(),
                    by,
                ))
                .or_insert_with(|| (Vec::new(), near))
                .0
                .push(at);
        }
        for ((species, seed, growth_bits, _, by), (instances, near)) in groups {
            let growth = f64::from_bits(growth_bits);
            let recipe = PlantRecipe {
                species: species.clone(),
                seed,
                growth: growth_bits,
            };
            // The plant is generated once, for the count a frame makes before the cell
            // comes in, and kept for the take; its meshes are uploaded now, or were by a
            // part of the scene that shows them still.
            if self.plant_meshes.staged_bytes(&recipe).is_none() {
                self.problems.push(format!(
                    "Plant species \"{species}\" with seed {seed} and growth {growth} produced \
                     no geometry, so it is not drawn; try a larger growth."
                ));
                continue;
            }
            let Some((parts, uploaded, notes)) =
                self.plant_meshes
                    .take(self.r, &recipe, &mut |r, species, kind, tint| {
                        self.built.plant_parts.insert(PlantPart {
                            species: species.to_string(),
                            kind,
                            tint,
                        });
                        plant_part_material(
                            r,
                            self.plants,
                            self.problems,
                            self.build,
                            species,
                            kind,
                            tint.map(f32::from_bits),
                        )
                    })
            else {
                // A part could not be uploaded (said by the take), or the species' textures
                // could not be: nothing to draw.
                continue;
            };
            self.problems.extend(notes);
            self.built.plant_meshes.push(recipe);
            self.built.uploaded = self.built.uploaded.saturating_add(uploaded);
            if near.is_finite() {
                let lods: Vec<(vc::MeshId, vc::MaterialId, f32)> = parts
                    .iter()
                    .map(|&(mesh, material)| (mesh, material, near as f32))
                    .collect();
                let item = door::add_lod_item(self.r, self.counts, &lods, &instances);
                self.r.set_item_cull_fade(item, MODEL_CULL_FADE);
                self.r.set_item_stand_in(item, by);
                self.built.items.push(item);
                self.count_instances(instances.len());
            } else {
                self.add_item(&parts, &instances);
            }
        }
    }
}

impl Scene<'_> {
    /// Decals: one item per image, blend, tint, opacity and repeat count ([`DecalKey`]; a
    /// tiled decal has its own mesh, whose texture coordinates span the image as many times
    /// as `repeat_m` repeats it), an instance per
    /// decal, drawn until the distance of the largest decal among them
    /// ([`decals::draw_distance_m`]: as far as a model of its size; with the renderer's
    /// dissolve where a cell crosses it, and the quality's share and the field of the view
    /// scaling it, as every level's end). The instances are not set here: they carry the
    /// lift, which depends on where the camera is ([`WorldRenderer::place_decals`]). A decal
    /// that cannot be placed is a problem line; an image that cannot be drawn is one line per
    /// image that names it, how many decals show it and why.
    fn decals(
        &mut self,
        world: &World,
        images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
    ) {
        let mut groups: BTreeMap<DecalKey, (Vec<PlacedDecal>, f64)> = BTreeMap::new();
        let mut shown_by: BTreeMap<&str, usize> = BTreeMap::new();
        // The bodies the simulation moves, looked up when the first decal is met.
        let mut moved: Option<BTreeSet<EntityId>> = None;
        for e in world.entities() {
            let Some(d) = e.decal() else { continue };
            match decals::place(e, d) {
                Some(placed) => {
                    *shown_by.entry(d.image.as_str()).or_default() += 1;
                    let drawn = decals::draw_distance_m(placed.width_m, placed.height_m);
                    let (list, until) = groups.entry(DecalKey::of(d)).or_default();
                    *until = until.max(drawn);
                    let moved = moved.get_or_insert_with(|| moved_by_the_simulation(world));
                    list.push(PlacedDecal {
                        id: e.id,
                        placed,
                        walks: walks(e) || rolls(e, moved),
                    });
                }
                None => self.problems.push(format!(
                    "Entity {} \"{}\" has a decal that cannot be placed (a number of it is not \
                     finite), so it is not drawn.",
                    e.id, e.name
                )),
            }
        }
        if groups.is_empty() {
            return;
        }
        let mut said: BTreeSet<String> = BTreeSet::new();
        for (key, (placed, until)) in groups {
            // The quad of this item: the image as many times along it as the key repeats it.
            let [u, v] = key.mesh_repeats();
            let Some(quad) = self.add_mesh(&mesh::decal_quad_repeating(u, v), "the decals") else {
                continue;
            };
            let texture =
                match images.get(&key.image) {
                    Some(Ok(image)) => image.texture,
                    Some(Err(why)) => {
                        if said.insert(key.image.clone()) {
                            self.problems.push(format!(
                            "Decal image `{}` cannot be drawn, so the {} decal{} that show it are \
                             not drawn: {}",
                            key.image,
                            shown_by.get(key.image.as_str()).copied().unwrap_or(0),
                            if shown_by.get(key.image.as_str()) == Some(&1) { "" } else { "s" },
                            why
                        ));
                        }
                        continue;
                    }
                    None => {
                        if said.insert(key.image.clone()) {
                            self.problems.push(format!(
                            "Decal image `{}` was not handed to the renderer, so the decals that \
                             show it are not drawn; the host reads it from the open project's \
                             packs (asset.list shows what they hold)",
                            key.image
                        ));
                        }
                        continue;
                    }
                };
            let material = self.add_material(&decal_material(&key, texture));
            let item =
                door::add_lod_item(self.r, self.counts, &[(quad, material, until as f32)], &[]);
            self.r.set_item_cull_fade(item, MODEL_CULL_FADE);
            self.built.items.push(item);
            self.built.decals.push(DecalItem {
                item,
                placed,
                instances: Vec::new(),
            });
        }
    }
}

impl Scene<'_> {
    /// Sheets ([`crate::sheets`]): every `sprite` component a sprite of VisionCraft's sprite
    /// pass, in id order, and every `tilemap` component a map of its tile pass; a hidden one
    /// (`visible: false`) is kept out of the pass until a sync shows it. A map whose
    /// entity, sheet (as the world defines it now), grid and look are those of the build
    /// before (`old`) keeps its map there: its changed cells cost their chunks alone, never
    /// its whole upload; one whose sheet, image or look changed is set again in its place. A
    /// sprite
    /// or a map
    /// that cannot be placed is a problem line per entity; an image that cannot be drawn is
    /// one line per image that names it, how many sprites and maps show it and why; a sheet
    /// the world does not define is said once, by its first entity.
    fn sheets(
        &mut self,
        world: &World,
        images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
        mut old: Vec<BuiltTileMap>,
    ) {
        let Scene {
            problems, r, built, ..
        } = self;
        let mut lookups = SheetLookups {
            world,
            images,
            seen: SheetProblems::default(),
        };
        let mut sprites: Vec<BuiltSprite> = Vec::new();
        for e in world.entities() {
            // Shown or hidden: a hidden sprite is kept, out of the renderer's list, until a
            // sync shows it again.
            let Some(sprite) = e.sprite() else {
                continue;
            };
            let Some(texture) = lookups.texture(&sprite.sheet, e, SPRITE, problems) else {
                continue;
            };
            let Some(placed) = sheets::place(e, sprite) else {
                problems.push(format!(
                    "Entity {} \"{}\" has a sprite that cannot be placed (a number of it is \
                     not finite), so it is not drawn.",
                    e.id, e.name
                ));
                continue;
            };
            let Some(sheet) = world.sheet(&sprite.sheet) else {
                continue;
            };
            let frame = sprite.frame_at(sheet, 0.0);
            sprites.push(BuiltSprite {
                id: e.id,
                sprite: sprite.clone(),
                sheet: sheet.clone(),
                frame,
                shown: sprite.visible,
                vc: sheets::vc_sprite(&placed, sprite, sheet, frame, texture),
            });
        }
        // Most shown sprites in a frame: what is over it is left out and said.
        if let Some(over) = sprites_left_out(&sprites) {
            problems.push(over);
        }
        let mut maps: Vec<BuiltTileMap> = Vec::new();
        for e in world.entities() {
            // Shown or hidden: a hidden map is kept, out of the renderer's tile pass, until a
            // sync shows it again.
            let Some(map) = e.tile_map() else {
                continue;
            };
            let Some(texture) = lookups.texture(&map.sheet, e, TILE_MAP, problems) else {
                continue;
            };
            let sheet = lookups.sheet_of(&map.sheet);
            let Some(vc_map) = sheets::vc_tile_map(e, map, sheet, texture) else {
                problems.push(format!(
                    "Entity {} \"{}\" has a tile map that cannot be placed (a number of it is \
                     not finite), so it is not drawn.",
                    e.id, e.name
                ));
                continue;
            };
            let same = |b: &BuiltTileMap| {
                b.id == e.id
                    && b.sheet == *sheet
                    && b.texture == texture
                    && sheets::same_head(&b.map, map)
            };
            // The map the build before kept for this entity, if any: its map in its place
            // when all but the tiles is the same (they cost their chunks alone), and set
            // again where it is, its whole cells uploaded once, when its sheet, image, grid
            // or look changed.
            let before = old
                .iter()
                .position(same)
                .or_else(|| old.iter().position(|b| b.id == e.id));
            if let Some(at) = before {
                let mut b = old.swap_remove(at);
                // Another cut or image of its sheet: the whole map is set again.
                let redrawn = b.sheet != *sheet || b.texture != texture;
                b.sheet = sheet.clone();
                b.texture = texture;
                maps.extend(keep_map(r, b, &vc_map, map, e, redrawn, problems));
            } else {
                let mut b = BuiltTileMap {
                    id: e.id,
                    map: map.clone(),
                    sheet: sheet.clone(),
                    texture,
                    vc: None,
                    placed: vc_map,
                };
                if !map.visible || add_map(r, &mut b, &vc_map, map, e, problems) {
                    maps.push(b);
                }
            }
        }
        for mut b in old {
            hide_map(r, &mut b);
        }
        let list = shown_sprites(&sprites);
        r.set_sprites(&list);
        built.sprites = sprites;
        built.sprite_list = list;
        built.tile_maps = maps;
        lookups.seen.say(images, problems);
    }

    /// Glows ([`crate::glow`]): one item per colour, strength, sides and room, an instance per
    /// glow, drawn until [`FAR_M`] (the far plane ends the view before) and casting no shadow:
    /// a lit pane is no wall. The instances are set here; a glow of an entity that walks is
    /// placed again at every sync ([`WorldRenderer::move_glows`]). A glow that cannot be placed
    /// is a problem line. A glow with a room behind it ([`Glow::interior`]) is drawn with
    /// VisionCraft's interior surface over the atlas of its room ([`crate::interior`]), which
    /// is uploaded once per room ([`RoomAtlases`]); a room whose atlas could not be uploaded is
    /// drawn as the plain glow, and one problem line says so.
    fn glows(&mut self, world: &World, rooms: &mut RoomAtlases) {
        let mut groups: BTreeMap<glow::Key, GlowGroup> = BTreeMap::new();
        // The bodies the simulation moves, looked up when the first glow is met.
        let mut moved: Option<BTreeSet<EntityId>> = None;
        for e in world.entities() {
            let Some(g) = e.visible_glow() else { continue };
            match glow::matrix(e, g) {
                Some(at) => {
                    let group = groups.entry(glow::Key::of(g)).or_insert_with(|| GlowGroup {
                        glow: g.clone(),
                        names: Vec::new(),
                        placed: Vec::new(),
                    });
                    group.names.push(format!("{} (\"{}\")", e.id, e.name));
                    let moved = moved.get_or_insert_with(|| moved_by_the_simulation(world));
                    group.placed.push((
                        PlacedGlow {
                            id: e.id,
                            walks: walks(e) || rolls(e, moved),
                        },
                        at,
                    ));
                }
                None => self.problems.push(format!(
                    "Entity {} \"{}\" has a glow that cannot be placed (a number of it is not \
                     finite), so it is not drawn.",
                    e.id, e.name
                )),
            }
        }
        if groups.is_empty() {
            return;
        }
        let Some(quad) = self.add_mesh(&mesh::glow_quad(), "the glows") else {
            return;
        };
        for (_, group) in groups {
            let atlas = match group.glow.interior {
                Some(room) => match rooms.take(self.r, room.seed) {
                    Ok(atlas) => Some(atlas),
                    Err(e) => {
                        self.problems
                            .push(glow::atlas_not_uploaded(&group.names, &e));
                        None
                    }
                },
                None => None,
            };
            let material = self.add_material(&crate::glow::material(&group.glow, atlas));
            let instances: Vec<Mat4> = group.placed.iter().map(|(_, at)| *at).collect();
            let item = door::add_lod_item(
                self.r,
                self.counts,
                &[(quad, material, FAR_M as f32)],
                &instances,
            );
            // A glow casts no shadow: an opaque quad in front of a wall would shade the wall.
            self.r.set_item_shadow_cascades(item, u8::MAX);
            self.built.items.push(item);
            self.count_instances(instances.len());
            self.built.glows.push(GlowItem {
                item,
                placed: group.placed.into_iter().map(|(p, _)| p).collect(),
                instances,
            });
        }
    }
}

/// The glows of one key while a build collects them.
struct GlowGroup {
    glow: Glow,
    /// The entities' ids and names, in instance order: what a problem line names.
    names: Vec<String>,
    placed: Vec<(PlacedGlow, Mat4)>,
}

/// The atlases of the rooms behind glows ([`crate::interior`]): at most [`interior::ROOMS`], one
/// uploaded the first time a build draws a room and kept for the renderer's life, so that a
/// rebuild, or a world that changes a window's room back and forth, uploads nothing again.
#[derive(Default)]
struct RoomAtlases {
    /// By [`interior::slot`]: the room's atlas, once uploaded.
    uploaded: Vec<Option<vc::TextureId>>,
    /// Uploads so far: one per room ever drawn.
    uploads: u64,
}

impl RoomAtlases {
    /// Whether the room `seed` names has its atlas on the GPU already.
    fn has(&self, seed: u64) -> bool {
        self.uploaded
            .get(crate::interior::slot(seed))
            .is_some_and(Option::is_some)
    }

    /// The atlas of the room `seed` names, uploaded when it is not yet; the error is the
    /// renderer's, saying why it could not be.
    fn take(&mut self, r: &mut vc::Renderer, seed: u64) -> Result<vc::TextureId, String> {
        let slot = crate::interior::slot(seed);
        if self.uploaded.len() <= slot {
            self.uploaded.resize(slot + 1, None);
        }
        if let Some(Some(id)) = self.uploaded.get(slot) {
            return Ok(*id);
        }
        let atlas = crate::interior::atlas(seed);
        // The atlas is sRGB (the renderer decodes a texel and multiplies it by the glow's
        // light) and does not repeat: one cell is one room.
        let id = r.add_texture(&vc::TextureDesc {
            width: atlas.width,
            height: atlas.height,
            rgba8: &atlas.rgba,
            color_space: vc::ColorSpace::Srgb,
            repeat: false,
        })?;
        if let Some(place) = self.uploaded.get_mut(slot) {
            *place = Some(id);
        }
        self.uploads += 1;
        Ok(id)
    }
}

/// Generates and uploads a species' textures ([`plants::textures`]): `None` for a species the
/// library does not know or textures that cannot be uploaded, with a problem line that says
/// which.
fn upload_plant_textures(
    r: &mut vc::Renderer,
    problems: &mut Vec<String>,
    species: &str,
) -> Option<PlantTextures> {
    let Some(textures) = plants::textures(species) else {
        problems.push(format!(
            "The textures of plant species \"{species}\" could not be made, so it is not \
             drawn: the plant library does not know it."
        ));
        return None;
    };
    match upload_textures(r, &textures) {
        Ok(t) => Some(t),
        Err(e) => {
            problems.push(format!(
                "The textures of plant species \"{species}\" could not be uploaded, so it \
                 is not drawn: {e}."
            ));
            None
        }
    }
}

/// Uploads the textures of a species.
fn upload_textures(
    r: &mut vc::Renderer,
    t: &plants::SpeciesTextures,
) -> Result<PlantTextures, String> {
    let mut upload = |image: &PlantImage, srgb: bool, repeat: bool| {
        r.add_texture(&vc::TextureDesc {
            width: image.width,
            height: image.height,
            rgba8: &image.rgba,
            color_space: if srgb {
                vc::ColorSpace::Srgb
            } else {
                vc::ColorSpace::Linear
            },
            repeat,
        })
    };
    Ok(PlantTextures {
        atlas: upload(&t.atlas, true, false)?,
        atlas_normal: match &t.atlas_normal {
            Some(n) => Some(upload(n, false, false)?),
            None => None,
        },
        bark: upload(&t.bark, true, true)?,
        bark_normal: upload(&t.bark_normal, false, true)?,
    })
}

/// The material of a plant's part: the species' textures and the materials of its parts are
/// the world's ([`PlantMaterials`]), made the first time a build asks for the species and
/// asked for by build `build`, so they stay until nothing shows them. `None` for a species
/// the library does not know or whose textures could not be uploaded (said once a build).
fn plant_part_material(
    r: &mut vc::Renderer,
    species: &mut BTreeMap<String, PlantMaterials>,
    problems: &mut Vec<String>,
    build: u64,
    name: &str,
    kind: PartKind,
    tint: [f32; 3],
) -> Option<vc::MaterialId> {
    if !species.contains_key(name) {
        let textures = upload_plant_textures(r, problems, name);
        species.insert(name.to_string(), PlantMaterials::of(textures, build));
    }
    // Just inserted, so there.
    let kept = species.get_mut(name)?;
    kept.build = build;
    let textures = kept.textures?;
    let key = (kind, tint.map(f32::to_bits));
    if let Some(&id) = kept.materials.get(&key) {
        return Some(id);
    }
    // Not one of the build's own materials ([`Scene::add_material`]): it stays.
    let id = r.add_material(&plant_material(kind, textures, tint));
    kept.materials.insert(key, id);
    Some(id)
}

/// The renderer material of a plant part: bark opaque with its normal map; foliage, flowers
/// and twigs alpha-cut at 0.5 and double-sided, foliage tinted and lit as leaves. Ported from
/// VisionCraft's `apps/visioncraft/src/scene.rs` (`plant_material_desc`).
fn plant_material(kind: PartKind, tex: PlantTextures, tint: [f32; 3]) -> vc::Material {
    let leaf = |color: [f32; 4], foliage: bool| vc::Material {
        base_color: color,
        base_color_map: Some(tex.atlas),
        normal_map: tex.atlas_normal,
        roughness: 0.6,
        alpha_mode: vc::AlphaMode::Cutout { threshold: 0.5 },
        double_sided: true,
        foliage,
        ..Default::default()
    };
    let [r, g, b] = tint;
    match kind {
        PartKind::Bark => vc::Material {
            base_color_map: Some(tex.bark),
            normal_map: Some(tex.bark_normal),
            roughness: 0.9,
            ..Default::default()
        },
        PartKind::Foliage => leaf([r, g, b, 1.0], true),
        PartKind::Flower => leaf([1.0; 4], true),
        PartKind::Twigs => leaf([1.0; 4], false),
    }
}

/// GPU-free tests of what a sync rebuilds and where character items place their characters.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::ground::DirtyGround;
    use gamecraft_world::{
        Amount, Component, EntityDraft, Footprint, Glow, ModelCollider, Sprite, TileMap, TilePlane,
    };

    #[test]
    fn the_moved_are_the_bodies_and_what_hangs_on_them() {
        fn shape() -> Component {
            Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.0, 1.0, 1.0],
                color: [0.5, 0.5, 0.5],
                solid: true,
                ..Shape::default()
            })
        }
        fn add(world: &mut World, name: &str, components: Vec<Component>) -> EntityId {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    components,
                    ..EntityDraft::default()
                })
                .unwrap()
        }
        fn child(world: &mut World, name: &str, under: EntityId) -> EntityId {
            world
                .add_entity_under(
                    EntityDraft {
                        name: name.into(),
                        position: [0.0, 1.0, 0.0],
                        ..EntityDraft::default()
                    },
                    under,
                )
                .unwrap()
        }
        let mut world = World::new("moved", 3);
        let crate_ = add(
            &mut world,
            "Crate",
            vec![
                shape(),
                Component::Body(gamecraft_world::Body::of_mass(10.0)),
            ],
        );
        let lid = child(&mut world, "Lid", crate_);
        let knob = child(&mut world, "Knob", lid);
        let wall = add(&mut world, "Wall", vec![shape()]);
        let chimney = child(&mut world, "Chimney", wall);
        let moved = moved_by_the_simulation(&world);
        assert!(moved.contains(&crate_), "the body");
        assert!(moved.contains(&lid), "its child");
        assert!(moved.contains(&knob), "its child's child");
        assert!(!moved.contains(&wall), "what stands still");
        assert!(!moved.contains(&chimney), "a child of what stands still");
        assert_eq!(moved.len(), 3);
        // The body's own shape rolls; a child without a shape draws nothing in its own
        // place; a body with a model beside its shape rolls too, since 2026-12-23 (its rows
        // follow it: `renderer/move_models.rs`); with a plant beside it, it is built where it
        // stands, as before.
        assert!(rolls(world.entity(crate_).unwrap(), &moved));
        assert!(!rolls(world.entity(lid).unwrap(), &moved));
        assert!(!rolls(world.entity(wall).unwrap(), &moved));
        let statue = add(
            &mut world,
            "Statue",
            vec![
                shape(),
                Component::Model(gamecraft_world::Model::of("statue.glb")),
                Component::Body(gamecraft_world::Body::of_mass(10.0)),
            ],
        );
        let potted = add(
            &mut world,
            "Potted",
            vec![
                Component::Model(gamecraft_world::Model::of("pot.glb")),
                Component::Body(gamecraft_world::Body::of_mass(10.0)),
            ],
        );
        // Put there as it is: what the world would say of a plant on a body is not the point.
        let plant: Component =
            serde_json::from_value(serde_json::json!({"type": "plant", "species": "oak"})).unwrap();
        world.entity_mut(potted).unwrap().components.push(plant);
        let moved = moved_by_the_simulation(&world);
        assert!(moved.contains(&statue));
        assert!(rolls(world.entity(statue).unwrap(), &moved));
        assert!(moved.contains(&potted));
        assert!(world.entity(potted).unwrap().standing_plant().is_some());
        assert!(!rolls(world.entity(potted).unwrap(), &moved));
    }

    /// Spoilbank's site: flat ground 400 m across at 2 m cells, with a road along x through
    /// the second chunk border.
    fn site_with_road() -> World {
        let mut world = World::new("site", 1);
        world.terrain = Some(Terrain::new(
            400.0,
            2.0,
            gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ));
        world
            .add_entity(EntityDraft {
                name: "Haul road".into(),
                components: vec![Component::Road(Road::new(vec![
                    [-190.0, 56.0],
                    [190.0, 56.0],
                ]))],
                ..EntityDraft::default()
            })
            .unwrap();
        world
    }

    /// A pit ten metres round and three deep at `[56, 56]`, where four chunks meet.
    fn pit(world: &World) -> World {
        let mut after = world.clone();
        after
            .soil_take(
                &Footprint::Disc {
                    center: [56.0, 56.0],
                    radius_m: 10.0,
                    falloff: 0.0,
                },
                Amount::Depth(3.0),
                None,
            )
            .unwrap();
        after
    }

    #[test]
    fn a_dig_marks_the_chunks_over_its_samples_the_ring_round_them_and_both_sides_of_a_border() {
        let world = site_with_road();
        let field = world.build_ground().unwrap().unwrap().field;
        let mut bite = world.clone();
        bite.soil_take(
            &Footprint::Disc {
                center: [0.0, 0.0],
                radius_m: 2.0,
                falloff: 0.0,
            },
            Amount::Depth(1.0),
            None,
        )
        .unwrap();
        // The centre and its four neighbours, samples 99 to 101 on both axes, with the ring:
        // one chunk.
        let dirty = DirtyGround::of(&world, &bite, &field).unwrap();
        assert_eq!(dirty.chunks, BTreeSet::from([[64, 64]]));
        assert!(!dirty.border);
        let [x0, z0, x1, z1] = dirty.area;
        // The samples' box, -2 to 2, one cell larger on every side.
        assert_eq!([x0, z0, x1, z1], [-4.0, -4.0, 4.0, 4.0]);
        // A sample on a chunk border, 64 cells along x (x = -72), is drawn by the chunk before
        // too; z = 3 is row 102, the second chunk along z.
        let mut edge = world.clone();
        edge.soil_take(
            &Footprint::Disc {
                center: [-72.0, 3.0],
                radius_m: 2.0,
                falloff: 0.0,
            },
            Amount::Depth(1.0),
            None,
        )
        .unwrap();
        let dirty = DirtyGround::of(&world, &edge, &field).unwrap();
        assert_eq!(dirty.chunks, BTreeSet::from([[0, 64], [64, 64]]));
        // A sample one short of the border is drawn by the chunk before: the normal of its
        // last vertex reads it.
        let mut near = world.clone();
        near.soil_take(
            &Footprint::Disc {
                center: [-74.0, 3.0],
                radius_m: 2.0,
                falloff: 0.0,
            },
            Amount::Depth(1.0),
            None,
        )
        .unwrap();
        let dirty = DirtyGround::of(&world, &near, &field).unwrap();
        assert_eq!(dirty.chunks, BTreeSet::from([[0, 64], [64, 64]]));
        // The pit where four chunks meet: the four, and the chunks of its road among them.
        let after = pit(&world);
        let dirty = DirtyGround::of(&world, &after, &field).unwrap();
        assert_eq!(
            dirty.chunks,
            BTreeSet::from([[64, 64], [64, 128], [128, 64], [128, 128]])
        );
        let built = crate::roads::road_meshes_over(&after, Some(&field), None);
        let over: BTreeSet<[usize; 2]> = built
            .chunks
            .iter()
            .map(RoadKey::of_road)
            .filter(|key| dirty.has(key.chunk_start()))
            .map(|key| key.chunk_start())
            .collect();
        println!(
            "the road's chunks: {:?}; over the pit: {over:?}",
            built.chunks.iter().map(|c| c.chunk).collect::<Vec<_>>()
        );
        assert_eq!(
            over,
            BTreeSet::from([[64, 64], [64, 128], [128, 64], [128, 128]])
        );
        // A dig at the terrain's border touches the apron's chunks; one inside does not.
        let mut rim = world.clone();
        rim.soil_take(
            &Footprint::Disc {
                center: [-199.0, -199.0],
                radius_m: 2.0,
                falloff: 0.0,
            },
            Amount::Depth(1.0),
            None,
        )
        .unwrap();
        let dirty = DirtyGround::of(&world, &rim, &field).unwrap();
        assert!(dirty.border);
        assert_eq!(dirty.chunks, BTreeSet::from([[0, 0]]));
        // A soils table that changed repaints every moved sample: all the layer's chunks.
        let mut repainted = after.clone();
        repainted
            .soils
            .insert("earth".into(), gamecraft_world::SoilEntry::default());
        let dirty = DirtyGround::of(&after, &repainted, &field).unwrap();
        assert_eq!(dirty.chunks.len(), 4);
        // Nothing moved, nothing is dirty; another terrain is not a change of the ground alone.
        assert!(DirtyGround::of(&world, &world, &field).is_none());
        let mut other = world.clone();
        other.terrain.as_mut().unwrap().cell_m = 1.0;
        assert!(DirtyGround::of(&world, &other, &field).is_none());
    }

    #[test]
    fn a_prism_with_its_walls_on_the_ground_near_a_dig_is_among_the_dirty_and_a_far_one_is_not() {
        let world = site_with_road();
        let after = pit(&world);
        let field = world.build_ground().unwrap().unwrap().field;
        let dirty = DirtyGround::of(&world, &after, &field).unwrap();
        assert!(dirty.prisms.is_empty());
        let prism = |on_ground: bool| {
            Component::Shape(Shape {
                kind: ShapeKind::Prism,
                outline: vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
                height_m: Some(3.0),
                base: if on_ground {
                    gamecraft_world::prism::Base::Terrain
                } else {
                    gamecraft_world::prism::Base::Flat
                },
                ..Shape::default()
            })
        };
        // A building beside the pit, its walls down to the ground: with the box of its
        // footprint half a metre short of the pit's box with its ring it is not among the
        // dirty; where the box meets it, it is the only one.
        let mut far = after.clone();
        let building = far
            .add_entity(EntityDraft {
                position: [56.0 + 14.5, 0.0, 56.0],
                components: vec![prism(true)],
                ..EntityDraft::default()
            })
            .unwrap();
        assert!(
            DirtyGround::of(&world, &far, &field)
                .unwrap()
                .prisms
                .is_empty()
        );
        let mut near = far.clone();
        near.entity_mut(building).unwrap().position = [56.0 + 14.0, 0.0, 56.0];
        assert_eq!(
            DirtyGround::of(&world, &near, &field).unwrap().prisms,
            vec![building]
        );
        // On a flat base a prism reads no ground, beside the pit or not.
        let mut flat = after.clone();
        flat.add_entity(EntityDraft {
            position: [56.0, 0.0, 56.0],
            components: vec![prism(false)],
            ..EntityDraft::default()
        })
        .unwrap();
        assert!(
            DirtyGround::of(&world, &flat, &field)
                .unwrap()
                .prisms
                .is_empty()
        );
    }

    #[test]
    fn a_prism_item_s_mesh_is_made_again_from_its_entities_over_the_new_ground_or_not_at_all() {
        let mut world = site_with_road();
        let field = world.build_ground().unwrap().unwrap().field;
        let house = world
            .add_entity(EntityDraft {
                name: "Crusher house".into(),
                // Its west corners stand on the samples (64, 52) and (64, 60), inside the pit.
                position: [56.0 + 12.0, 0.0, 56.0],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Prism,
                    outline: vec![[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]],
                    height_m: Some(3.0),
                    base: gamecraft_world::prism::Base::Terrain,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let yard = world
            .add_entity(EntityDraft {
                name: "Yard".into(),
                position: [0.0, 0.0, -56.0],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [8.0, 0.5, 8.0],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let lowest = |data: &MeshData| {
            data.positions
                .iter()
                .map(|p| p[1])
                .fold(f32::INFINITY, f32::min)
        };
        let e = world.entity(house).unwrap();
        let shape = e.visible_shape().unwrap();
        // Over the flat ground: the house's walls and roof, as many triangles as its surface
        // holds, their bottom at the ground.
        let data = ground::prism_group_mesh(&world, &[house], &field).unwrap();
        assert_eq!(
            data.triangle_count(),
            shape
                .surface(e, Some(&field), false)
                .unwrap()
                .triangle_count()
        );
        assert_eq!(lowest(&data), 0.0);
        // The pit under the house's west corners: they go down with the ground and the mesh
        // still holds as many triangles. It is inset half a percent towards the entity's
        // origin, as every merged mesh is ([`hlod::SHRINK`]), so not quite three metres.
        let dug = pit(&world).build_ground().unwrap().unwrap().field;
        let data = ground::prism_group_mesh(&world, &[house], &dug).unwrap();
        assert!(
            (lowest(&data) + 3.0 * 0.995).abs() < 1.0e-4,
            "the lowest vertex at {}",
            lowest(&data)
        );
        assert_eq!(
            data.triangle_count(),
            shape
                .surface(e, Some(&dug), false)
                .unwrap()
                .triangle_count()
        );
        // An entity that is gone, or one that draws no prism: no mesh, and the scene is built
        // whole instead.
        assert!(ground::prism_group_mesh(&world, &[house, EntityId(9999)], &dug).is_none());
        assert!(ground::prism_group_mesh(&world, &[yard], &dug).is_none());
    }

    /// A lamp: a sprite and a glow on one entity, both shown.
    fn lamp() -> EntityDraft {
        EntityDraft {
            name: "Lamp".into(),
            components: vec![
                Component::Sprite(Sprite::new("lamp", 0, [1.0, 2.0])),
                Component::Glow(Glow::new([2.0, 2.0], [1.0, 0.8, 0.5], 3.0)),
            ],
            ..EntityDraft::default()
        }
    }

    #[test]
    fn a_hidden_sprite_or_tile_map_stays_in_the_scene_s_key_and_a_hidden_glow_leaves() {
        let mut world = World::new("Lamps", 1);
        let shown = world.add_entity(lamp()).unwrap();
        let mapped = world
            .add_entity(EntityDraft {
                components: vec![Component::TileMap(TileMap::new(
                    "town",
                    TilePlane::Wall,
                    [2, 1],
                    [1.0, 1.0],
                    vec![1, 2],
                ))],
                ..EntityDraft::default()
            })
            .unwrap();
        let drawn = DrawnEntity::of(world.entity(shown).unwrap()).unwrap();
        assert!(drawn.sprite.is_some() && drawn.glow.is_some());
        assert!(pictures_only(world.entity(mapped).unwrap()));

        // The lamp's pictures are hidden one by one. A hidden sprite stays in what the entity
        // draws for the scene's key: `move_sprites` takes it from the sprite pass, and puts it
        // back, without a rebuild. A hidden glow leaves: its item is made again by a rebuild.
        world
            .entity_mut(shown)
            .unwrap()
            .sprite_mut()
            .unwrap()
            .visible = false;
        let e = world.entity(shown).unwrap();
        let now = DrawnEntity::of(e).unwrap();
        assert!(now.sprite.is_some() && now.glow.is_some());
        assert!(drawn.is(e), "hiding a sprite does not change the key");
        world.entity_mut(shown).unwrap().glow_mut().unwrap().visible = false;
        let e = world.entity(shown).unwrap();
        let now = DrawnEntity::of(e).unwrap();
        assert!(now.sprite.is_some() && now.glow.is_none());
        assert!(!drawn.is(e), "hiding a glow changes the key");
        assert!(draws(e), "the hidden sprite keeps the entity in the key");
        // A hidden glow on its own is nothing.
        let pane = world
            .add_entity(EntityDraft {
                components: vec![Component::Glow(Glow::new([2.0, 2.0], [1.0, 0.8, 0.5], 3.0))],
                ..EntityDraft::default()
            })
            .unwrap();
        assert!(draws(world.entity(pane).unwrap()));
        world.entity_mut(pane).unwrap().glow_mut().unwrap().visible = false;
        assert!(!draws(world.entity(pane).unwrap()));
        assert!(DrawnEntity::of(world.entity(pane).unwrap()).is_none());

        // A hidden map is a picture that stays: the renderer holds no map for it until a sync
        // shows it again (`refresh_tiles`), and it moves without a rebuild.
        let mapped_before = DrawnEntity::of(world.entity(mapped).unwrap()).unwrap();
        world
            .entity_mut(mapped)
            .unwrap()
            .tile_map_mut()
            .unwrap()
            .visible = false;
        assert!(pictures_only(world.entity(mapped).unwrap()));
        assert!(DrawnEntity::of(world.entity(mapped).unwrap()).is_some());
        assert!(
            mapped_before.is(world.entity(mapped).unwrap()),
            "hiding a map does not change the key"
        );
    }

    fn crate_model(scale: f64) -> Component {
        Component::Model(Model {
            asset: "models/crate.glb".into(),
            scale,
            solid: false,
            collider: ModelCollider::Box,
            visible: true,
            lod_distances_m: None,
            draw_distance_m: None,
            attachments: Vec::new(),
            wears: Vec::new(),
            emissive: None,
        })
    }

    fn world_with(components: Vec<Component>) -> (World, EntityId) {
        let mut world = World::new("key", 1);
        let id = world
            .add_entity(EntityDraft {
                name: "Subject".into(),
                scale: Scale::uniform(2.0),
                components,
                ..EntityDraft::default()
            })
            .unwrap();
        (world, id)
    }

    /// Walks and turns entity `id` ten steps; whether the first key still matches each time.
    fn still_matches_while_walking(world: &mut World, id: EntityId) -> bool {
        let key = GeometryKey::of(world, None, 0);
        (1..=10).all(|step| {
            let e = world.entity_mut(id).unwrap();
            e.position = [0.3 * f64::from(step), 0.0, -0.1 * f64::from(step)];
            e.rotation_y_deg = 9.0 * f64::from(step);
            key.matches(world, None, 0)
        })
    }

    #[test]
    fn the_picture_follows_the_clock_in_steps_of_a_minute() {
        let at = |h: f64| {
            picture_key(&Environment {
                time_of_day_h: h,
                ..Environment::default()
            })
        };
        // Within a minute of game time the key is the same; the next minute is another one.
        assert_eq!(at(14.0), at(14.0 + 0.99 / 60.0));
        assert_ne!(at(14.0), at(14.0 + 1.01 / 60.0));
        assert_eq!(at(14.0).time_of_day_h, 14.0);
        assert_eq!(at(14.0 + 0.5 / 60.0).time_of_day_h, 14.0);
        assert_eq!(at(23.999).time_of_day_h, 1439.0 / 60.0);
        // Everything else is compared as it is.
        let scaled = Environment {
            time_scale: 2.0,
            ..Environment::default()
        };
        assert_ne!(at(14.0), picture_key(&scaled));
        let cloudier = Environment {
            cloud_cover: Environment::default().cloud_cover + 0.001,
            ..Environment::default()
        };
        assert_ne!(at(14.0), picture_key(&cloudier));
        // Not the wetness of the ground, which the picture does not read: a drying ground
        // changes it every tick, and the sun, the sky and the water stay as they were set.
        let drier = Environment {
            wetness: Some(0.3),
            ..Environment::default()
        };
        assert_eq!(at(14.0), picture_key(&drier));
        assert_eq!(picture_key(&drier).wetness, None);
        // A time that is not a number reads as midnight.
        assert_eq!(at(f64::NAN).time_of_day_h, 0.0);
        assert_eq!(at(f64::INFINITY).time_of_day_h, 0.0);
    }

    #[test]
    fn a_character_with_a_model_walks_without_a_rebuild() {
        let (mut world, id) = world_with(vec![
            Component::Character(Character::default()),
            crate_model(1.5),
        ]);
        assert!(
            still_matches_while_walking(&mut world, id),
            "walking and turning keeps the geometry"
        );
        // Another asset or another scale is other geometry.
        let key = GeometryKey::of(&world, None, 0);
        world
            .entity_mut(id)
            .unwrap()
            .set_component(crate_model(2.5));
        assert!(!key.matches(&world, None, 0), "a new model scale rebuilds");
    }

    /// A world of `n` static boxes and one character, for the change-list tests.
    fn town(n: usize) -> (World, EntityId) {
        let mut world = World::new("town", 1);
        for i in 0..n {
            world
                .add_entity(EntityDraft {
                    position: [i as f64, 0.0, 0.0],
                    components: vec![Component::Shape(Shape::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let walker = world
            .add_entity(EntityDraft {
                name: "Walker".into(),
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        (world, walker)
    }

    /// Whether the key, asked through the change list from `before` to `world`, answers as the
    /// walk over every entity does.
    fn agrees(key: &GeometryKey, before: &World, world: &World) -> bool {
        let full = key.matches(world, None, 0);
        let listed = world
            .changed_entities_since(before)
            .map(|changed| key.matches_changed(world, None, 0, &changed));
        // `None`: the change list cannot be had (an entity went), the walk decides.
        listed.is_none_or(|listed| listed == full)
    }

    #[test]
    fn lights_and_water_follow_the_change_list_without_walking_the_world() {
        use gamecraft_world::{Light, Water, entity_walks};
        let (mut world, walker) = town(200);
        world
            .entity_mut(walker)
            .unwrap()
            .set_component(Component::Light(Light::default()));
        let pond = world
            .add_entity(EntityDraft {
                components: vec![Component::Water(Water::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut map = None;
        let no_lamps = BTreeMap::new();
        assert!(
            update_spots(&mut map, &world, None, &no_lamps, None),
            "the first time: all"
        );
        assert_eq!(map.as_ref().unwrap().len(), 1);
        let planned = world.environment.clone();
        assert!(water_dirty(None, &world, None, None));
        assert!(!water_dirty(
            Some(&planned),
            &world,
            Some(&world),
            Some(&[])
        ));
        // The lantern walks: its light moves, no walk, the water stands.
        let mut next = world.clone();
        next.entity_mut(walker).unwrap().position = [3.0, 0.0, 4.0];
        let changed = next.changed_entities_since(&world).unwrap();
        assert_eq!(changed, vec![walker]);
        let walks = entity_walks();
        assert!(update_spots(
            &mut map,
            &next,
            Some(&changed),
            &no_lamps,
            None
        ));
        assert!(!water_dirty(
            Some(&planned),
            &next,
            Some(&world),
            Some(&changed)
        ));
        assert_eq!(
            entity_walks(),
            walks,
            "the change list is looked at, not the world"
        );
        // A box moved: no light changes, no water changes.
        let mut box_moved = next.clone();
        let first = box_moved.entities().next().unwrap().id;
        box_moved.entity_mut(first).unwrap().position[0] += 1.0;
        let changed = box_moved.changed_entities_since(&next).unwrap();
        assert!(!update_spots(
            &mut map,
            &box_moved,
            Some(&changed),
            &no_lamps,
            None
        ));
        assert!(!water_dirty(
            Some(&planned),
            &box_moved,
            Some(&next),
            Some(&changed)
        ));
        // The lantern goes out: its light is dropped. The pond moves: the water is planned again.
        let mut dark = box_moved.clone();
        dark.entity_mut(walker)
            .unwrap()
            .set_component(Component::Light(Light {
                on: false,
                ..Light::default()
            }));
        dark.entity_mut(pond).unwrap().position[0] = 9.0;
        let changed = dark.changed_entities_since(&box_moved).unwrap();
        assert!(update_spots(
            &mut map,
            &dark,
            Some(&changed),
            &no_lamps,
            None
        ));
        assert!(map.as_ref().unwrap().is_empty());
        assert!(water_dirty(
            Some(&planned),
            &dark,
            Some(&box_moved),
            Some(&changed)
        ));
        // A pond removed has no change list; so does a new environment.
        let mut gone = dark.clone();
        gone.remove_entity(pond).unwrap();
        assert!(gone.changed_entities_since(&dark).is_none());
        let mut windy = dark.clone();
        windy.environment.time_of_day_h = 3.0;
        assert!(water_dirty(Some(&planned), &windy, Some(&dark), Some(&[])));
    }

    #[test]
    fn the_change_list_decides_as_the_walk_does() {
        let (world, walker) = town(40);
        let key = GeometryKey::of(&world, None, 0);
        // A walking character: still the same geometry, and the walk agrees.
        let mut moved = world.clone();
        moved.entity_mut(walker).unwrap().position = [5.0, 0.0, 5.0];
        assert!(agrees(&key, &world, &moved));
        assert!(key.matches_changed(&moved, None, 0, &[walker]));
        // A box recoloured, moved or hidden is other geometry.
        let ids: Vec<EntityId> = world.entities().map(|e| e.id).take(3).collect();
        for (id, edit) in ids.iter().zip([0, 1, 2]) {
            let mut other = world.clone();
            let e = other.entity_mut(*id).unwrap();
            match edit {
                0 => e.position = [9.0, 1.0, 0.0],
                1 => e.set_component(Component::Shape(Shape {
                    color: [1.0, 0.0, 0.0],
                    ..Shape::default()
                })),
                _ => e.set_component(Component::Shape(Shape {
                    visible: false,
                    ..Shape::default()
                })),
            }
            assert!(agrees(&key, &world, &other), "edit {edit}");
            assert!(!key.matches_changed(&other, None, 0, &[*id]), "edit {edit}");
        }
        // An entity that draws nothing (a bare one) changes no geometry; a new box does.
        let mut more = world.clone();
        let bare = more.add_entity(EntityDraft::default()).unwrap();
        assert!(key.matches_changed(&more, None, 0, &[bare]));
        assert!(agrees(&key, &world, &more));
        let boxed = more
            .add_entity(EntityDraft {
                components: vec![Component::Shape(Shape::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        assert!(!key.matches_changed(&more, None, 0, &[boxed]));
        assert!(agrees(&key, &world, &more));
        // Other terrain or other assets are other geometry whatever changed.
        assert!(!key.matches_changed(&world, None, 1, &[]));
    }

    /// A foretelling looks at the entities that changed and makes no key of the world before
    /// ([`GeometryKey::same_but_for`]): it says what that key says, for a walker, a body that
    /// rolls, what hangs on a body, a box that moves, comes, goes dark or changes, another
    /// terrain and another field, and it walks over the entities of neither world.
    #[test]
    fn a_foretelling_by_the_change_list_says_what_the_key_of_the_world_before_says() {
        use gamecraft_world::entity_walk_places;
        let (mut before, walker) = town(40);
        let boxes: Vec<EntityId> = before.entities().map(|e| e.id).take(4).collect();
        let (still, rolling, carrier, dark) = (boxes[0], boxes[1], boxes[2], boxes[3]);
        for id in [rolling, carrier] {
            before
                .entity_mut(id)
                .unwrap()
                .set_component(Component::Body(gamecraft_world::Body::of_mass(10.0)));
        }
        let hung = before
            .add_entity_under(
                EntityDraft {
                    name: "Hung".into(),
                    // Below a body a child holds no collider.
                    components: vec![Component::Shape(Shape {
                        solid: false,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                },
                carrier,
            )
            .unwrap();
        // What the key of the world before says of `world`, and whether the foretelling's
        // comparison says the same without a walk.
        let check = |world: &World, what: &str| -> bool {
            let changed = world.changed_entities_since(&before).unwrap();
            let by_key =
                GeometryKey::of_shape(&before, None, 0).matches_changed(world, None, 0, &changed);
            let walks = entity_walk_places();
            let by_list = GeometryKey::same_but_for(&before, None, world, None, &changed);
            let walked = gamecraft_world::entity_walk_places_since(&walks);
            assert!(walked.is_empty(), "{what}: walked {walked:#?}");
            assert_eq!(by_list, by_key, "{what}");
            by_list
        };
        let edited = |edit: &dyn Fn(&mut World)| {
            let mut world = before.clone();
            edit(&mut world);
            world
        };
        let step = |id: EntityId| {
            edited(&|w: &mut World| w.entity_mut(id).unwrap().position = [3.0, 2.0, 1.0])
        };
        assert!(check(&before.clone(), "nothing changed"));
        assert!(check(&step(walker), "a walker walks"));
        assert!(check(&step(rolling), "a body rolls"));
        assert!(check(&step(hung), "what hangs on a body goes with it"));
        assert!(!check(&step(still), "a box that stands is built again"));
        assert!(!check(
            &edited(&|w: &mut World| {
                w.entity_mut(dark)
                    .unwrap()
                    .set_component(Component::Shape(Shape {
                        visible: false,
                        ..Shape::default()
                    }));
            }),
            "a box hidden"
        ));
        assert!(!check(
            &edited(&|w: &mut World| {
                w.entity_mut(rolling)
                    .unwrap()
                    .set_component(Component::Shape(Shape {
                        color: [1.0, 0.0, 0.0],
                        ..Shape::default()
                    }));
            }),
            "a body recoloured"
        ));
        assert!(check(
            &edited(&|w: &mut World| {
                w.add_entity(EntityDraft::default()).unwrap();
            }),
            "an entity that draws nothing comes"
        ));
        assert!(!check(
            &edited(&|w: &mut World| {
                w.add_entity(EntityDraft {
                    components: vec![Component::Shape(Shape::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
            }),
            "a box comes"
        ));
        assert!(!check(
            &edited(&|w: &mut World| w.terrain = Some(Terrain::default())),
            "another terrain"
        ));
        // Another grid of the height field is other geometry, as the key says it.
        let field = Terrain::default().build().unwrap();
        assert!(!GeometryKey::same_but_for(
            &before,
            None,
            &before,
            Some(&field),
            &[]
        ));
        assert!(!GeometryKey::of_shape(&before, None, 0).matches_changed(
            &before,
            Some(&field),
            0,
            &[]
        ));
        // One entity asked alone is moved when the walk over all says so.
        let moved = moved_by_the_simulation(&before);
        for e in before.entities() {
            assert_eq!(moved_one(&before, e), moved.contains(&e.id), "{}", e.name);
        }
    }

    #[test]
    fn a_character_without_a_model_still_walks_and_a_static_model_still_rebuilds() {
        let (mut world, id) = world_with(vec![Component::Character(Character::default())]);
        assert!(still_matches_while_walking(&mut world, id));
        let (mut world, id) = world_with(vec![crate_model(1.0)]);
        assert!(
            !still_matches_while_walking(&mut world, id),
            "a model without a character is static geometry"
        );
    }

    #[test]
    fn a_hidden_character_without_a_model_draws_no_capsule() {
        // The unseen driver of a car (since 2026-12-07): a pack hides the character, and the
        // car is what is drawn; no capsule takes its place.
        let (mut world, id) = world_with(vec![Component::Character(Character::default())]);
        let shown = GeometryKey::of(&world, None, 0);
        assert!(draws(world.entity(id).unwrap()));
        world
            .entity_mut(id)
            .unwrap()
            .character_mut()
            .unwrap()
            .visible = false;
        let e = world.entity(id).unwrap();
        assert!(!draws(e), "a hidden character draws nothing");
        assert!(DrawnEntity::of(e).is_none());
        assert!(
            !shown.matches(&world, None, 0),
            "hiding a character is other geometry"
        );
        world
            .entity_mut(id)
            .unwrap()
            .character_mut()
            .unwrap()
            .visible = true;
        assert!(shown.matches(&world, None, 0));
    }

    #[test]
    fn a_hidden_model_draws_nothing_and_hiding_or_showing_it_is_other_geometry() {
        // A model alone, hidden: nothing is built from the entity.
        let (mut world, id) = world_with(vec![crate_model(1.0)]);
        let shown = GeometryKey::of(&world, None, 0);
        world.entity_mut(id).unwrap().model_mut().unwrap().visible = false;
        let e = world.entity(id).unwrap();
        assert!(!draws(e), "a hidden model draws nothing");
        assert!(DrawnEntity::of(e).is_none());
        assert!(e.model().is_some(), "the simulation still has it");
        assert!(
            !shown.matches(&world, None, 0),
            "hiding a model is other geometry"
        );
        let hidden = GeometryKey::of(&world, None, 0);
        world.entity_mut(id).unwrap().model_mut().unwrap().visible = true;
        assert!(
            !hidden.matches(&world, None, 0),
            "showing a model is other geometry"
        );
        assert!(shown.matches(&world, None, 0));
        // A character whose model is hidden draws nothing either: no capsule takes its place.
        let (mut world, id) = world_with(vec![
            Component::Character(Character::default()),
            crate_model(1.0),
        ]);
        let shown = GeometryKey::of(&world, None, 0);
        assert!(draws(world.entity(id).unwrap()));
        world.entity_mut(id).unwrap().model_mut().unwrap().visible = false;
        assert!(!draws(world.entity(id).unwrap()));
        assert!(DrawnEntity::of(world.entity(id).unwrap()).is_none());
        assert!(!shown.matches(&world, None, 0));
        // A hidden model beside a shown shape: the shape draws on.
        let (mut world, id) = world_with(vec![
            crate_model(1.0),
            Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0, 1.0, 1.0],
                color: [0.5, 0.5, 0.5],
                solid: true,
                visible: true,
                ..Shape::default()
            }),
        ]);
        world.entity_mut(id).unwrap().model_mut().unwrap().visible = false;
        let drawn = DrawnEntity::of(world.entity(id).unwrap()).unwrap();
        assert!(drawn.shape.is_some());
    }

    #[test]
    fn a_character_with_a_model_is_placed_as_its_model_and_falls_on_its_side() {
        let (mut world, id) = world_with(vec![
            Component::Character(Character::default()),
            crate_model(1.5),
        ]);
        let e = world.entity_mut(id).unwrap();
        e.position = [4.0, 1.0, -2.0];
        e.rotation_y_deg = 30.0;
        let e = world.entity(id).unwrap();
        // The model's scale times the entity's, as a model without a character is placed.
        let drawn = whole_instance(e, Body::Model { size: 1.0 }, None);
        assert_eq!(drawn, placement([4.0, 1.0, -2.0], 30.0, [3.0; 3]));
        let stand_in = whole_instance(
            e,
            Body::Model {
                size: MISSING_MODEL_SIZE_M,
            },
            None,
        );
        assert_eq!(
            stand_in,
            placement([4.0, 1.0, -2.0], 30.0, [MISSING_MODEL_SIZE_M * 3.0; 3])
        );
        // The capsule is not scaled, as before.
        let capsule = whole_instance(e, Body::Capsule { radius_m: 0.3 }, None);
        assert_eq!(capsule, placement([4.0, 1.0, -2.0], 30.0, [1.0; 3]));
        // Down: lying on its side, scaled, its side on the ground.
        world
            .entity_mut(id)
            .unwrap()
            .set_component(Component::Health(gamecraft_world::Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        let e = world.entity(id).unwrap();
        let radius = Character::default().radius_m;
        assert_eq!(
            whole_instance(e, Body::Model { size: 1.0 }, None),
            lying([4.0, 1.0, -2.0], 30.0, radius, 3.0)
        );
        let up = whole_instance(e, Body::Model { size: 1.0 }, None).transform_vector3(Vec3::Y);
        assert!(up.y.abs() < 1e-5, "the model's up lies flat: {up}");
    }

    #[test]
    fn a_body_that_is_down_is_met_where_it_is_drawn() {
        // Every stance, a lean each way, any facing: the ends of the capsule the simulation
        // says its body is are the ends of the drawn body's, put there by its transform.
        let character = Character::default();
        for (upright, lean, yaw_deg) in [
            (1.0, 0.0, 0.0),
            (1.0, 1.0, 30.0),
            (0.55, -0.5, 145.0),
            (0.2, 0.0, 90.0),
            (0.1, 0.7, 250.0),
        ] {
            let posture = gamecraft_sim::Posture {
                upright,
                lean,
                ..Default::default()
            };
            let at = [4.0, 1.0, -2.0];
            let drawn = lying(at, yaw_deg, character.radius_m, 1.0);
            // The body as it is posed, before the item's transform: at the origin, facing north.
            let (a, b, _) = posture.capsule([0.0; 3], 0.0, &character);
            let (met_a, met_b, _) = posture.body_capsule(
                at,
                yaw_deg,
                &character,
                gamecraft_sim::BodyPlace::on_foot(true),
            );
            for (posed, met) in [(a, met_a), (b, met_b)] {
                let seen = drawn.transform_point3(DVec3::from_array(posed).as_vec3());
                let met = DVec3::from_array(met).as_vec3();
                assert!(
                    (seen - met).length() < 1e-5,
                    "upright {upright}, lean {lean}, yaw {yaw_deg}: drawn {seen}, met {met}"
                );
            }
        }
    }

    /// A group of three characters' entries as a sync builds it: their poses as built
    /// (`poses`), every entry in the list at its place among the ids.
    fn group(ids: &[EntityId], paths: &[&[&str]], poses: &[Mat4]) -> CharacterGroup {
        CharacterGroup {
            items: Vec::new(),
            ids: ids.to_vec(),
            mounts: paths
                .iter()
                .map(|path| {
                    if path.is_empty() {
                        Mount::Own
                    } else {
                        Mount::Attached(path.iter().map(|s| s.to_string()).collect())
                    }
                })
                .collect(),
            instances: poses.to_vec(),
            left_out: Vec::new(),
            body: Body::Model { size: 1.0 },
            model: None,
            locomotion: Vec::new(),
            resend: false,
            as_move: false,
            last: Vec::new(),
            on_skeleton: false,
            on_rig: false,
            posed: Vec::new(),
            skin_levels: Vec::new(),
        }
    }

    /// Which instance a body that fell is drawn with, and all that stands on it: the box of its
    /// fall alone for what is posed on a skeleton, the model turned as a whole in the box for
    /// what is not, by the group and not by the caller; a seat, a drag and a body without a
    /// record as before, the same for both.
    #[test]
    fn a_group_draws_a_fallen_body_by_what_poses_it() {
        let (mut world, id) = world_with(vec![
            Component::Character(Character::default()),
            crate_model(1.0),
            Component::Health(gamecraft_world::Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }),
        ]);
        world.entity_mut(id).unwrap().model_mut().unwrap().wears =
            vec![gamecraft_world::gear::Worn {
                mount: "socket_head".into(),
                ..gamecraft_world::gear::Worn::of("gear/helmet.glb")
            }];
        world.set_model_sockets(BTreeMap::from([(
            "models/crate.glb".into(),
            BTreeMap::from([(
                "head".into(),
                gamecraft_world::Socket {
                    position: [0.0, 0.7, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    joint: None,
                    local: Default::default(),
                    hides: Vec::new(),
                    covers: Vec::new(),
                },
            )]),
        )]));
        let e = world.entity(id).unwrap();
        let fall = collapse_pose::Fall {
            clip: None,
            since_tick: 0,
            down_s: 1.0,
            own: true,
            slump: false,
            head_deg: 180.0,
            lies: gamecraft_world::LiesOn::Supine,
            resting: true,
            began_prone: false,
            began_in: [0.6, 1.8, 0.3],
            centre: Vec3::new(3.0, 0.15, -2.0),
            turn: glam::Quat::from_rotation_x(core::f32::consts::FRAC_PI_2),
            size: Vec3::new(0.6, 1.8, 0.3),
        };
        let fell = BodyMotion {
            fall: Some(fall),
            ..BodyMotion::default()
        };
        let mut plain = group(&[id], &[&[]], &[Mat4::IDENTITY]);
        let whole = plain.instance_of(e, Some(&fell));
        assert_eq!(whole, whole_instance(e, plain.body, Some(&fell)));
        // The model's feet are at the sole end of the box, on its axis.
        let feet = whole.transform_point3(Vec3::ZERO);
        let sole = fall.instance().transform_point3(Vec3::new(0.0, -0.9, 0.0));
        assert!((feet - sole).length() < 1e-5, "{feet} against {sole}");
        // A rigid item on that model stays where it sits on it: the list has it there, and no
        // pose moves it.
        let hands = BTreeMap::new();
        let helmet = mount_pose(&world, e, &Mount::Worn(0), &hands, || whole).unwrap();
        let on_the_model = whole.transform_point3(Vec3::new(0.0, 0.7, 0.0));
        let drawn = helmet.transform_point3(Vec3::ZERO);
        assert!(
            (drawn - on_the_model).length() < 1e-5,
            "{drawn} against {on_the_model}"
        );
        // A body posed by its own rig, and gear on the skeleton: the box alone.
        plain.on_rig = true;
        assert_eq!(plain.instance_of(e, Some(&fell)), fall.instance());
        plain.on_rig = false;
        plain.on_skeleton = true;
        assert_eq!(plain.instance_of(e, Some(&fell)), fall.instance());
        // In a seat, up in the document's place whatever the record says; dragged without a
        // record, on its back; without either, on its side: the same, posed or whole.
        let radius = Character::default().radius_m;
        let normal = Some([0.0, 1.0, 0.0]);
        for (motion, wanted) in [
            (
                BodyMotion {
                    seat: crate::seated::Seat::Lap,
                    ..fell
                },
                placement_of(e, [e.scale.middle(); 3]),
            ),
            (
                BodyMotion {
                    dragged: true,
                    dragged_normal: normal,
                    ..BodyMotion::default()
                },
                lying_back(e.position, e.rotation_y_deg, e.scale.middle(), normal),
            ),
            (
                BodyMotion::default(),
                lying(e.position, e.rotation_y_deg, radius, e.scale.middle()),
            ),
        ] {
            assert_eq!(posed_instance(e, plain.body, Some(&motion)), wanted);
            assert_eq!(whole_instance(e, plain.body, Some(&motion)), wanted);
        }
        // Dragged with a record, the box is where the drag has it.
        let dragged = BodyMotion {
            dragged: true,
            ..fell
        };
        assert_eq!(
            posed_instance(e, plain.body, Some(&dragged)),
            fall.instance()
        );
    }

    #[test]
    fn slot_sources_follow_the_switch_and_leave_unmounted_slots_out() {
        use gamecraft_world::{Launcher, Socket, WeaponSlot, Weapons};
        let slot = |name: &str, held: Option<&str>, stowed: Option<&str>| WeaponSlot {
            name: name.into(),
            launcher: Launcher::default(),
            model: Some(format!("models/{name}.glb")),
            held_socket: held.map(str::to_owned),
            stowed_socket: stowed.map(str::to_owned),
            attachments: Vec::new(),
            switch_s: WeaponSlot::DEFAULT_SWITCH_S,
        };
        let (mut world, id) = world_with(vec![
            Component::Character(Character::default()),
            crate_model(1.0),
            Component::Weapons(Weapons {
                slots: vec![
                    slot("rifle", Some("hand"), Some("back")),
                    slot("sidearm", Some("hand"), None),
                ],
                active: 0,
            }),
        ]);
        let socket = |y| Socket {
            position: [0.0, y, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            joint: None,
            local: Default::default(),
            hides: Vec::new(),
            covers: Vec::new(),
        };
        world.set_model_sockets(BTreeMap::from([(
            "models/crate.glb".into(),
            BTreeMap::from([("hand".into(), socket(1.0)), ("back".into(), socket(0.5))]),
        )]));
        let e = world.entity(id).unwrap();
        let first = Mount::Slot(0, Vec::new());
        let second = Mount::Slot(1, Vec::new());
        let empty = BTreeMap::new();
        let own = || whole_instance(e, Body::Model { size: 1.0 }, None);
        assert!(mount_pose(&world, e, &first, &empty, own).is_some());
        assert!(mount_pose(&world, e, &second, &empty, own).is_none());
        let switched = BTreeMap::from([(id, Hands::on_document(1))]);
        let stowed = mount_pose(&world, e, &first, &switched, own).unwrap();
        let in_hands = mount_pose(&world, e, &second, &switched, own).unwrap();
        assert!(in_hands.w_axis.y > stowed.w_axis.y);
        world.set_model_sockets(BTreeMap::new());
        let mut weapon = group(&[id], &[&[]], &[Mat4::IDENTITY]);
        weapon.mounts[0] = second;
        assert_eq!(
            weapon
                .placed_in(&world, None, &switched, &[], &BTreeMap::new())
                .1,
            [0]
        );
        assert!(
            weapon
                .placed_in(&world, Some(id), &switched, &[], &BTreeMap::new())
                .1
                .is_empty()
        );
    }

    /// A slot held without a `held_socket` is at the hand ([`crate::held_item::HELD_SOCKET`]),
    /// nowhere on a model that has no such socket; and what is mounted on a slot's model is
    /// drawn below it, on the slot's frame: the chain of sockets and scales, as an
    /// attachment's below the entity's model is ([`slot_chain`]), following the slot from its
    /// held socket to its stowed one.
    #[test]
    fn a_slot_without_a_held_socket_is_at_the_hand_and_its_mounts_follow_it() {
        use gamecraft_world::attachments::Attachment;
        use gamecraft_world::{Launcher, Socket, WeaponSlot, Weapons};
        let (mut world, id) = world_with(vec![
            Component::Character(Character::default()),
            crate_model(1.0),
            Component::Weapons(Weapons {
                slots: vec![WeaponSlot {
                    name: "rifle".into(),
                    launcher: Launcher::default(),
                    model: Some("models/rifle.glb".into()),
                    held_socket: None,
                    stowed_socket: Some("back".into()),
                    attachments: vec![Attachment {
                        scale: 2.0,
                        ..Attachment::new("rail_top", "models/optic.glb")
                    }],
                    switch_s: WeaponSlot::DEFAULT_SWITCH_S,
                }],
                active: 0,
            }),
        ]);
        let socket = |y: f64, joint: Option<&str>| Socket {
            position: [0.0, y, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            joint: joint.map(str::to_owned),
            local: Default::default(),
            hides: Vec::new(),
            covers: Vec::new(),
        };
        world.set_model_sockets(BTreeMap::from([
            (
                "models/crate.glb".into(),
                BTreeMap::from([
                    ("hand_r".into(), socket(1.0, Some("hand_r"))),
                    ("back".into(), socket(0.5, None)),
                ]),
            ),
            (
                "models/rifle.glb".into(),
                BTreeMap::from([("rail_top".into(), socket(0.1, None))]),
            ),
        ]));
        let empty = BTreeMap::new();
        let as_is = || Mat4::IDENTITY;
        let optic = Mount::Slot(0, vec!["rail_top".into()]);
        let e = world.entity(id).unwrap();
        // Held: at the hand; the optic on the rifle's rail, 10 cm above the rifle's origin
        // (where its socket is), scaled 2.
        let hand = mount_socket(&world, e, &Mount::Slot(0, Vec::new()), &empty).unwrap();
        assert_eq!(hand.0, crate::held_item::HELD_SOCKET);
        assert_eq!(hand.1.w_axis.y, 1.0);
        let below = slot_below(&world, e, 0, &["rail_top".into()]).unwrap();
        assert!((below.w_axis.y - 0.1).abs() < 1e-12, "{below}");
        assert_eq!(below.x_axis.x, 2.0, "the optic's scale is the chain's");
        let chain = mount_socket(&world, e, &optic, &empty).unwrap();
        assert!((chain.1.w_axis.y - 1.1).abs() < 1e-12, "{chain:?}");
        assert_eq!(weapon_asset(e, &optic), Some("models/optic.glb"));
        assert_eq!(
            weapon_asset(e, &Mount::Slot(0, Vec::new())),
            Some("models/rifle.glb")
        );
        // Over a switch the rifle lowers with what is mounted on it; stowed, both on the back.
        let switching = BTreeMap::from([(
            id,
            Hands {
                active: 0,
                switching: Some(held::Switch {
                    from: 1,
                    to: 0,
                    progress: 0.25,
                }),
            },
        )]);
        let lowered = mount_pose(&world, e, &optic, &switching, as_is).unwrap();
        assert!(lowered.w_axis.y < 1.2);
        let stowed = BTreeMap::from([(id, Hands::on_document(1))]);
        let back = mount_socket(&world, e, &optic, &stowed).unwrap();
        assert_eq!(back.0, "back");
        // On the back's socket (0.5 m up) and the rail above the rifle's origin (0.1 m): a
        // mount sits on its socket whatever its own scale, which is in its axes.
        assert!((back.1.w_axis.y - 0.6).abs() < 1e-12, "{back:?}");
        assert_eq!(back.1.x_axis.x, 2.0, "the optic's scale is its own");
        // A model without a hand holds nothing at the hand's place.
        world.set_model_sockets(BTreeMap::from([(
            "models/crate.glb".into(),
            BTreeMap::from([("back".into(), socket(0.5, None))]),
        )]));
        let e = world.entity(id).unwrap();
        assert!(mount_pose(&world, e, &Mount::Slot(0, Vec::new()), &empty, as_is).is_none());
    }

    /// The list a character group draws is made with the entries it leaves out told apart
    /// ([`CharacterGroup::placed_in`]) and each entry found through them
    /// ([`CharacterGroup::listed_at`]): nothing hidden, each is where the ids have it; the
    /// player's own body hidden (a first-person view), the entries after it sit one place
    /// lower and each is found there; what the hidden one carries stays; an entity the world
    /// no longer has is left out the same way. An entry's place among the ids is never taken
    /// for its place in the list (`fix/rows-of`).
    #[test]
    fn a_character_group_lists_each_entry_where_the_instance_list_has_it() {
        let mut world = World::new("squad", 1);
        let mut ids = Vec::new();
        for (name, x) in [("Player", 0.0), ("Second", 5.0), ("Third", 10.0)] {
            ids.push(
                world
                    .add_entity(EntityDraft {
                        name: name.into(),
                        position: [x, 0.0, 0.0],
                        components: vec![
                            Component::Character(Character::default()),
                            crate_model(1.0),
                        ],
                        ..EntityDraft::default()
                    })
                    .unwrap(),
            );
        }
        let body = Body::Model { size: 1.0 };
        let poses: Vec<Mat4> = ids
            .iter()
            .map(|id| whole_instance(world.entity(*id).unwrap(), body, None))
            .collect();
        assert_ne!(poses[0], poses[1], "they stand apart");
        let mut bodies = group(&ids, &[&[], &[], &[]], &poses);
        // Where each entry is found once the group keeps what `placed_in` says; the fourth is
        // no entry of the group.
        let found = |group: &mut CharacterGroup, left_out: &[usize]| {
            group.left_out = left_out.to_vec();
            (0..4).map(|at| group.listed_at(at)).collect::<Vec<_>>()
        };

        // Nothing hidden: every entry, where the ids have it.
        let (instances, left_out) =
            bodies.placed_in(&world, None, &BTreeMap::new(), &[], &BTreeMap::new());
        assert_eq!(
            (instances, left_out.clone()),
            (poses.clone(), Vec::<usize>::new())
        );
        assert_eq!(
            found(&mut bodies, &left_out),
            [Some(0), Some(1), Some(2), None]
        );

        // The player's body hidden: out of the list; Second and Third sit one place lower.
        let (instances, left_out) = bodies.placed_in(
            &world,
            Some(ids[0]),
            &BTreeMap::new(),
            &[],
            &BTreeMap::new(),
        );
        assert_eq!(instances, [poses[1], poses[2]]);
        assert_eq!(left_out, [0]);
        assert_eq!(
            found(&mut bodies, &left_out),
            [None, Some(0), Some(1), None]
        );
        // Hidden in the middle: only Third sits lower.
        let (instances, left_out) = bodies.placed_in(
            &world,
            Some(ids[1]),
            &BTreeMap::new(),
            &[],
            &BTreeMap::new(),
        );
        assert_eq!(instances, [poses[0], poses[2]]);
        assert_eq!(left_out, [1]);
        assert_eq!(
            found(&mut bodies, &left_out),
            [Some(0), None, Some(1), None]
        );
        // Hidden, the last: nobody sits lower.
        let (instances, left_out) = bodies.placed_in(
            &world,
            Some(ids[2]),
            &BTreeMap::new(),
            &[],
            &BTreeMap::new(),
        );
        assert_eq!(instances, [poses[0], poses[1]]);
        assert_eq!(left_out, [2]);
        assert_eq!(
            found(&mut bodies, &left_out),
            [Some(0), Some(1), None, None]
        );
        // A character that is not in the group, hidden: every entry stays.
        assert_eq!(
            bodies.placed_in(
                &world,
                Some(EntityId(99)),
                &BTreeMap::new(),
                &[],
                &BTreeMap::new(),
            ),
            (poses.clone(), Vec::<usize>::new())
        );

        // What the hidden one carries stays in the list: the player's body goes, his rifle
        // stays, and only Second sits lower.
        let mut carried = group(
            &[ids[0], ids[0], ids[1]],
            &[&[], &["socket_rifle"], &[]],
            &[poses[0], poses[0], poses[1]],
        );
        let (instances, left_out) = carried.placed_in(
            &world,
            Some(ids[0]),
            &BTreeMap::new(),
            &[],
            &BTreeMap::new(),
        );
        assert_eq!(
            instances,
            [poses[0], poses[1]],
            "the rifle (no socket measured: on the entity's frame), then Second"
        );
        assert_eq!(left_out, [0]);
        assert_eq!(
            found(&mut carried, &left_out),
            [None, Some(0), Some(1), None]
        );

        // An entity the world no longer has is left out the same way.
        let mut gone = world.clone();
        gone.remove_entity(ids[1]).unwrap();
        let (instances, left_out) =
            bodies.placed_in(&gone, None, &BTreeMap::new(), &[], &BTreeMap::new());
        assert_eq!(instances, [poses[0], poses[2]]);
        assert_eq!(left_out, [1]);
        assert_eq!(
            found(&mut bodies, &left_out),
            [Some(0), None, Some(1), None]
        );
    }
    #[test]
    fn a_far_cell_is_merged_by_colour_and_keeps_no_empty_part() {
        let mut world = World::new("f", 1);
        let add = |world: &mut World, at: [f64; 3], color: [f32; 3], visible: bool| {
            world
                .add_entity(EntityDraft {
                    position: at,
                    components: vec![Component::Shape(Shape {
                        visible,
                        kind: ShapeKind::Box,
                        size: [4.0, 3.0, 4.0],
                        color,
                        solid: false,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap()
        };
        let red = [0.8_f32, 0.2, 0.2];
        let green = [0.2_f32, 0.8, 0.2];
        let members = [
            add(&mut world, [10.0, 0.0, 10.0], red, true),
            add(&mut world, [20.0, 0.0, 10.0], green, true),
            add(&mut world, [30.0, 0.0, 10.0], red, true),
            add(&mut world, [40.0, 0.0, 10.0], [0.2, 0.2, 0.8], false),
        ];
        let resident = BTreeMap::new();
        let meshes = cell_meshes(
            &members,
            &world,
            &resident,
            &FarModels::default(),
            &mut plants::Coarsest::default(),
        );
        assert!(!meshes.over, "four boxes fit");
        assert!(meshes.models.is_empty(), "no model: no material part");
        // Two colours: the hidden shape is no part, and no part is empty.
        assert_eq!(meshes.colours.len(), 2, "two colours, two parts");
        let merged = meshes.colours.get(&red.map(f32::to_bits)).unwrap();
        assert_eq!((merged.triangles(), merged.positions.len()), (24, 48));
        assert!(
            meshes.colours.values().all(|m| !m.indices.is_empty()),
            "no empty part"
        );
        // The parts are in colour order (the colours' bits, so a stable order).
        let keys: Vec<[u32; 3]> = meshes.colours.keys().copied().collect();
        assert!(keys.windows(2).all(|k| k[0] < k[1]), "{keys:?}");
    }

    /// A block of the horizon level that waits for its meshes, `vertices` of them, at the
    /// level the frame before left it.
    /// A plant takes part in its cell's far level like a shape: planned, counted, and merged
    /// at its farthest level beside the entity's shape; an unknown species takes no part.
    #[test]
    fn a_plant_takes_part_in_its_cells_far_level_at_its_farthest_level() {
        let mut world = World::new("plants", 1);
        let plant = |species: &str, seed: u64| {
            Component::Plant(gamecraft_world::Plant {
                species: species.into(),
                seed,
                growth: 1.0,
                leaf_density_per_m: None,
                felled: None,
            })
        };
        let add = |world: &mut World, name: &str, at: [f64; 3], components: Vec<Component>| {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: at,
                    rotation_y_deg: 30.0,
                    components,
                    ..EntityDraft::default()
                })
                .unwrap()
        };
        let oak = add(
            &mut world,
            "Oak",
            [10.0, 0.0, 10.0],
            vec![plant("quercus-robur", 3)],
        );
        let odd = add(
            &mut world,
            "Odd",
            [20.0, 0.0, 10.0],
            vec![plant("quercus-robr", 3)],
        );
        let planter = add(
            &mut world,
            "Planter",
            [30.0, 0.0, 10.0],
            vec![
                Component::Shape(gamecraft_world::Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [2.0, 1.0, 2.0],
                    color: [0.5, 0.5, 0.5],
                    solid: false,
                    ..gamecraft_world::Shape::default()
                }),
                plant("betula-pendula", 1),
            ],
        );
        let resident = BTreeMap::new();
        let mut coarsest = plants::Coarsest::default();
        let mut notes = Vec::new();
        let plan = HlodPlan::of(&world, &resident, 0, &mut coarsest, &mut notes);
        assert!(notes.is_empty(), "{notes:?}");
        let cell = Cell::of(10.0, 10.0);
        assert_eq!(plan.cells.len(), 1, "one cell has static entities");
        let Some((cell_plan, members)) = plan.cells.get(&cell) else {
            panic!("the cell is planned");
        };
        assert_eq!(members.len(), 2, "the oak and the planter");
        assert!(
            members.contains(&oak) && members.contains(&planter) && !members.contains(&odd),
            "the unknown species takes no part: {members:?}"
        );
        // A plant alone ends where a shape alone does: the cell's plan says where.
        assert_eq!(plan.end_of(oak), Some(NEAR_MIN_M));
        assert_eq!(plan.end_of(planter), Some(NEAR_MIN_M));
        assert_eq!(plan.end_of(odd), None);
        assert_eq!(plan.blocks.len(), 1, "and its block");
        // Merged: the planter's box by colour, the oak and the birch by species and material.
        let meshes = cell_meshes(
            members,
            &world,
            &resident,
            &FarModels::default(),
            &mut coarsest,
        );
        assert!(!meshes.over);
        assert_eq!(meshes.colours.len(), 1, "the planter's box");
        assert_eq!(meshes.plant_count, 2);
        let species: BTreeSet<&str> = meshes
            .plants
            .iter()
            .map(|(part, _)| part.species.as_str())
            .collect();
        assert_eq!(species, BTreeSet::from(["betula-pendula", "quercus-robur"]));
        assert!(meshes.plants.iter().all(|(_, m)| !m.indices.is_empty()));
        assert!(meshes.plant_triangles > 0 && meshes.plant_triangles < 1_000_000);
        // What the plan counted is what the merge pushed: the box's vertices and the plants'.
        let (_, vertices) = placed(
            members,
            &world,
            &resident,
            &FarModels::default(),
            &mut coarsest,
        );
        let pushed = meshes
            .colours
            .values()
            .chain(meshes.plants.iter().map(|(_, m)| m))
            .map(|m| m.positions.len())
            .sum::<usize>();
        assert_eq!(vertices, pushed);
        assert_eq!(cell_plan.cells, 1);
        // Another seed is another cell: its hash moves.
        world
            .entity_mut(oak)
            .unwrap()
            .set_component(plant("quercus-robur", 4));
        let again = HlodPlan::of(&world, &resident, 0, &mut coarsest, &mut notes);
        let Some((other, _)) = again.cells.get(&cell) else {
            panic!("the cell is planned");
        };
        assert_ne!(other.hash, cell_plan.hash, "another seed");
        // A cell of a plant alone, far away, has a far level of its own.
        let lone = add(
            &mut world,
            "Lone",
            [1000.0, 0.0, 1000.0],
            vec![plant("quercus-robur", 3)],
        );
        let again = HlodPlan::of(&world, &resident, 0, &mut coarsest, &mut notes);
        let (lone_plan, lone_members) = again.cells.get(&Cell::of(1000.0, 1000.0)).unwrap();
        assert_eq!(lone_members, &[lone]);
        assert_eq!(lone_plan.near_m, NEAR_MIN_M);
    }

    /// An instance is found by its place, and named where its place is over the border of the
    /// cell of its entity: a mount's, or a coordinate that rounds to the border.
    #[test]
    fn an_instance_over_the_border_names_its_cell() {
        let mut w = World::new("border", 1);
        let id = w.add_entity(EntityDraft::default()).unwrap();
        let mut e = w.entity(id).unwrap().clone();
        for (x, at, want) in [
            (5.0, 5.0, vc::StandIn::Placed),
            (127.0, 129.0, vc::StandIn::Of(0, -1)),
            (127.999_999_999, 128.0, vc::StandIn::Of(0, -1)),
            (-0.5, -0.5, vc::StandIn::Placed),
        ] {
            e.position = [x, 0.0, -3.0];
            let at = Mat4::from_translation(Vec3::new(at, 0.0, -3.0));
            assert_eq!(super::stand_in(&e, &at), want, "{x}");
        }
        assert_eq!(f64::from(vc::BLOCK_M), hlod::CELL_M);
    }

    fn waiting(cell: Cell, level: Option<usize>, vertices: usize) -> (Cell, HlodBuilt) {
        let mut built = HlodBuilt::empty((cell, 7, HORIZON_M.to_bits()), HORIZON_M, 4);
        built.level = level;
        built.pending = Some(Pending {
            placed: Vec::new(),
            vertices,
        });
        (cell, built)
    }

    #[test]
    fn a_live_frame_merges_a_frames_worth_of_blocks_and_a_picture_every_one() {
        // In block order: one still within the horizon, then 20 000, 20 000 and 40 000
        // vertices (60 000 together, 100 000 not).
        let horizon: BTreeMap<Cell, HlodBuilt> = [
            waiting(Cell { x: 0, z: 0 }, Some(0), 10_000),
            waiting(Cell { x: 0, z: 1 }, Some(1), 20_000),
            waiting(Cell { x: 1, z: 0 }, Some(1), 20_000),
            waiting(Cell { x: 1, z: 1 }, Some(1), 40_000),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            to_merge(&horizon, false),
            vec![Cell { x: 0, z: 1 }, Cell { x: 1, z: 0 }],
            "a live frame: the blocks that take over, while their vertices stay within the budget"
        );
        assert_eq!(
            to_merge(&horizon, true),
            vec![
                Cell { x: 0, z: 1 },
                Cell { x: 1, z: 0 },
                Cell { x: 1, z: 1 }
            ],
            "a picture: every block that takes over"
        );
        // The first block goes in however big it is; a block that is made is left alone.
        let mut horizon: BTreeMap<Cell, HlodBuilt> = [
            waiting(Cell { x: 0, z: 0 }, Some(1), 4_000_000),
            waiting(Cell { x: 0, z: 1 }, Some(1), 1_000),
            waiting(Cell { x: 1, z: 1 }, Some(1), 1_000),
        ]
        .into_iter()
        .collect();
        if let Some(made) = horizon.get_mut(&Cell { x: 1, z: 1 }) {
            made.pending = None;
        }
        assert_eq!(to_merge(&horizon, false), vec![Cell { x: 0, z: 0 }]);
        // None before the first frame (no level yet), or with nothing waiting.
        let silent: BTreeMap<Cell, HlodBuilt> = [waiting(Cell { x: 0, z: 0 }, None, 10)]
            .into_iter()
            .collect();
        assert_eq!(to_merge(&silent, true), Vec::<Cell>::new());
    }

    #[test]
    fn a_block_merges_to_its_cells_merged_once_more() {
        // Three cells of five boxes in two colours, all in one block.
        let mut world = World::new("b", 1);
        let colours = [[0.8_f32, 0.2, 0.2], [0.2, 0.2, 0.8]];
        for cell in 0..3 {
            for i in 0..5 {
                world
                    .add_entity(EntityDraft {
                        position: [
                            cell as f64 * 130.0 + i as f64 * 2.0,
                            0.0,
                            (i % 2) as f64 * 10.0,
                        ],
                        components: vec![Component::Shape(Shape {
                            visible: true,
                            kind: ShapeKind::Box,
                            size: [4.0, 3.0, 4.0],
                            color: colours[i % 2],
                            solid: false,
                            ..Shape::default()
                        })],
                        ..EntityDraft::default()
                    })
                    .unwrap();
            }
        }
        let resident = BTreeMap::new();
        let plan = HlodPlan::of(
            &world,
            &resident,
            0,
            &mut plants::Coarsest::default(),
            &mut Vec::new(),
        );
        let block = Cell { x: 0, z: 0 };
        assert_eq!(plan.blocks.len(), 1, "three cells in one block");
        let Some((_, members)) = plan.blocks.get(&block) else {
            panic!(
                "the block is planned: {:?}",
                plan.blocks.keys().collect::<Vec<_>>()
            )
        };
        let mut coarsest = plants::Coarsest::default();
        let (sources, vertices) = placed(members, &world, &resident, &plan.models, &mut coarsest);
        assert_eq!((sources.len(), vertices), (15, 15 * 24));
        let whole = merge(&sources, &resident, &mut coarsest);
        // Its cells in the plan's order, merged one by one and put after each other.
        let mut cells: BTreeMap<[u32; 3], Merged> = BTreeMap::new();
        for (cell, (_, members)) in &plan.cells {
            assert_eq!(cell.block(), block);
            for (color, merged) in
                cell_meshes(members, &world, &resident, &plan.models, &mut coarsest).colours
            {
                let mine = cells.entry(color).or_default();
                let base = u32::try_from(mine.positions.len()).unwrap();
                mine.positions.extend(merged.positions);
                mine.normals.extend(merged.normals);
                mine.uvs.extend(merged.uvs);
                mine.indices
                    .extend(merged.indices.iter().map(|&i| i + base));
            }
        }
        assert_eq!(whole.colours.len(), 2);
        for (color, merged) in &whole.colours {
            let mine = cells.get(color).unwrap();
            assert_eq!(mine.positions, merged.positions, "colour {color:?}");
            assert_eq!(mine.normals, merged.normals, "colour {color:?}");
            assert_eq!(mine.uvs, merged.uvs, "colour {color:?}");
            assert_eq!(mine.indices, merged.indices, "colour {color:?}");
            assert_eq!(mine.bounds(), merged.bounds(), "colour {color:?}");
        }
    }

    // ------------------------------------------------------- the room asked for on open

    /// A GLB with one node per name, each a triangle of its own material (three vertices, which
    /// the reader numbers, so three indices): a model whose room is counted by its nodes.
    fn triangles_glb(names: &[&str]) -> Vec<u8> {
        let mut bin = Vec::new();
        let (mut views, mut accessors, mut materials, mut meshes, mut nodes) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (i, name) in names.iter().enumerate() {
            let offset = bin.len();
            for v in 0..3 {
                for c in 0..3 {
                    bin.extend_from_slice(&(v as f32 + 10.0 * c as f32).to_le_bytes());
                }
            }
            views.push(serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": 36}));
            accessors.push(serde_json::json!({
                "bufferView": i, "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0.0, 10.0, 20.0], "max": [2.0, 12.0, 22.0],
            }));
            materials.push(serde_json::json!({
                "name": format!("m{i}"),
                "pbrMetallicRoughness": {"baseColorFactor": [1.0, 0.0, 0.0, 1.0]},
            }));
            meshes.push(serde_json::json!({"primitives": [{
                "attributes": {"POSITION": i}, "material": i,
            }]}));
            nodes.push(serde_json::json!({"name": name, "mesh": i}));
        }
        let doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": (0..names.len()).collect::<Vec<_>>()}],
            "nodes": nodes,
            "meshes": meshes,
            "materials": materials,
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": views,
            "accessors": accessors,
        });
        gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin))
            .unwrap()
    }

    #[test]
    fn the_room_of_a_model_is_what_its_upload_takes() {
        let crate_bytes = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
        let fence_bytes = include_bytes!("../../../examples/assets-demo/assets/models/fence.glb");
        let crate_model = model::parse(crate_bytes, &|_: &str| None).unwrap();
        let fence = model::parse(fence_bytes, &|_: &str| None).unwrap();
        // A cube: 24 vertices and 12 triangles; the fence: 96 and 48.
        assert_eq!(
            model_room(&crate_model),
            MeshRoom {
                vertices: 24,
                indices: 36
            }
        );
        assert_eq!(
            model_room(&fence),
            MeshRoom {
                vertices: 96,
                indices: 144
            }
        );
        // With nothing left out a variant is the model; with no material to draw with, nothing.
        let keys = model_keys(&fence);
        assert_eq!(keys.len(), 1, "one prim, one material, one set of levels");
        assert_eq!(variant_room(&fence, &keys), model_room(&fence));
        assert_eq!(variant_room(&fence, &BTreeSet::new()), MeshRoom::default());
        // Two nodes of a triangle each, each its own material (the reader numbers the vertices
        // of a triangle without indices, so three of each): one left out halves the room, and a
        // variant draws a prim only under the key the model keeps for it.
        let two = triangles_glb(&["Post", "Rail"]);
        let whole = model::parse(&two, &|_: &str| None).unwrap();
        assert_eq!(
            model_room(&whole),
            MeshRoom {
                vertices: 6,
                indices: 6
            }
        );
        let keys: Vec<(usize, u8)> = model_keys(&whole).into_iter().collect();
        assert_eq!(keys.len(), 2, "{keys:?}");
        let rail = model::parse_hidden(&two, &|_: &str| None, &["Post".to_string()]).unwrap();
        let rail_room = MeshRoom {
            vertices: 3,
            indices: 3,
        };
        assert_eq!(
            variant_room(&rail, &keys.iter().copied().collect()),
            rail_room
        );
        assert_eq!(
            variant_room(&rail, &BTreeSet::from([keys[0]])),
            MeshRoom::default(),
            "the post's key draws no rail"
        );
        assert_eq!(variant_room(&rail, &BTreeSet::from([keys[1]])), rail_room);
    }

    #[test]
    fn the_room_asked_for_is_the_models_still_to_upload_and_their_variants() {
        let fence_bytes = include_bytes!("../../../examples/assets-demo/assets/models/fence.glb");
        let two = triangles_glb(&["Post", "Rail"]);
        let files: BTreeMap<String, Vec<u8>> = [
            ("models/fence.glb".to_string(), fence_bytes.to_vec()),
            ("models/two.glb".to_string(), two.clone()),
        ]
        .into_iter()
        .collect();
        let empty: Vec<String> = Vec::new();
        let wanted: BTreeMap<String, BTreeSet<Vec<String>>> = [
            (
                "models/fence.glb".to_string(),
                BTreeSet::from([empty.clone()]),
            ),
            (
                "models/two.glb".to_string(),
                BTreeSet::from([empty.clone(), vec!["Post".to_string()]]),
            ),
            // Handed over by nobody.
            (
                "models/ghost.glb".to_string(),
                BTreeSet::from([empty.clone()]),
            ),
        ]
        .into_iter()
        .collect();
        let none: BTreeMap<String, Result<ResidentModel, FailedModel>> = BTreeMap::new();
        let fence = model::parse(fence_bytes, &|_: &str| None).unwrap();
        let whole = model::parse(&two, &|_: &str| None).unwrap();
        let rail = model::parse_hidden(&two, &|_: &str| None, &["Post".to_string()]).unwrap();
        let mut expected = MeshRoom::default();
        expected.add(model_room(&fence));
        expected.add(model_room(&whole));
        expected.add(variant_room(&rail, &model_keys(&whole)));
        // The fence as it is, the two-node model as it is and with its post left out; a model
        // that was not handed over takes nothing, as its upload fails.
        assert_eq!(
            missing_room(
                &wanted,
                &none,
                &files,
                &BTreeMap::new(),
                &ModelsAhead::default(),
                &mut VariantsAhead::over(crate::images_ahead::DecodeBudget::shared()),
            ),
            expected
        );
        assert_eq!(
            missing_room(
                &BTreeMap::new(),
                &none,
                &files,
                &BTreeMap::new(),
                &ModelsAhead::default(),
                &mut VariantsAhead::over(crate::images_ahead::DecodeBudget::shared()),
            ),
            MeshRoom::default()
        );
        // A model that could not be uploaded before is not tried again: the fence's room goes.
        let failed: BTreeMap<String, Result<ResidentModel, FailedModel>> = [(
            "models/fence.glb".to_string(),
            Err(FailedModel {
                why: "cut short".to_string(),
                files: Vec::new(),
            }),
        )]
        .into_iter()
        .collect();
        let mut without_fence = MeshRoom::default();
        without_fence.add(model_room(&whole));
        without_fence.add(variant_room(&rail, &model_keys(&whole)));
        assert_eq!(
            missing_room(
                &wanted,
                &failed,
                &files,
                &BTreeMap::new(),
                &ModelsAhead::default(),
                &mut VariantsAhead::over(crate::images_ahead::DecodeBudget::shared()),
            ),
            without_fence
        );
    }

    /// A transmissive material is the renderer's thin glass of its factor, whatever its name:
    /// the base colour the tint, the opacity what is not transmitted (times the coverage of a
    /// blended material). Glass by name keeps its own opacity. An ordinary material takes its
    /// occlusion map's strength and its glow (`design/projects.md`, *What a glTF file may
    /// assume*).
    #[test]
    fn a_transmissive_material_is_thin_glass_of_its_factor() {
        let maps = || MaterialMaps {
            base: None,
            normal: None,
            orm: None,
            occlusion: None,
            emissive: None,
        };
        let mut m = ModelMaterial {
            base_color: [0.6, 0.9, 0.8, 1.0],
            metallic: 1.0,
            roughness: 0.4,
            transmission: 0.8,
            ..Default::default()
        };
        let glass = model_material(&m, maps());
        assert_eq!(glass.surface, vc::Surface::Glass);
        assert_eq!(glass.base_color[..3], [0.6, 0.9, 0.8]);
        assert!(
            (glass.base_color[3] - 0.2).abs() < 1e-6,
            "{}",
            glass.base_color[3]
        );
        assert_eq!((glass.metallic, glass.roughness), (0.0, 0.15));
        assert!(glass.base_color_map.is_none() && glass.emissive == [0.0; 3]);
        // Blended: the coverage multiplies what is not transmitted; a smoother glass stays smooth.
        m.alpha = Alpha::Blend;
        m.base_color[3] = 0.5;
        m.roughness = 0.05;
        let glass = model_material(&m, maps());
        assert!((glass.base_color[3] - 0.1).abs() < 1e-6);
        assert_eq!(glass.roughness, 0.05);
        // Nothing transmitted: an ordinary material with its maps' settings and its glow.
        m.transmission = 0.0;
        m.alpha = Alpha::Opaque;
        m.base_color[3] = 1.0;
        m.occlusion_strength = 0.6;
        m.emissive = [1.0, 0.5, 0.0];
        m.emissive_strength = 2.0;
        let lit = model_material(&m, maps());
        assert_eq!(lit.surface, vc::Surface::Standard);
        assert_eq!(lit.base_color[3], 1.0);
        assert_eq!(lit.occlusion_strength, 0.6);
        assert_eq!(lit.emissive, [1.0, 0.5, 0.0]);
        assert!((lit.emissive_strength / GLTF_EMISSIVE_CD_M2 - 2.0).abs() < 1e-4);
        // Glass by name: its own opacity, and the factor wins over the name.
        m.glass = true;
        assert_eq!(model_material(&m, maps()).base_color[3], 0.12);
        m.transmission = 0.5;
        assert!((model_material(&m, maps()).base_color[3] - 0.5).abs() < 1e-6);
    }
}
