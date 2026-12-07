//! Sheets and sprites: the pictures of a 2D game as data (`docs/design/sprites.md`). A
//! **sheet** is an image asset of a pack cut into frames, the frames of a flip-book or the
//! tiles of an atlas; the world's `sheets` table holds them by name. A **sprite** is the
//! `sprite` component: one frame of a sheet (or a flip-book of them) on a quad at its entity's
//! position. A **tile map** is the `tilemap` component ([`crate::TileMap`]): a grid of cells,
//! each showing a frame.
//!
//! **Conventions** (an image's, as an underlay's and a decal's): a sheet's pixel (0, 0) is its
//! top-left corner, x runs right and y runs down. The frames run in rows from the top-left: a
//! sheet cut into `grid` `[columns, rows]` has `columns * rows` frames, frame 0 at the
//! top-left, the last at the bottom-right.
//!
//! **A sprite is decoration.** It takes no part in the simulation: nothing collides with it, no
//! ray, line of sight or projectile hits it, and nothing stands on it, so a world simulates the
//! same with sprites as without (the state hash is the hash of the world's text, so a sprite
//! moves it as a decal does; a world without sprites keeps its hash). It follows its entity as
//! a shape does, every frame. Its sheet's image is an asset of the pack with its licence record
//! (`gamecraft-project`).
//!
//! How it is drawn (unlit, in its own colours, over the tone-mapped scene, sorted back to front
//! and depth-tested against it, by VisionCraft's sprites) is the renderer's, in
//! `gamecraft-render`.

use crate::decal::TEXTURE_STORE_DIR;
use crate::error::{Ctx, Field};
use crate::limits::{
    MAX_SHEET_NAME_CHARS, SHEET_FRAMES_MAX, SHEET_GRID_MAX, SPRITE_FPS_MAX, SPRITE_SIZE_MAX_M,
    SPRITE_SIZE_MIN_M,
};
use crate::scale::Scale;
use crate::{MAX_ASSET_PATH_CHARS, WorldError, is_image_path, is_material_name};
use serde::{Deserialize, Serialize};

fn white() -> [f32; 3] {
    [1.0; 3]
}

fn half() -> [f64; 2] {
    [0.5, 0.5]
}

fn one() -> f64 {
    1.0
}

