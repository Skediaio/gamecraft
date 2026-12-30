//! The renderer adapter of GameCraft (layer L4): a world in, a picture out.
//!
//! [`WorldRenderer`] turns a [`gamecraft_world::World`] into calls on VisionCraft's wgpu
//! renderer and reads offscreen pictures back:
//!
//! - **Terrain**: the height field as chunks of at most [`mesh::TERRAIN_CHUNK_CELLS`] cells per
//!   side, triangulated exactly as `HeightField::height_at` interpolates, with three plain colour
//!   layers (grass, earth, rock) blended by slope, and an endless ground plane beyond it.
//! - **Shapes**: one unit mesh per kind, one draw item per (kind, colour) with an instance per
//!   entity.
//! - **Plants**: VisionCraft's plant generator at its middle level of detail, one generation per
//!   distinct (species, seed, growth), textured, alpha-cut and moving in the wind.
//! - **Models**: glTF assets of a pack (`model` components), handed over by the host
//!   ([`WorldRenderer::provide_asset`]), read with their PBR materials and PNG or JPEG textures
//!   ([`model`]), uploaded once per asset and drawn as one item with an instance per entity. A
//!   model that cannot be drawn is a small magenta box with a problem line. A model with
//!   **levels of detail** (`_LOD<n>` names or `MSFT_lod` in its file, `gamecraft_project::lod`)
//!   draws its finest level near the camera and coarser ones farther away, and is not drawn
//!   beyond a draw distance; both come from its size unless its file or its component says
//!   ([`WorldRenderer::sync`]). What each model drew, per level, is counted again on the CPU by
//!   the renderer's own rule (`culling`) and comes with every picture
//!   ([`PictureStats::models`]).
//! - **Far levels of detail** ([`hlod`]): the static shapes, models and plants of a cell of
//!   the ground (128 m) merged into one mesh per material, each model and each plant at its
//!   coarsest level, drawn where the cell is farther than its own items and nothing near; a
//!   cell's merged mesh is built again only when its content changes. What they drew is in
//!   every picture's stats ([`PictureStats::hlod`]).
//! - **Roads**: every `road` draped on the terrain's triangles a few centimetres above them
//!   ([`roads`]), one item per terrain chunk and look, rough and lit like the ground under
//!   it; where roads overlap the higher tier lies on top, so no two surfaces are coplanar. A
//!   road's `material` puts images of the pack's assets on it, in tiles, with its `wear` baked
//!   in ([`road_surface`]).
//! - **Cables**: every `cable` as a thin tube hanging in a parabola between its two ends
//!   ([`cables`]), one item per colour with an instance per segment, following the entities its
//!   ends hang on between rebuilds; a cable collides with nothing and no ray hits it.
//! - **Water**: the `water` component as VisionCraft's water surface (`water`): the sea
//!   everywhere or the largest area, with waves from the wind; the other areas are named in
//!   the problems.
//! - **Decals** ([`decals`]): the `decal` component as a flat quad showing an image of the
//!   pack, lit and shadowed like the surface it lies on, one item per image, blend, tint and
//!   opacity with an instance per decal, following its entity. Each quad is lifted off its
//!   surface by what the reversed-Z depth buffer resolves at the distance the camera is from
//!   it, so it never fights the surface at any distance; it is drawn as far as a model of its
//!   size, and takes no part in the far levels of cells.
//! - **Glows** ([`glow`]): the `glow` component as an emissive quad at its entity's pose, a
//!   lit window or a lamp that is no model, one item per colour, strength and sides with an
//!   instance per glow, following its entity, drawn until the far plane and casting no shadow.
//!   A `glow` with an `interior` shows a room behind its pane, drawn with VisionCraft's interior
//!   surface over an atlas the engine makes from the room's seed: one item per colour, strength,
//!   sides, depth and room. A model's `emissive` override glows in every level of detail of its
//!   own item and in the merged mesh of its cell (a part per override beside the asset's own
//!   materials).
//! - **Attachments** ([`gamecraft_world::attachments`]): a model mounted on a named socket of
//!   another model (a sight on a rail, an optic on a riser on the rail) is drawn as its own
//!   item, with its own levels of detail, at the socket's full rotation, and follows its
//!   entity between ticks.
//! - **Characters**: a body (cylinder and head) with a small dark visor at eye height on the
//!   side the character faces.
//! - **Sky and light**: the physical sky, the sun from the environment, clouds, mist, rain, wind
//!   and an exposure that follows the light, so day, dusk and night are all readable, with the
//!   environment's `exposure` in stops on top; a picture may carry an exposure of its own
//!   ([`PictureRequest::exposure`]).
//!
//! - **Combat**: tracers (overlay streaks), downed
//!   characters lying on their side and a first-person crosshair; the caller hands over plain
//!   data ([`Effects`]), never the simulation.
//! - **Poses** ([`pose`]): the maths of a skinned character's pose, pure on the CPU: a
//!   skeleton and its palette, blending, a two-bone solver and the stance pose that fits a
//!   rig to the simulation's posture, and the locomotion graph over a file's clips
//!   ([`locomotion`]): idle, walk, run, crouch, crawl, turns, a jump and a landing, blended
//!   over the direction of travel and crossfaded between states. Nothing is drawn with it
//!   until VisionCraft skins.
//!
//! No VisionCraft type appears in this crate's public API: everything that touches the renderer
//! lives in `renderer.rs` and `water.rs`, everything that touches the plant generator in
//! `plants.rs`. The GPU-free half (meshes, cameras, PNG encoding, the light and wind mappings)
//! is public and tested without a GPU.
//!
//! Conventions: metres, Y up, north is -Z and east is +X; an entity's position is its base.
//! Positions reach the GPU as `f32` relative to the world origin.

