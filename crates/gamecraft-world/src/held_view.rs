//! A held item's view of its own (`docs/design/held-weapon.md`, *Held view*): what is declared
//! about looking through an item the character carries. The held-weapon system draws the first
//! model mounted on a character's model relative to the eye ([`crate::held`]); that model may
//! say that looking through it is a view of its own: how much it narrows the field of view, the
//! image it lays over the picture, how long it takes to raise, and the compass card and
//! readouts it shows. The models, the images and the font are the pack's content; this is
//! their data. It is declared in two places, the same type with the same checks: a field of
//! the attachment ([`crate::Attachment`], `model.attachments[0].held_view`) and, since
//! 2026-12-31, a field of the item itself ([`crate::Item`], `item.held_view`), which is the
//! one to use for a thing taken in the hand from a weapon slot: `HeldItem::mount` carries it
//! over, so the window raises it and lays its compass on the map as a mount's.
//!
//! ```json
//! "held_view": {"fov_deg": 8.0, "overlay": "ui/binocular_reticle.png", "raise_s": 0.35}
//! "held_view": {"zoom": 1, "needle": {"image": "ui/compass_card.png", "centre": [0.5, 0.5],
//!   "radius": 0.4, "turns_with": "heading"}, "readouts": [{"value": "heading_deg",
//!   "at": [0.5, 0.82], "format": "000"}], "font": {"image": "ui/digits.png",
//!   "chars": "0123456789-", "height": 0.04}}
//! ```
//!
//! - `fov_deg` or `zoom`, exactly one: the vertical field of view the view narrows to, in
//!   degrees, or a factor on the view's own field (7 turns 70 degrees into 10).
//! - `overlay`: an image of the pack drawn over the whole picture, its aspect kept, the rest of
//!   the picture showing the image's edge pixels.
//! - `raise_s`: the time the view takes to raise and to lower, seconds (the field of view and
//!   the overlay's opacity follow it, eased). Default [`DEFAULT_RAISE_S`].
//! - `needle`: a card drawn at `centre` of the picture, `radius` of the picture's height wide
//!   either way, turned by what it `turns_with` (the character's heading), swinging behind it
//!   and settling in `settle_s` seconds.
//! - `readouts`: values drawn as text at `at`, in a `format` of zeros (`000`: three digits,
//!   zero-padded), with the pack's bitmap `font` (its `chars` in a row, each one cell of the
//!   image, drawn `height` of the picture's height tall).
//!
//! The raised view itself is the window's, never the simulation's: a raised item narrows a
//! picture and changes nothing a state hash reads. A world without a held view keeps its text
//! and its hash (the field is written only when set).

use crate::error::{Ctx, WorldError};
use crate::{MAX_ASSET_PATH_CHARS, TEXTURE_STORE_DIR, is_image_path};
use serde::{Deserialize, Serialize};

/// Smallest and largest vertical field of view a held view declares, degrees.
pub const FOV_MIN_DEG: f64 = 1.0;
pub const FOV_MAX_DEG: f64 = 120.0;
/// Smallest and largest factor on the view's own field of view.
pub const ZOOM_MIN: f64 = 1.0;
pub const ZOOM_MAX: f64 = 50.0;
/// The time a view takes to raise and to lower when its item says nothing, seconds.
pub const DEFAULT_RAISE_S: f64 = 0.35;
/// Smallest and largest raise time, seconds.
pub const RAISE_MIN_S: f64 = 0.05;
pub const RAISE_MAX_S: f64 = 5.0;
/// A needle's radius as a share of the picture's height: smallest, and largest (half the
/// height, so the whole card is in the picture).
pub const NEEDLE_RADIUS_MIN: f64 = 0.01;
pub const NEEDLE_RADIUS_MAX: f64 = 0.5;
/// The time a needle swings behind its heading in when its item says nothing, seconds.
pub const DEFAULT_SETTLE_S: f64 = 0.6;
/// Smallest and largest settle time, seconds.
pub const SETTLE_MIN_S: f64 = 0.05;
pub const SETTLE_MAX_S: f64 = 10.0;
/// Most readouts one held view declares.
pub const MAX_READOUTS: usize = 16;
/// Most digits before and after the decimal point of a readout's `format`.
pub const MAX_FORMAT_DIGITS: usize = 8;
pub const MAX_FORMAT_DECIMALS: usize = 3;
/// The `format` of a readout its item leaves out.
pub const DEFAULT_TEXT_FORMAT: &str = "000";
/// A font's height as a share of the picture's height: smallest, largest, and the one when its
/// item says nothing (four percent: a line of a hundredth of the picture's lines).
pub const FONT_HEIGHT_MIN: f64 = 0.005;
pub const FONT_HEIGHT_MAX: f64 = 0.25;
pub const DEFAULT_FONT_HEIGHT: f64 = 0.04;
/// Most characters one font holds.
pub const MAX_FONT_CHARS: usize = 64;
/// The mils of a full turn, as NATO's compasses count them.
pub const MILS_PER_TURN: u32 = 6400;