// Bit equality for what is left out when it is the default: every other value, -0 included, is
// written and reads back the same.
fn same_bits<const N: usize>(a: &[f64; N], b: &[f64; N]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn same_bits32(v: &[f32; 3]) -> bool {
    [1.0f32; 3]
        .iter()
        .zip(v)
        .all(|(x, y)| x.to_bits() == y.to_bits())
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero(v: &f64) -> bool {
    v.to_bits() == 0f64.to_bits()
}

fn is_half(v: &[f64; 2]) -> bool {
    same_bits(v, &[0.5, 0.5])
}

fn is_white(v: &[f32; 3]) -> bool {
    same_bits32(v)
}

fn is_one(v: &f64) -> bool {
    v.to_bits() == 1f64.to_bits()
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// A sheet: one image of a pack, cut into equal frames in rows from the top-left. Named in
/// the world's `sheets` table; a `sprite` or a `tilemap` names it by that name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    /// The image's path inside the pack's `assets/` folder, ending in `.png`, `.jpg` or
    /// `.jpeg` (`sprites/town.png`): an asset of its own with its licence record, not one of
    /// the pack's texture store (`textures/`), which holds the images models share.
    pub image: String,
    /// The frames the image is cut into, `[columns, rows]`, 1 to [`SHEET_GRID_MAX`] each and
    /// at most [`SHEET_FRAMES_MAX`] together; a frame is `width / columns` by
    /// `height / rows` pixels. Default `[1, 1]`, one frame; written only when it is not that.
    #[serde(default = "one_frame", skip_serializing_if = "is_one_frame")]
    pub grid: [u32; 2],
}

fn one_frame() -> [u32; 2] {
    [1, 1]
}

fn is_one_frame(v: &[u32; 2]) -> bool {
    *v == [1, 1]
}

impl Sheet {
    /// A sheet showing `image` (a path inside a pack's `assets/` folder), cut into `grid`
    /// `[columns, rows]` frames.
    pub fn new(image: impl Into<String>, grid: [u32; 2]) -> Sheet {
        Sheet {
            image: image.into(),
            grid,
        }
    }

    /// How many frames the sheet holds: its columns times its rows.
    pub fn frames(&self) -> u32 {
        self.grid[0].saturating_mul(self.grid[1])
    }

    /// The frame of a flip-book `clock` seconds after it started at `frame`, stepping at `fps`
    /// frames a second and looping over the sheet's frames: a flip-book with no rate shows
    /// `frame`. A clock that is not a number or lies before the start shows `frame` too.
    pub fn frame_at(&self, frame: u32, fps: f64, clock: f64) -> u32 {
        let frames = self.frames();
        if !(fps.is_finite() && fps > 0.0) || frames <= 1 || !clock.is_finite() || clock <= 0.0 {
            return frame;
        }
        // The steps taken, as a whole number that fits: a clock far away would not.
        let steps = (clock * fps).floor();
        if !(steps.is_finite()) || steps < 0.0 || steps > 4.0e9 {
            return frame;
        }
        frame.wrapping_add(steps as u32) % frames
    }

    /// The region of `frame` in the image, `[u0, v0, u1, v1]` from 0 to 1 over the sheet (the
    /// origin top-left, v down): the frames run in rows from the top-left. A frame past the
    /// last is the last.
    pub fn frame_rect(&self, frame: u32) -> [f64; 4] {
        let columns = f64::from(self.grid[0].max(1));
        let rows = f64::from(self.grid[1].max(1));
        let last = self.frames().saturating_sub(1);
        let frame = frame.min(last);
        let (c, r) = (frame % self.grid[0].max(1), frame / self.grid[0].max(1));
        [
            f64::from(c) / columns,
            f64::from(r) / rows,
            f64::from(c + 1) / columns,
            f64::from(r + 1) / rows,
        ]
    }

    /// Checks the image path and the grid; `at` names the sheet in errors (`sheets.town`).
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        let shown: String = self.image.chars().take(MAX_ASSET_PATH_CHARS + 8).collect();
        if is_image_path(&self.image) && self.image.starts_with(&format!("{TEXTURE_STORE_DIR}/")) {
            return Err(ctx.invalid(
                format!("{at}.image"),
                format!("{shown:?}"),
                format!(
                    "it lies in the pack's texture store ({TEXTURE_STORE_DIR}/), which holds the \
                     images models share; give a sheet an image of its own elsewhere, such as \
                     \"sprites/town.png\""
                ),
            ));
        }
        if !is_image_path(&self.image) {
            return Err(ctx.invalid(
                format!("{at}.image"),
                format!("{shown:?}"),
                format!(
                    "it must be a path inside the pack's assets/ folder ending in .png, .jpg or \
                     .jpeg, 1 to {} ASCII letters, digits, `-`, `_`, `.` and `/`, without `..`, \
                     such as \"sprites/town.png\"",
                    MAX_ASSET_PATH_CHARS
                ),
            ));
        }
        let [columns, rows] = self.grid;
        for (axis, &v) in self.grid.iter().enumerate() {
            if v == 0 || v > SHEET_GRID_MAX {
                return Err(ctx.invalid(
                    || format!("{at}.grid[{axis}]"),
                    v,
                    format!("it must be a whole number from 1 to {SHEET_GRID_MAX}"),
                ));
            }
        }
        let frames = columns.saturating_mul(rows);
        if frames > SHEET_FRAMES_MAX {
            return Err(ctx.invalid(
                format!("{at}.grid"),
                format!("[{columns}, {rows}]"),
                format!(
                    "a sheet holds at most {SHEET_FRAMES_MAX} frames together ({columns} x {rows} \
                     is {frames})"
                ),
            ));
        }
        Ok(())
    }
}

/// Whether `name` can name a sheet: 1 to [`MAX_SHEET_NAME_CHARS`] ASCII letters, digits, `-`
/// and `_` (the rule of a material's name), so the same name serves in a file and in a command.
pub fn is_sheet_name(name: &str) -> bool {
    is_material_name(name) && name.len() <= MAX_SHEET_NAME_CHARS
}

/// How a sprite stands in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpriteFacing {
    /// Fixed in the world: in its entity's own x-y plane, turned as the entity is (yaw, pitch
    /// and roll), showing its front to the entity's front (-Z). Whoever the entity faces sees
    /// it the right way round; from behind it is mirrored.
    #[default]
    World,
    /// Upright, turned about world up to face the eye (a tree card): the entity's yaw, pitch
    /// and roll are not taken, its position and scale are.
    Cylindrical,
    /// In the plane of the screen, whatever the camera's roll.
    Camera,
}

impl SpriteFacing {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            SpriteFacing::World => "world",
            SpriteFacing::Cylindrical => "cylindrical",
            SpriteFacing::Camera => "camera",
        }
    }
}

/// How a picture's transparent texels meet the scene.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SpriteAlpha {
    /// Alpha-blended over what is behind it, in a back-to-front order: soft edges, shadows,
    /// glass. Default.
    #[default]
    Blend,
    /// Cut out below half alpha and drawn whole above it: a hard-edged shape (pixel art, a
    /// leaf), drawn as it is wherever it passes.
    Cutout,
}