// The renderer adapter is outside the deterministic core (layers L0 to L3): its camera, mesh
// and exposure maths is f32 and f64 at the GPU boundary and never reaches a simulation result,
// so the platform's sines and powers are fine here.
#![allow(clippy::disallowed_methods)]

mod attachments;
mod blit;
pub mod cables;
mod camera;
pub mod carry;
pub mod collapse_pose;
mod culling;
mod debug_draw;
pub mod decals;
pub mod downpose;
pub mod drag;
pub mod effects;
pub mod eye_follow;
pub mod foot_ik;
pub mod frame_profile;
pub mod gait;
pub mod getup;
pub mod glow;
pub mod held;
pub mod held_item;
pub mod held_view;
pub mod hlod;
pub mod hold;
pub mod hud;
pub mod image;
pub mod images_ahead;
mod interior;
pub mod inventory;
pub mod keyframes;
mod light;
pub mod loading;
pub mod locomotion;
pub mod map;
mod map_images;
pub mod marks;
pub mod menu;
pub mod mesh;
pub mod model;
pub mod mound;
pub mod mounts;
pub mod obstruct;
pub mod overlay;
pub mod panel;
pub mod particles;
pub mod parts;
mod picture_log;
mod pipeline_share;
mod plants;
pub mod playback;
pub mod plays;
pub mod pose;
pub mod reload;
pub mod reload_clip;
pub(crate) mod renderer;
pub mod reticle;
pub mod rig;
pub mod road_surface;
pub mod roads;
pub mod runoff;
pub mod ruts;
mod scope;
pub mod seated;
mod shadows;
pub mod sheets;
pub mod skinned_lod;
mod sprites;
mod stream_scene;
mod streaming_view;
pub mod swim;
pub mod terrain_surface;
pub mod theme;
pub mod tracks;
mod ui;
pub mod variants_ahead;
mod water;
pub mod wheels;

#[cfg(test)]
mod tests;

use std::fmt;

use gamecraft_world::limits::EXPOSURE_STOPS_MAX;

pub use camera::{Camera, CameraView, FOV_MAX_DEG, FOV_MIN_DEG, NEAR_EYE_M};
pub use effects::{
    Effects, Fire, Launch, OwnTracer, TRACER_CONVERGE_M, Tracer, TracerLook, converge,
};
pub use held::{
    AIM_EYE_FOLLOW, AIM_FOV_SHARE, AIM_TIME_S, Aim, Carried, Held, Sway, bob_m, carried,
    eye_follow, fov_deg, root_frame, view_frame,
};
pub use held_view::{
    HeldViewFrame, NEEDLE_DAMPING, NEEDLE_MAX_STEP_S, NEEDLE_SETTLE_RATE, Needle, Quad, Raise,
    Transform, Values, card_deg_of, face, fov_deg as held_view_fov_deg, quads as held_view_quads,
    readout_text,
};