/// What an attachment or an item declares about looking through it (`held_view`): validated
/// by the world ([`crate::World::validate`]) naming the field (`model.attachments[0].held_view`,
/// `item.held_view`), and read by the window and the renderer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeldView {
    /// The vertical field of view the view narrows to, degrees, [`FOV_MIN_DEG`] to
    /// [`FOV_MAX_DEG`]; exactly one of this and [`Self::zoom`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fov_deg: Option<f64>,
    /// A factor on the view's own field of view, [`ZOOM_MIN`] to [`ZOOM_MAX`]; exactly one of
    /// this and [`Self::fov_deg`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
    /// The image of the pack drawn over the whole picture while the view is raised (a path
    /// inside a pack's `assets/` folder); `None`: the picture shows the world alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<String>,
    /// The time the view takes to raise and to lower, seconds.
    #[serde(
        default = "default_raise_s",
        skip_serializing_if = "is_default_raise_s"
    )]
    pub raise_s: f64,
    /// The card that turns with the character's heading; `None`: no card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needle: Option<Needle>,
    /// The values drawn as text on the picture; none by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readouts: Vec<Readout>,
    /// The pack's bitmap font the readouts are drawn with; needed when there is a readout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<BitmapFont>,
}

/// A card drawn on the picture and turned by what it follows: a compass card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needle {
    /// The card's image, a path inside a pack's `assets/` folder: square, its north mark up.
    pub image: String,
    /// Where the card's centre lies, as a share of the picture's width and height, each 0 to 1.
    pub centre: [f64; 2],
    /// The card's radius, as a share of the picture's height.
    pub radius: f64,
    /// What turns it.
    pub turns_with: TurnsWith,
    /// The time the card swings behind a turn of what it follows and settles in, seconds.
    #[serde(
        default = "default_settle_s",
        skip_serializing_if = "is_default_settle_s"
    )]
    pub settle_s: f64,
}

/// What turns a needle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnsWith {
    /// The character's heading: degrees clockwise from the world's north (-Z), the body's
    /// facing whatever the head or the camera does. The card turns the other way, so its north
    /// mark points at the world's north.
    #[default]
    Heading,
}

/// One value drawn as text on the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Readout {
    /// The value shown, of the followed character.
    pub value: ReadoutValue,
    /// Where the middle of the text lies, as a share of the picture's width and height.
    pub at: [f64; 2],
    /// The text's shape: 1 to [`MAX_FORMAT_DIGITS`] zeros, then optionally a point and 1 to
    /// [`MAX_FORMAT_DECIMALS`] zeros. Whole numbers are zero-padded to the zeros
    /// (`"000"`: `090`); with a point the value is rounded to the zeros after it.
    #[serde(
        default = "default_text_format",
        skip_serializing_if = "is_default_text_format"
    )]
    pub format: String,
}

/// A value a readout shows, all of the followed character.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadoutValue {
    /// The character's heading, degrees clockwise from north, 0 to 359.
    #[default]
    HeadingDeg,
    /// The character's heading in mils of a 6400-mil turn ([`MILS_PER_TURN`]), 0 to 6399.
    HeadingMils,
    /// The character's x in the world, metres (east positive).
    PositionX,
    /// The character's z in the world, metres (north negative).
    PositionZ,
}