impl SpriteAlpha {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            SpriteAlpha::Blend => "blend",
            SpriteAlpha::Cutout => "cutout",
        }
    }
}

/// How a sheet is sampled.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SpriteFilter {
    /// Smooth, with the image's own mip chain: art that is not pixel art, seen at any size.
    /// Default.
    #[default]
    Linear,
    /// The nearest texel: pixel art, crisp when it is magnified.
    Nearest,
}

impl SpriteFilter {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            SpriteFilter::Linear => "linear",
            SpriteFilter::Nearest => "nearest",
        }
    }
}

/// A picture in the world: one frame of a sheet (or a flip-book of them) on a quad `size_m`
/// metres wide and high, before the entity's scale, its `pivot` at the entity's position. It
/// stands as `facing` says, follows its entity every frame and collides with nothing: no ray,
/// line of sight or projectile hits it, and nothing stands on it. `sheet` names a sheet of the
/// world's `sheets`; `frame` is one of its frames, or the first of a flip-book at `fps` frames
/// a second, looping (played on the clock of the picture, so a window and an offscreen picture
/// at the same time show the same frame). `tint` and `opacity` are multiplied into the frame,
/// `alpha` says how its transparent texels are drawn and `filter` how the sheet is sampled;
/// `flip_x` and `flip_y` mirror it about its pivot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sprite {
    /// The sheet's name in the world's `sheets`: 1 to [`MAX_SHEET_NAME_CHARS`] ASCII letters,
    /// digits, `-` and `_`.
    pub sheet: String,
    /// The quad's width and height in metres, 0.01 to 1000 each, before the entity's scale
    /// (its x scale stretches the width, its y scale the height).
    pub size_m: [f64; 2],
    /// The frame shown, 0 to one below the sheet's frame count. Default 0; written only when it
    /// is not 0.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub frame: u32,
    /// A flip-book: frames a second, above 0 and at most 120, from `frame`, looping over the
    /// sheet's frames, on the clock of the picture. Default 0, a still picture; written only
    /// when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fps: f64,
    /// The frame's point that stands at the entity's position, `[u, v]` from 0 to 1 from the
    /// frame's top-left: `[0.5, 0.5]` its centre, `[0.5, 1]` its bottom (feet on the ground),
    /// `[0, 0]` its top-left (a tile map's corner). Default `[0.5, 0.5]`; written only when it
    /// is not that.
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub pivot: [f64; 2],
    /// How it stands in the world ([`SpriteFacing`]). Default `world`; written only when it is
    /// not that.
    #[serde(default, skip_serializing_if = "is_world")]
    pub facing: SpriteFacing,
    /// Linear RGB the frame is multiplied with, each channel 0 to 1. Default white; written only
    /// when it is not that.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub tint: [f32; 3],
    /// How opaque the sprite is, 0 to 1, on top of the frame's own alpha. Default 1; written
    /// only when it is not 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    /// `blend` (soft edges, sorted) or `cutout` (a hard edge at half alpha). Default `blend`;
    /// written only when it is not that.
    #[serde(default, skip_serializing_if = "is_blend")]
    pub alpha: SpriteAlpha,
    /// `linear` (smooth) or `nearest` (pixel art). Default `linear`; written only when it is
    /// not that.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub filter: SpriteFilter,
    /// The frame mirrored left to right about its pivot. Default false; written only when true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_x: bool,
    /// The frame mirrored top to bottom about its pivot. Default false; written only when true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_y: bool,
    /// Whether the sprite is drawn. Default true; written only when it is false.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub visible: bool,
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_world(v: &SpriteFacing) -> bool {
    *v == SpriteFacing::World
}

fn is_blend(v: &SpriteAlpha) -> bool {
    *v == SpriteAlpha::Blend
}

fn is_linear(v: &SpriteFilter) -> bool {
    *v == SpriteFilter::Linear
}

impl Sprite {
    /// A sprite of `size_m` `[w, h]` metres showing `frame` of the sheet `sheet`, centred on
    /// its entity's position, in the entity's own plane, unfiltered, opaque and blended.
    pub fn new(sheet: impl Into<String>, frame: u32, size_m: [f64; 2]) -> Sprite {
        Sprite {
            sheet: sheet.into(),
            size_m,
            frame,
            fps: 0.0,
            pivot: half(),
            facing: SpriteFacing::World,
            tint: white(),
            opacity: 1.0,
            alpha: SpriteAlpha::Blend,
            filter: SpriteFilter::Linear,
            flip_x: false,
            flip_y: false,
            visible: true,
        }
    }