pub use hold::Down;
pub use image::encode_png;
pub use images_ahead::{
    DecodeBudget, DecodeCount, DecodedAhead, ImageAhead, ImageDecodes, ImagesAhead, LayerAhead,
    LayerRead, Make, SharedBudget, SurfaceAhead, makes_of,
};
pub use light::wind_towards;
pub use map::{
    COMPASS_SCALE, CompassOnSheet, MapCounts, MapFrame, MapView, Protractor, Screen, Tool,
    ZOOM_MAX, ZOOM_STEP, fit_sheet_zoom, fit_zoom, max_zoom, panned, quads as map_quads, resolve,
    sheet_scale, zoomed,
};
pub use obstruct::{Ahead, Obstruct, Obstruction, lift, solid_cast, target};
pub use parts::{
    DrawnPart, HANDOVER_MAX_M, HANDOVER_S, Handover, HeldPart, LOOSE_DRAWN_MAX, LoosePart, Thrown,
    handover,
};
pub use pipeline_share::{PipelineShareStats, adopt_device, pipeline_share_stats};
pub use playback::{
    Clip, Cycle, FLASH_LIFE_S, Fit, Flash, MAX_FLASHES, MAX_PLAYS, Play, Playback, Shot,
    ShotsDrawn, fit, recoil_offset, recoil_share,
};
pub use reload::ReloadPose;
pub use renderer::WorldRenderer;
pub use renderer::{ModelAhead, read_model_ahead, read_model_ahead_with_parts};
pub use variants_ahead::{
    Cuts, Dressed, Files, GearFile, VariantAhead, VariantsAhead, cut_of, dressed_of,
    read_dressed_ahead,
};
/// Most sprites a picture draws; what is over it is left out and said at the sync.
pub const MAX_SPRITES: usize = visioncraft_render::MAX_SPRITES;
/// Streaming cells near the viewer (`docs/design/streaming.md`): the rule and its settings
/// live beside the cells they name, in `gamecraft-project` (its constants too:
/// `gamecraft_project::DEFAULT_RADIUS_M` is the streamer's default radius; this crate's is
/// the sun shadows').
pub use gamecraft_project::streaming::{Streamer, StreamingReport, StreamingSettings};
pub use mounts::MountPose;
/// The version of the plant generator: what is kept of a plant is of use to this one only.
pub use plants::GENERATOR_VERSION as PLANT_GENERATOR;
pub use renderer::far_cache::{FarCacheStats, FarLevelFiles};
#[cfg(not(target_arch = "wasm32"))]
pub use renderer::headless_gpu;
pub use renderer::pipelines::PipelineJob;
pub use renderer::plant_files::{PlantCacheStats, PlantTextureStats};
pub use renderer::prepare::{PrepareStage, Preparing};
pub use reticle::{Dot, dot, drawn_radius_px, radius_px};
pub use shadows::{DEFAULT_PCSS_MAX_RADIUS_M, DEFAULT_RADIUS_M, ShadowFilter, ShadowFilterKind};
pub use theme::Theme;
pub use wheels::WheelPose;

/// Smallest picture side, pixels.
pub const PICTURE_MIN_SIDE: u32 = 16;
/// Widest picture, pixels.
pub const PICTURE_MAX_WIDTH: u32 = 3840;
/// Tallest picture, pixels.
pub const PICTURE_MAX_HEIGHT: u32 = 2160;

/// The effects of live frames ([`WorldRenderer::set_quality`]): the renderer's presets of
/// shadows, ambient occlusion, anti-aliasing and render scale. Ambient occlusion follows the
/// quality: none at [`Quality::Low`], 8 taps at half the resolution at [`Quality::Medium`] and
/// 16 with contact shadows at [`Quality::High`], unless the world's
/// [`gamecraft_world::Environment::ambient_occlusion`] says otherwise. Pictures are always drawn
/// at the highest, with a shadow filter of their own when the request names one
/// ([`PictureRequest::shadow_filter`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// For slow or integrated GPUs: fewer effects, no ambient occlusion, a lower render scale,
    /// 4-tap sun shadows.
    Low,
    /// The default: ambient occlusion, bloom, three quarters of the size upscaled, 4-tap sun
    /// shadows.
    #[default]
    Medium,
    /// Full size, 4x MSAA, contact shadows and a 16-tap sun shadow over 3 cm.
    High,
}