impl ReadoutValue {
    /// The value for a character at `position` facing `heading_deg` (degrees clockwise from
    /// north): a number that is not finite reads as 0, so a broken one shows a figure, never
    /// a blank or a crash.
    pub fn of(self, heading_deg: f64, position: [f64; 3]) -> f64 {
        let heading = if heading_deg.is_finite() {
            gamecraft_math::wrap_deg(heading_deg)
        } else {
            0.0
        };
        let at = |v: f64| if v.is_finite() { v } else { 0.0 };
        match self {
            Self::HeadingDeg => heading,
            Self::HeadingMils => {
                (heading * f64::from(MILS_PER_TURN) / 360.0).round() % f64::from(MILS_PER_TURN)
            }
            Self::PositionX => at(position.first().copied().unwrap_or(0.0)),
            Self::PositionZ => at(position.get(2).copied().unwrap_or(0.0)),
        }
    }

    /// Its name in the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::HeadingDeg => "heading_deg",
            Self::HeadingMils => "heading_mils",
            Self::PositionX => "position_x",
            Self::PositionZ => "position_z",
        }
    }
}

/// A bitmap font of the pack: the characters in a row, each one cell of the image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BitmapFont {
    /// The font's image, a path inside a pack's `assets/` folder: one row of as many cells as
    /// `chars` has characters, the first cell the first character.
    pub image: String,
    /// The characters, in the order of the image's cells: 1 to [`MAX_FONT_CHARS`] distinct
    /// printable ASCII characters or `°`. A character a text needs and the font lacks is left blank.
    pub chars: String,
    /// How tall the text is, as a share of the picture's height. Default
    /// [`DEFAULT_FONT_HEIGHT`]; written only when it differs.
    #[serde(
        default = "default_font_height",
        skip_serializing_if = "is_default_font_height"
    )]
    pub height: f64,
}

impl BitmapFont {
    /// Validates a font, naming its fields under `font`.
    pub fn validate(&self) -> Result<(), WorldError> {
        self.validate_at(Ctx::WORLD, "font")
    }