    /// The same sprite standing on its entity's position (its pivot at the bottom centre of
    /// the frame).
    pub fn standing(mut self) -> Sprite {
        self.pivot = [0.5, 1.0];
        self
    }

    /// The same sprite as a flip-book at `fps` frames a second from its frame, looping.
    pub fn flip_book(mut self, fps: f64) -> Sprite {
        self.fps = fps;
        self
    }

    /// The same sprite with its pivot at `pivot` (0 to 1 from the frame's top-left).
    pub fn at(mut self, pivot: [f64; 2]) -> Sprite {
        self.pivot = pivot;
        self
    }

    /// The same sprite facing `facing`.
    pub fn facing(mut self, facing: SpriteFacing) -> Sprite {
        self.facing = facing;
        self
    }

    /// The frame shown at `clock` seconds into the picture: the flip-book's, or the sprite's
    /// own when it is still ([`Sheet::frame_at`]). A sheet that is not this sprite's gives
    /// its own frame count, which is the caller's to know.
    pub fn frame_at(&self, sheet: &Sheet, clock: f64) -> u32 {
        sheet.frame_at(self.frame, self.fps, clock)
    }

    /// The quad's width and height in metres for an entity of `scale`: the size stretched
    /// along the entity's own x and y.
    pub fn size_for(&self, scale: Scale) -> [f64; 2] {
        [self.size_m[0] * scale.x, self.size_m[1] * scale.y]
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !is_sheet_name(&self.sheet) {
            return Err(ctx.invalid(
                "sprite.sheet",
                format!(
                    "{:?}",
                    self.sheet
                        .chars()
                        .take(MAX_SHEET_NAME_CHARS + 8)
                        .collect::<String>()
                ),
                format!(
                    "it must name a sheet of the world's `sheets`: 1 to {MAX_SHEET_NAME_CHARS} \
                     ASCII letters, digits, `-` and `_`, such as \"town\" (sheet.add)"
                ),
            ));
        }
        for (axis, &v) in self.size_m.iter().enumerate() {
            ctx.range(
                || format!("sprite.size_m[{axis}]"),
                v,
                SPRITE_SIZE_MIN_M,
                SPRITE_SIZE_MAX_M,
                " metres",
            )?;
        }
        for (axis, &v) in self.pivot.iter().enumerate() {
            ctx.range(
                || format!("sprite.pivot[{axis}]"),
                v,
                0.0,
                1.0,
                " (0 to 1 from the frame's top-left corner)",
            )?;
        }
        ctx.range(
            "sprite.fps",
            self.fps,
            0.0,
            SPRITE_FPS_MAX,
            " (frames a second)",
        )?;
        for (channel, &c) in self.tint.iter().enumerate() {
            ctx.range(
                || format!("sprite.tint[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        ctx.range("sprite.opacity", self.opacity, 0.0, 1.0, "")?;
        Ok(())
    }
}

/// The error for a component that names a sheet the world does not have: the field, the name
/// and the sheets there are (at most 10), with the nearest by its letters.
pub(crate) fn unknown_sheet(
    ctx: Ctx,
    field: &str,
    name: &str,
    known: impl IntoIterator<Item = String>,
) -> WorldError {
    let known: Vec<String> = known.into_iter().take(10).collect();
    let expected = if known.is_empty() {
        "no sheet has that name; the world's `sheets` is empty (add one with sheet.add)".to_string()
    } else {
        let names: Vec<&str> = known.iter().map(String::as_str).collect();
        match crate::statemachine::nearest(name, &names) {
            Some(near) => format!(
                "no sheet has that name; did you mean \"{near}\"? The sheets are: {}",
                known.join(", ")
            ),
            None => format!(
                "no sheet has that name; the sheets are: {}",
                known.join(", ")
            ),
        }
    };
    ctx.invalid(field, format!("{name:?}"), expected)
}

/// The error for a frame or a tile past the last frame of a sheet: the field, the value and
/// the frames the sheet has.
pub(crate) fn frame_out_of_range(
    ctx: Ctx,
    field: impl Field,
    value: u32,
    sheet: &str,
    s: &Sheet,
) -> WorldError {
    let frames = s.frames();
    let [columns, rows] = s.grid;
    ctx.invalid(
        field,
        value,
        format!(
            "sheet \"{sheet}\" holds {frames} frame{} (0 to {}): a {columns} x {rows} grid; \
             use a frame in that range or cut the sheet differently (sheet.set)",
            if frames == 1 { "" } else { "s" },
            frames.saturating_sub(1)
        ),
    )
}