impl Quality {
    /// Every quality, lowest first.
    pub const ALL: [Quality; 3] = [Quality::Low, Quality::Medium, Quality::High];

    /// Its name: `low`, `medium` or `high`.
    pub fn name(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::Medium => "medium",
            Quality::High => "high",
        }
    }

    /// The quality of a name; the error names the value and the choices.
    pub fn parse(name: &str) -> Result<Quality, String> {
        Quality::ALL
            .into_iter()
            .find(|q| q.name() == name)
            .ok_or_else(|| format!("quality `{name}` is not known; use one of low, medium, high"))
    }
}

impl Quality {
    /// The share of the window's size the live frames of it are drawn at, before they are
    /// stretched to the window.
    pub fn render_scale(self) -> f64 {
        f64::from(renderer::live_quality(self, None, None).render_scale)
    }

    /// Which level of shadows of its own it draws ([`LiveTuning::shadows`]): the medium one
    /// has the low one's maps.
    pub fn shadow_level(self) -> Quality {
        match self {
            Quality::Low | Quality::Medium => Quality::Low,
            Quality::High => Quality::High,
        }
    }
}

/// What a player lays over the [`Quality`] of the live frames
/// ([`WorldRenderer::set_live_tuning`]); the default changes nothing. Pictures are drawn
/// without it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveTuning {
    /// The share of the window's size the frames are drawn at, 0.5 to 1; `None`: the
    /// quality's.
    pub render_scale: Option<f64>,
    /// The sun's shadow maps: two of 1024 pixels at low, three of 2048 at medium, four of 2048
    /// with a soft filter at high; `None`: the quality's.
    pub shadows: Option<Quality>,
    /// How many times as far everything is drawn, and drawn in detail, 0.5 to 2.
    pub draw_distance: f64,
}

impl Default for LiveTuning {
    fn default() -> LiveTuning {
        LiveTuning {
            render_scale: None,
            shadows: None,
            draw_distance: 1.0,
        }
    }
}

/// What to draw: the size, the camera, the animation clock, the sun's shadow filter and an
/// exposure of the picture's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureRequest {
    /// Width in pixels, 16 to 3840.
    pub width: u32,
    /// Height in pixels, 16 to 2160.
    pub height: u32,
    /// Where the picture is taken from.
    pub camera: Camera,
    /// Animation clock in seconds (the wind's sway); any finite value.
    pub time_s: f64,
    /// How the sun's shadows are filtered, over the highest quality's 9 taps; `None` as the
    /// preset does. A picture with a filter of its own is a photo of one sample through a
    /// pinhole, so its plants keep their finest levels twice as far.
    pub shadow_filter: Option<ShadowFilter>,
    /// This picture's exposure compensation in stops on top of the automatic exposure (+1 one
    /// stop brighter, -1 one stop darker), -8 to 8, in place of the world's
    /// ([`gamecraft_world::Environment::exposure`]); `None`, the world's, as the window shows it.
    pub exposure: Option<f64>,
}

impl PictureRequest {
    /// Checks the size, the clock and the camera; the error names the field, the value and
    /// what is allowed.
    pub fn validate(&self) -> Result<(), RenderError> {
        self.validate_options()?;
        self.camera.validate()
    }

    pub(crate) fn validate_options(&self) -> Result<(), RenderError> {
        for (name, value, max) in [
            ("width", self.width, PICTURE_MAX_WIDTH),
            ("height", self.height, PICTURE_MAX_HEIGHT),
        ] {
            if !(PICTURE_MIN_SIDE..=max).contains(&value) {
                return Err(RenderError::BadRequest(format!(
                    "request.{name} {value} is outside {PICTURE_MIN_SIDE} to {max} pixels; \
                     use a value in that range"
                )));
            }
        }
        if !self.time_s.is_finite() {
            return Err(RenderError::BadRequest(format!(
                "request.time_s {} is not a finite number of seconds; use for example 0",
                self.time_s
            )));
        }
        if let Some(stops) = self.exposure
            && !(-EXPOSURE_STOPS_MAX..=EXPOSURE_STOPS_MAX).contains(&stops)
        {
            return Err(RenderError::BadRequest(format!(
                "request.exposure {stops} is outside -{EXPOSURE_STOPS_MAX} to {EXPOSURE_STOPS_MAX} \
                 stops; use for example -1"
            )));
        }
        Ok(())
    }
}