    fn validate_at(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        let path = |key: &str| format!("{field}.{key}");
        check_image(ctx, || path("image"), &self.image, "the font")?;
        ctx.range(
            || path("height"),
            self.height,
            FONT_HEIGHT_MIN,
            FONT_HEIGHT_MAX,
            "",
        )?;
        let chars = self.chars.chars().collect::<Vec<_>>();
        if chars.is_empty() || chars.len() > MAX_FONT_CHARS {
            return Err(ctx.invalid(
                || path("chars"),
                chars.len(),
                format!("it must hold at least one character and at most {MAX_FONT_CHARS}"),
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        if !chars
            .iter()
            .all(|c| (c.is_ascii_graphic() || *c == ' ' || *c == '°') && seen.insert(*c))
        {
            return Err(ctx.invalid(
                || path("chars"),
                format!("{:?}", self.chars),
                "every character must be distinct printable ASCII or `°`: each is one cell of the image",
            ));
        }
        Ok(())
    }
}

impl HeldView {
    /// The vertical field of view of a view through this item when the view's own is
    /// `base_deg`: the declared one, or `base_deg` over the zoom.
    pub fn field_of_view_deg(&self, base_deg: f64) -> f64 {
        if let Some(fov) = self.fov_deg {
            fov
        } else {
            self.zoom.map_or(base_deg, |zoom| base_deg / zoom)
        }
    }

    /// The images the view shows: the overlay's, the needle's and the font's, each once.
    pub fn images(&self) -> impl Iterator<Item = &str> {
        self.overlay
            .as_deref()
            .into_iter()
            .chain(self.needle.as_ref().map(|n| n.image.as_str()))
            .chain(self.font.as_ref().map(|f| f.image.as_str()))
    }

    /// Checks everything, naming `field.held_view`'s fields in an error (`field` is the
    /// attachment's, `model.attachments[0]`, or the item's, `item`).
    pub(crate) fn validate(&self, ctx: Ctx, field: &str) -> Result<(), WorldError> {
        let path = |key: &str| format!("{field}.held_view.{key}");
        match (self.fov_deg, self.zoom) {
            (Some(_), Some(zoom)) => {
                return Err(ctx.invalid(
                    || path("zoom"),
                    fmt_number(zoom),
                    format!(
                        "it is given with `fov_deg`; give exactly one: `fov_deg`, a vertical \
                         field of view from {FOV_MIN_DEG} to {FOV_MAX_DEG} degrees, or `zoom`, a \
                         factor from {ZOOM_MIN} to {ZOOM_MAX} on the view's own field"
                    ),
                ));
            }
            (Some(fov), None) => {
                ctx.range(
                    || path("fov_deg"),
                    fov,
                    FOV_MIN_DEG,
                    FOV_MAX_DEG,
                    " degrees",
                )?;
            }
            (None, Some(zoom)) => {
                ctx.range(|| path("zoom"), zoom, ZOOM_MIN, ZOOM_MAX, "")?;
            }
            (None, None) => {
                return Err(ctx.invalid(
                    || path("fov_deg"),
                    "missing",
                    format!(
                        "give exactly one of `fov_deg`, a vertical field of view from \
                         {FOV_MIN_DEG} to {FOV_MAX_DEG} degrees, or `zoom`, a factor from \
                         {ZOOM_MIN} to {ZOOM_MAX} on the view's own field"
                    ),
                ));
            }
        }
        if let Some(overlay) = &self.overlay {
            check_image(ctx, || path("overlay"), overlay, "the overlay")?;
        }
        ctx.range(
            || path("raise_s"),
            self.raise_s,
            RAISE_MIN_S,
            RAISE_MAX_S,
            " seconds",
        )?;
        if let Some(needle) = &self.needle {
            check_image(ctx, || path("needle.image"), &needle.image, "the card")?;
            for (axis, &v) in needle.centre.iter().enumerate() {
                ctx.range(|| path(&format!("needle.centre[{axis}]")), v, 0.0, 1.0, "")?;
            }
            ctx.range(
                || path("needle.radius"),
                needle.radius,
                NEEDLE_RADIUS_MIN,
                NEEDLE_RADIUS_MAX,
                " (the card's radius as a share of the picture's height)",
            )?;
            ctx.range(
                || path("needle.settle_s"),
                needle.settle_s,
                SETTLE_MIN_S,
                SETTLE_MAX_S,
                " seconds",
            )?;
        }
        if self.readouts.len() > MAX_READOUTS {
            return Err(ctx.invalid(
                || path("readouts"),
                self.readouts.len(),
                format!("a held view has at most {MAX_READOUTS} readouts"),
            ));
        }
        let Some(font) = &self.font else {
            if self.readouts.is_empty() {
                return Ok(());
            }
            return Err(ctx.invalid(
                || path("font"),
                "missing",
                "the readouts are drawn with a bitmap font of the pack (the window draws no \
                 text of its own); give one: {image, chars, height}",
            ));
        };
        font.validate_at(ctx, &path("font"))?;
        for (i, readout) in self.readouts.iter().enumerate() {
            for (axis, &v) in readout.at.iter().enumerate() {
                ctx.range(
                    || path(&format!("readouts[{i}].at[{axis}]")),
                    v,
                    0.0,
                    1.0,
                    "",
                )?;
            }
            if format_of(&readout.format).is_none() {
                return Err(ctx.invalid(
                    || path(&format!("readouts[{i}].format")),
                    format!("{:?}", readout.format),
                    format!(
                        "it must be 1 to {MAX_FORMAT_DIGITS} zeros (`0`), then optionally a \
                         point and 1 to {MAX_FORMAT_DECIMALS} zeros, such as \"000\" or \
                         \"0000.0\""
                    ),
                ));
            }
        }
        Ok(())
    }
}

impl Readout {
    /// The digits and the decimals of its `format` ([`format_of`]), or none when it is not one.
    pub fn digits(&self) -> Option<(usize, usize)> {
        format_of(&self.format)
    }
}

/// The held views an entity's model declares, those of its attachments at every depth, in the
/// order of the file: the images they show are assets of the pack, like a decal's. (An item's
/// own view is the item component's, [`crate::Item::held_view`], not among these.)
pub fn views_of(model: &crate::Model) -> Vec<&HeldView> {
    views_in(&model.attachments)
}

/// The held views the attachments of `list` (a model's, a weapon slot's) declare, at every
/// depth, in the order of the file.
pub fn views_in(list: &[crate::Attachment]) -> Vec<&HeldView> {
    fn walk<'a>(list: &'a [crate::Attachment], out: &mut Vec<&'a HeldView>) {
        for attachment in list {
            if let Some(view) = &attachment.held_view {
                out.push(view);
            }
            walk(&attachment.attachments, out);
        }
    }
    let mut out = Vec::new();
    walk(list, &mut out);
    out
}

/// How many digits before and after the decimal point a readout's `format` asks: `000` is
/// `(3, 0)`, `0000.0` is `(4, 1)`; `None` for anything else.
pub fn format_of(format: &str) -> Option<(usize, usize)> {
    let mut parts = format.split('.');
    let whole = parts.next()?;
    let decimals = parts.next().unwrap_or("");
    if parts.next().is_some() || format.ends_with('.') {
        return None;
    }
    let zeros = |s: &str| s.bytes().all(|b| b == b'0');
    if whole.is_empty()
        || !zeros(whole)
        || !zeros(decimals)
        || whole.len() > MAX_FORMAT_DIGITS
        || decimals.len() > MAX_FORMAT_DECIMALS
    {
        return None;
    }
    Some((whole.len(), decimals.len()))
}

/// An image path as the pack's other images are checked (a decal's): inside `assets/`, a PNG
/// or a JPEG, never the texture store; the error names the field and the nearest valid form.
fn check_image(
    ctx: Ctx,
    field: impl Fn() -> String,
    image: &str,
    what: &'static str,
) -> Result<(), WorldError> {
    let shown: String = image.chars().take(MAX_ASSET_PATH_CHARS + 8).collect();
    if is_image_path(image) && image.starts_with(&format!("{TEXTURE_STORE_DIR}/")) {
        return Err(ctx.invalid(
            field,
            format!("{shown:?}"),
            format!(
                "it lies in the pack's texture store ({TEXTURE_STORE_DIR}/), which holds the \
                 images models share; give {what} an image of its own elsewhere, such as \
                 \"ui/compass_card.png\""
            ),
        ));
    }
    if !is_image_path(image) {
        return Err(ctx.invalid(
            field,
            format!("{shown:?}"),
            format!(
                "it must be a path inside the pack's assets/ folder ending in .png, .jpg or \
                 .jpeg, 1 to {MAX_ASSET_PATH_CHARS} ASCII letters, digits, `-`, `_`, `.` and \
                 `/`, without `..`, such as \"ui/compass_card.png\""
            ),
        ));
    }
    Ok(())
}

/// A number as an error shows it: 8 and not 8.0 for a whole one.
fn fmt_number(v: f64) -> String {
    if v.fract() == 0.0 && v.is_finite() {
        format!("{v:.0}")
    } else {
        v.to_string()
    }
}

fn default_raise_s() -> f64 {
    DEFAULT_RAISE_S
}

fn is_default_raise_s(v: &f64) -> bool {
    v.to_bits() == DEFAULT_RAISE_S.to_bits()
}

fn default_settle_s() -> f64 {
    DEFAULT_SETTLE_S
}

fn is_default_settle_s(v: &f64) -> bool {
    v.to_bits() == DEFAULT_SETTLE_S.to_bits()
}

fn default_font_height() -> f64 {
    DEFAULT_FONT_HEIGHT
}

fn is_default_font_height(v: &f64) -> bool {
    v.to_bits() == DEFAULT_FONT_HEIGHT.to_bits()
}

fn default_text_format() -> String {
    DEFAULT_TEXT_FORMAT.to_string()
}

fn is_default_text_format(v: &str) -> bool {
    v == DEFAULT_TEXT_FORMAT
}