/// A rendered picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// sRGB-encoded RGBA8, rows top to bottom, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// What the frame cost.
    pub stats: PictureStats,
    /// The problems of the last `sync` (an unknown plant species, ...), as sentences.
    pub problems: Vec<String>,
}

/// Counts of the frame a picture was drawn with, over all passes (shadows included).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PictureStats {
    /// Triangles submitted.
    pub triangles: u64,
    /// Draw calls.
    pub draws: u64,
    /// Instances drawn in the camera's view.
    pub instances: u64,
    /// Triangles submitted in the view pass alone (not the shadows, the reflection or the
    /// post-processing).
    pub forward_triangles: u64,
    /// What each model drew in the view: one row per model item (an asset as entities with
    /// the same distances and scale show it), in order of asset path, then of the first
    /// entity that shows it. Empty without models.
    pub models: Vec<ModelStats>,
    /// How far the view's field keeps a model's detail, as a multiple of the distances of
    /// [`ModelStats::until_m`], which are metres of the reference view of 60 degrees: a level
    /// that ends at `until_m` ends in this picture at `until_m * detail_scale` metres from the
    /// eye. 1 at 60 degrees, about 4.7 at 14 and 13 at 5.
    pub detail_scale: f32,
    /// What the far levels of cells drew.
    pub hlod: HlodStats,
    /// The water surfaces that were in view and how each was reflected ([`WaterStats`]), the
    /// sea first when it shows; empty without water in view.
    pub water: Vec<WaterStats>,
    /// How many water areas the world holds, in view or not.
    pub water_areas: usize,
    /// What the last build kept of the world for a streamer's sake and left out
    /// ([`WorldRenderer::set_streaming`]); nothing kept back while streaming is off.
    pub streaming: StreamingStats,
}

/// What a build kept of the world for the streamer's sake and left out
/// (`docs/design/streaming.md`): the entities of the resident cells (plants are entities)
/// and the terrain chunks a resident cell touches. All zero, and `on` false, while streaming
/// is off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamingStats {
    /// Whether cells are streamed.
    pub on: bool,
    /// Entities the build kept: those that stand in a resident cell, drawn or not.
    pub entities: usize,
    /// Entities left out: their cells are not resident (a cable's, or one of its ends').
    pub entities_left_out: usize,
    /// Terrain chunks uploaded.
    pub chunks: usize,
    /// Terrain chunks left out: no resident cell touches them.
    pub chunks_left_out: usize,
}

/// A water surface of a picture or a frame and how it was reflected.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterStats {
    /// The entity with the `water` component.
    pub entity: gamecraft_world::EntityId,
    /// Its name.
    pub name: String,
    /// The height of the surface, metres.
    pub level_m: f64,
    /// How it was reflected: `planar` (a mirrored pass about its plane; the best
    /// `Quality::water_planes` surfaces of the view get one), `screen_space` (the opaque scene
    /// of the frame) or `environment` (the sky's cube); the sea without a pass takes the sky.
    pub tier: String,
}

/// What the far levels of detail ([`hlod`]) drew in the view of a picture: the cells with a
/// merged mesh, and how many of them drew (their box farther than the cell's take-over
/// distance, within the view) with the triangles they submitted in the view pass, and among
/// them the plants the merged meshes hold (at their farthest level) with their triangles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HlodStats {
    /// Cells with a merged mesh in the scene.
    pub cells: usize,
    /// Cells whose merged mesh drew.
    pub drawn: usize,
    /// Triangles the merged meshes submitted in the view pass.
    pub triangles: u64,
    /// Plants in the merged meshes that drew.
    pub plants: usize,
    /// Triangles of the plants among `triangles`.
    pub plant_triangles: u64,
}

/// What one model (an asset as entities with the same distances and scale show it) drew in
/// the view of a frame, counted by the renderer's settled rule on the CPU (`culling`) at the
/// quality's share of the distances, as the view's field scales them (a lens keeps a model's
/// detail as far as it magnifies; `decisions.md`, 2026-12-06): exact for a picture, which
/// starts settled. A live frame may differ where a cell lies within about a metre of a
/// threshold, which the renderer keeps at the level of the frame before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelStats {
    /// The asset, by its path inside a pack's `assets/` folder.
    pub asset: String,
    /// Instances in the scene.
    pub instances: usize,
    /// Instances drawn in the view: after the levels and the culling.
    pub drawn: usize,
    /// Instances not drawn: outside the view or beyond the draw distance.
    pub culled: usize,
    /// Per level that draws, finest first: the instances drawn at it and the triangles they
    /// submit in the view pass.
    pub levels: Vec<LevelCount>,
    /// Where each level ends, metres from the camera; the last is the draw distance, infinite
    /// for a model that is never culled (a character the camera follows). Where a far level of
    /// the cell takes over ([`hlod`]), the last end is where it does, measured to the box of what
    /// the cell holds and not to the model: [`ModelStats::own_until_m`] has the model's own.
    pub until_m: Vec<f64>,
    /// Where each level ends by the component, the file and the rule alone, metres: the
    /// distances without the far level's take-over (the same as `until_m` for a character, or
    /// where no cell has a merged mesh).
    pub own_until_m: Vec<f64>,
    /// Triangles the instances drawn leave out because a layer worn over the model covers
    /// their body region (`design/characters.md`, *Layers hide what they cover*): the
    /// triangles their meshes would submit if the garment under were drawn whole. Zero for a
    /// model nothing is worn over, and always was before 2026-12-08.
    pub covered_triangles: u64,
}

/// Counts of the last live frame ([`WorldRenderer::draw`]); a picture leaves them as they
/// were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Instances drawn in the camera's view: after the levels and the culling.
    pub instances: u64,
    /// Triangles the view pass submitted (not the shadows, the reflection or the
    /// post-processing).
    pub forward_triangles: u64,
    /// Triangles submitted in every pass (the shadows, the depth, the reflection, the view,
    /// the post-processing): what the GPU was asked to shade, beyond the view's.
    pub triangles: u64,
}

/// What a sync of the world builds: nothing, the chunks of the moved ground a change
/// touched, or the scene whole ([`WorldRenderer::foretell`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// Nothing: what is drawn did not change.
    Nothing,
    /// The chunks of the moved ground the change touched, where they stand.
    Ground,
    /// The scene whole.
    Scene,
}

impl Build {
    /// Its name, as a measurement prints it.
    pub fn name(self) -> &'static str {
        match self {
            Build::Nothing => "nothing",
            Build::Ground => "ground",
            Build::Scene => "scene",
        }
    }
}

/// What the last sync and the last live frame took, in milliseconds
/// ([`WorldRenderer::last_timings`]): for a window that says where the time of its frames
/// goes, and for measurements. Zeros before any.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimings {
    /// The last sync ([`WorldRenderer::sync`]): the scene looked over against the world.
    pub sync_ms: f64,
    /// The part of it that built: the scene whole, or the chunks and items a change of the
    /// moved ground touched. 0 when nothing was built.
    pub build_ms: f64,
    /// The part of a whole build that drew the plants ([`WorldRenderer::plants_generated`]):
    /// the plants generated and their meshes uploaded. 0 in a frame that built nothing.
    pub plants_ms: f64,
    /// The last live frame's scene posed for the view ([`WorldRenderer::draw_view`] before
    /// it draws): the camera and the shadows' cascades, the characters' skins and poses, the
    /// far cells, the held item.
    pub pose_ms: f64,
    /// The same frame's commands recorded: the renderer's passes, the picture copied to the
    /// target, the sprites over it. The GPU's own time is not in it.
    pub encode_ms: f64,
}

/// Where the time of [`FrameTimings::pose_ms`] went in the last live frame, in milliseconds
/// ([`WorldRenderer::last_pose_timings`]): for a measurement that says what posing a frame
/// costs. Zeros before any. The parts are in the order the frame runs them in and add up to
/// a little less than the pose's own time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PoseTimings {
    /// The cells round the eye streamed in, a frame's budget of them.
    pub stream_ms: f64,
    /// The camera, the clock and the shadows' cascades.
    pub aim_ms: f64,
    /// What the frame before posed put back at rest, and the characters the bodies have drawn
    /// elsewhere than the sync placed them, if any ([`WorldRenderer::fallen_placed`]).
    pub restore_ms: f64,
    /// The held item and the tracers.
    pub held_ms: f64,
    /// The characters' skins: their clips sampled and their palettes written.
    pub skin_ms: f64,
    /// The models' own clips and what is held, out or loose.
    pub clips_ms: f64,
    /// The wheels and the mounts of the vehicles.
    pub wheels_ms: f64,
    /// The far levels of the cells and the blocks placed for the view.
    pub far_ms: f64,
    /// The rest: the muzzle flashes, the reticle, the stars, the exposure.
    pub other_ms: f64,
}

impl PoseTimings {
    /// The parts as a JSON object, for a measurement.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "stream": self.stream_ms,
            "aim": self.aim_ms,
            "restore": self.restore_ms,
            "held": self.held_ms,
            "skin": self.skin_ms,
            "clips": self.clips_ms,
            "wheels": self.wheels_ms,
            "far": self.far_ms,
            "other": self.other_ms,
        })
    }
}

/// Where the time of the last whole build of the scene went, in milliseconds
/// ([`WorldRenderer::last_build_timings`]): for a measurement that says what a build costs.
/// Zeros before any. The parts are in the order the build runs in and add up to a little
/// less than the build's own time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BuildTimings {
    /// The models of the world that were not resident, read and uploaded.
    pub models_ms: f64,
    /// The plan of the far levels (the plants' farthest levels are made before it and
    /// counted with the plants), and the decals' and the sheets' images.
    pub plan_ms: f64,
    /// The build before freed, the terrain's layers and the ground's field built where the
    /// host gives none.
    pub prepare_ms: f64,
    /// The roads and the terrain's chunks.
    pub ground_ms: f64,
    /// What stands in its own place: shapes, cables, prisms, wheels, models, ponds and
    /// characters.
    pub entities_ms: f64,
    /// The plants: made ahead of the plan, both levels (read from the host's files or
    /// generated: [`WorldRenderer::plant_cache_stats`]), and the middle one uploaded.
    pub plants_ms: f64,
    /// Decals, glows and sheets, then the far levels of the cells and of the blocks.
    pub far_ms: f64,
    /// The rest: the materials that go, the wheel nodes, the ruts and the runoff, the
    /// environment.
    pub other_ms: f64,
}

impl BuildTimings {
    /// The parts as a JSON object, for a measurement.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "models": self.models_ms,
            "plan": self.plan_ms,
            "prepare": self.prepare_ms,
            "ground": self.ground_ms,
            "entities": self.entities_ms,
            "plants": self.plants_ms,
            "far": self.far_ms,
            "other": self.other_ms,
        })
    }
}

/// What one level of detail of a model drew.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LevelCount {
    /// The level of the model's file (its number in `asset.list`'s `lods`); a level without
    /// geometry is left out, so the numbers may skip one.
    pub level: usize,
    /// Instances drawn at this level.
    pub instances: usize,
    /// Triangles they submit in the view pass.
    pub triangles: u64,
}

/// Why a picture could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// No GPU adapter or device could be had; the text says why.
    NoGpu(String),
    /// The request is out of range; the text names the field, the value and what is allowed.
    BadRequest(String),
    /// The GPU failed to draw or read back the picture; the text says how.
    Failed(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::NoGpu(why) => write!(
                f,
                "No GPU is available for pictures ({why}). Install a GPU driver or a software \
                 Vulkan adapter such as lavapipe (mesa-vulkan-drivers)."
            ),
            RenderError::BadRequest(why) => write!(f, "Bad picture request: {why}."),
            RenderError::Failed(why) => write!(f, "The picture could not be drawn: {why}."),
        }
    }
}

impl std::error::Error for RenderError {}
