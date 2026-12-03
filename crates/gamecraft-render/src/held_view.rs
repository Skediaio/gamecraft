//! A held item's view of its own (`docs/design/held-weapon.md`, *Held view*): the maths of
//! what the picture shows while the player looks through what it carries. The item's data is
//! [`gamecraft_world::HeldView`]; this module says how the view is raised, how the compass
//! card swings behind the character's heading, what the readouts say and where everything is
//! laid on the picture, as quads ([`Quad`]) for [`crate::sprites`] to draw. GPU-free, and
//! tested without one.
//!
//! **Raising** ([`Raise`]): from 0 to 1 over the item's `raise_s`, eased, and back the same
//! way; the field of view goes from the view's own to the item's ([`fov_deg`]) and everything
//! the view draws fades in with it.
//!
//! **The card** ([`Needle`]): it follows the character's heading the way a damped compass
//! card does, a second-order follow whose every frame is worked out from the clock alone, so
//! the same frames give the same card on every machine, at every frame rate.
//!
//! **The face** ([`face`]): the card and the readouts of an item, laid on a picture. A raised
//! view draws them over the whole window; another screen (a map) lays the same face at a
//! place, a size and a turn ([`Transform`]).

use gamecraft_math::{Portable, wrap_deg, wrap_deg_signed};
use gamecraft_world::DEFAULT_RAISE_S;
use gamecraft_world::held_view::{
    BitmapFont, DEFAULT_TEXT_FORMAT, HeldView, Needle as Card, Readout, SETTLE_MAX_S, SETTLE_MIN_S,
    format_of,
};
use std::sync::Arc;

/// How damped the card's follow is, as a share of critical damping: under that, so the card
/// swings past and comes back (a turn of 90 degrees overshoots by about 8 and a half).
pub const NEEDLE_DAMPING: f64 = 0.6;
/// How many times the card's swing dies down within its `settle_s`: the swing left after that
/// time is under half a degree for a turn of a full circle.
pub const NEEDLE_SETTLE_RATE: f64 = 11.4;
/// A jump of the clock longer than this (a restart, a pause) moves the card at once: seconds.
pub const NEEDLE_MAX_STEP_S: f64 = 0.5;
/// Below this lag, in degrees, and this speed, in degrees a second, the card counts as
/// settled on its heading.
const SETTLED_DEG: f64 = 1e-3;
const SETTLED_DEG_S: f64 = 1e-2;
/// The smoothest step: the eased share of the way at `t` (0 to 1) of the time.
fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// How far a held view is raised, 0 to 1, over time: the raise key held or let go starts a
/// move from wherever it is, and the rest of the way takes the item's `raise_s` in proportion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Raise {
    amount: f64,
    from: f64,
    to: f64,
    since_s: f64,
    raise_s: f64,
}

impl Default for Raise {
    /// Lowered, still ([`Raise::DOWN`]).
    fn default() -> Raise {
        Raise::DOWN
    }
}

impl Raise {
    /// Lowered, still, taking [`DEFAULT_RAISE_S`] to raise.
    pub const DOWN: Raise = Raise {
        amount: 0.0,
        from: 0.0,
        to: 0.0,
        since_s: 0.0,
        raise_s: DEFAULT_RAISE_S,
    };

    /// Lowered, still, taking `raise_s` seconds to raise (an item's own time).
    pub fn over(raise_s: f64) -> Raise {
        let raise_s = if raise_s.is_finite() && raise_s > 0.0 {
            raise_s
        } else {
            DEFAULT_RAISE_S
        };
        Raise {
            raise_s,
            ..Raise::DOWN
        }
    }

    /// The same move in another item's time: the item changed while the view moved, and the
    /// rest of the way takes the new `raise_s` in proportion.
    pub fn in_time(self, raise_s: f64) -> Raise {
        Raise {
            raise_s: Raise::over(raise_s).raise_s,
            ..self
        }
    }

    /// Where a picture takes it: fully lowered, or fully raised (`raised`), with no move under
    /// way: a picture is settled.
    pub fn settled(raised: bool) -> Raise {
        let amount = f64::from(u8::from(raised));
        Raise {
            amount,
            from: amount,
            to: amount,
            ..Raise::DOWN
        }
    }

    /// How far the view is raised, 0 (down) to 1 (raised).
    pub fn amount(&self) -> f64 {
        self.amount
    }

    /// Brings the raise to `now_s` (seconds, a clock that only goes forward).
    pub fn advance(&mut self, now_s: f64) {
        if !now_s.is_finite() {
            return;
        }
        let distance = (self.to - self.from).abs();
        let t = if distance > 0.0 {
            ((now_s - self.since_s) / (self.raise_s * distance)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        // Eased, so the view arrives and leaves without a jerk.
        self.amount = self.from + (self.to - self.from) * smooth(t);
    }

    /// The raise key went down (`raised`) or up at `now_s`: from where the view is now, the
    /// rest of the way up or down.
    pub fn hold(&mut self, raised: bool, now_s: f64) {
        self.advance(now_s);
        if !now_s.is_finite() {
            return;
        }
        self.from = self.amount;
        self.to = f64::from(u8::from(raised));
        self.since_s = now_s;
    }
}

/// The vertical field of view while a view is raised by `amount` (0 to 1) through an item
/// whose view is `view`: `base_deg` at 0, the item's own ([`HeldView::field_of_view_deg`])
/// at 1, and in between by the amount. Numbers that are not finite give `base_deg`.
pub fn fov_deg(base_deg: f64, view: &HeldView, amount: f64) -> f64 {
    if !(base_deg.is_finite() && amount.is_finite()) {
        return base_deg;
    }
    let target = view.field_of_view_deg(base_deg);
    if !target.is_finite() || target <= 0.0 {
        return base_deg;
    }
    base_deg + (target - base_deg) * amount.clamp(0.0, 1.0)
}

/// The turn of a compass card on the picture for a character facing `heading_deg` (degrees
/// clockwise from the world's north): the card turns the other way, so its north mark points
/// at the world's north. Degrees clockwise on the picture, 0 with the mark up; a heading that
/// is not a number reads as 0.
pub fn card_deg_of(heading_deg: f64) -> f64 {
    wrap_deg(-heading_deg) + 0.0
}

/// A compass card following the character's heading: where it points now, and how fast it is
/// turning. It swings behind a change of heading as a damped card does ([`NEEDLE_DAMPING`])
/// and settles in the item's `settle_s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Needle {
    card_deg: f64,
    velocity_deg_s: f64,
    last: Option<(f64, f64)>,
}

impl Default for Needle {
    /// Pointing north, still ([`Needle::STILL`]).
    fn default() -> Needle {
        Needle::STILL
    }
}

impl Needle {
    /// Pointing north, still.
    pub const STILL: Needle = Needle {
        card_deg: 0.0,
        velocity_deg_s: 0.0,
        last: None,
    };

    /// Pointing as a character facing `heading_deg` finds it, settled.
    pub fn settled(heading_deg: f64) -> Needle {
        Needle {
            card_deg: card_deg_of(heading_deg),
            ..Needle::STILL
        }
    }

    /// Where the card points now: [`card_deg_of`] the heading it follows, degrees clockwise
    /// on the picture, 0 to 360.
    pub fn card_deg(&self) -> f64 {
        self.card_deg
    }

    /// The card for a character facing `heading_deg` at `now_s` (seconds, a clock that only
    /// goes forward): it follows the heading with a swing that settles in `settle_s` seconds.
    /// The first frame and a clock that jumps (a restart, a pause) put it on the heading at
    /// once; a heading or a clock that is not a number leaves it where it is.
    pub fn follow(&mut self, heading_deg: f64, now_s: f64, settle_s: f64) -> f64 {
        let target = card_deg_of(heading_deg);
        let clean = heading_deg.is_finite() && now_s.is_finite();
        let Some((_, last_s)) = self.last.filter(|_| clean) else {
            if clean {
                self.last = Some((heading_deg, now_s));
                self.snap(target);
            }
            return self.card_deg;
        };
        self.last = Some((heading_deg, now_s));
        let dt = now_s - last_s;
        if dt <= 0.0 || dt > NEEDLE_MAX_STEP_S {
            self.snap(target);
            return self.card_deg;
        }
        let settle_s = settle_s.clamp(SETTLE_MIN_S, SETTLE_MAX_S);
        let omega = NEEDLE_SETTLE_RATE / settle_s;
        let zeta = NEEDLE_DAMPING;
        // The card's lag behind the heading, the short way round, and its speed: over the
        // step they follow u'' + 2 zeta omega u' + omega^2 u = 0 exactly (the heading stands
        // still within a frame), so the card is where the clock says, whatever the frame rate.
        let lag = wrap_deg_signed(self.card_deg - target);
        let lag_before = lag;
        let speed = self.velocity_deg_s;
        let damped = omega * (1.0 - zeta * zeta).sqrt();
        let decay = (-zeta * omega * dt).exp();
        let (sin, cos) = (damped * dt).psin_cos();
        let sin = decay * sin;
        let over = sin / damped;
        let shifted = sin * zeta * omega / damped;
        let lag = (decay * cos + shifted) * lag + over * speed;
        let speed = -omega * omega * over * lag_before + (decay * cos - shifted) * speed;
        self.velocity_deg_s = speed;
        self.card_deg = wrap_deg(target + lag) + 0.0;
        if lag.abs() < SETTLED_DEG && speed.abs() < SETTLED_DEG_S {
            self.snap(target);
        }
        self.card_deg
    }

    /// Back to pointing north, still (the view changed, the item was let go).
    pub fn reset(&mut self) {
        *self = Needle::STILL;
    }

    fn snap(&mut self, target: f64) {
        self.card_deg = target;
        self.velocity_deg_s = 0.0;
    }
}

/// The values the readouts show, all of the followed character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    /// Its heading, degrees clockwise from the world's north.
    pub heading_deg: f64,
    /// Where it stands, metres.
    pub position: [f64; 3],
}

impl Values {
    /// The values for a character facing `yaw_deg` (the engine's own: counter-clockwise from
    /// north) at `position`.
    pub fn of_yaw(yaw_deg: f64, position: [f64; 3]) -> Values {
        Values {
            heading_deg: wrap_deg(-yaw_deg) + 0.0,
            position,
        }
    }
}

/// The text a readout shows: its value rounded and zero-padded as its `format` asks (`000`:
/// `090`, `0000.0`: `0123.5`; a format that is not one is the default's), the digits after
/// the point as many as the format's. A number too large for the zeros keeps all of its digits.
pub fn readout_text(readout: &Readout, values: &Values) -> String {
    let value = readout.value.of(values.heading_deg, values.position);
    let (digits, decimals) = format_of(&readout.format)
        .unwrap_or_else(|| format_of(DEFAULT_TEXT_FORMAT).unwrap_or((3, 0)));
    let mut text = if decimals == 0 {
        format!("{:.0}", value)
    } else {
        format!("{value:.decimals$}")
    };
    let negative = text.starts_with('-');
    if negative {
        text.remove(0);
    }
    let (whole, rest) = match text.split_once('.') {
        Some((whole, rest)) => (whole, Some(rest)),
        None => (text.as_str(), None),
    };
    let whole = if whole.len() < digits {
        format!("{}{whole}", "0".repeat(digits - whole.len()))
    } else {
        whole.to_string()
    };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&whole);
    if let Some(rest) = rest {
        out.push('.');
        out.push_str(rest);
    }
    out
}

/// How a sprite samples its texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sampling {
    /// Linear interpolation between pixels and mip levels for whole images.
    Mipmapped,
    /// Linear interpolation of base-level pixels, keeping legacy atlas cells intact.
    Linear,
    /// Base-level pixel sampling for crisp vector labels.
    Nearest,
}

/// One image drawn over a picture: where its four corners fall in pixels (x right, y down:
/// the image's top left, top right, bottom right and bottom left), where each corner samples
/// the image (u right, v down, 0 to 1 within it; outside, the image's edge is stretched), how
/// opaque it is, and what the image is multiplied by.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    /// The image, by its path inside a pack's `assets/` folder.
    pub image: String,
    /// The corners, pixels.
    pub corners: [[f64; 2]; 4],
    /// Where each corner samples the image.
    pub uv: [[f64; 2]; 4],
    /// The opacity, 0 to 1, on top of the image's own alpha.
    pub alpha: f64,
    /// The image's colour multiplied by this, red, green, blue and alpha (each 0 to 1), in
    /// linear light: opaque white ([`Quad::AS_IS`]) leaves it as it is. A line or a backing is
    /// the renderer's own white pixel ([`crate::sprites::WHITE`]) tinted.
    pub tint: [f64; 4],
    pub(crate) sampling: Sampling,
}

impl Quad {
    /// A tint that changes nothing: opaque white.
    pub const AS_IS: [f64; 4] = [1.0, 1.0, 1.0, 1.0];

    /// A quad of `image` (by its path inside a pack's `assets/` folder) as the image is:
    /// its corners, where each samples it, and its opacity.
    pub fn new(image: &str, corners: [[f64; 2]; 4], uv: [[f64; 2]; 4], alpha: f64) -> Quad {
        Quad {
            image: image.to_string(),
            corners,
            uv,
            alpha,
            tint: Quad::AS_IS,
            sampling: Sampling::Mipmapped,
        }
    }

    /// The same quad with its image multiplied by `tint` ([`Quad::tint`]).
    pub fn tinted(mut self, tint: [f64; 4]) -> Quad {
        self.tint = tint;
        self
    }
}

/// Where a face lies on a picture: the face is laid out for a frame of its own (the window's
/// size, the item's `centre`, `radius` and `at` being shares of it), and the transform puts
/// that frame on the picture, turned about its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Where the middle of the face's frame falls, pixels.
    pub centre: [f64; 2],
    /// The face's size against its frame's.
    pub scale: f64,
    /// Its turn about the middle, degrees clockwise on the picture.
    pub rotation_deg: f64,
}

impl Transform {
    /// The face's frame is the picture itself: a raised view.
    pub fn window(width: f64, height: f64) -> Transform {
        Transform {
            centre: [width * 0.5, height * 0.5],
            scale: 1.0,
            rotation_deg: 0.0,
        }
    }

    /// The face's frame of `frame` pixels, shrunk by `scale`, turned by `rotation_deg` about
    /// its middle and moved so that its middle is at `centre`.
    pub fn at(centre: [f64; 2], scale: f64, rotation_deg: f64) -> Transform {
        Transform {
            centre,
            scale: if scale.is_finite() { scale } else { 1.0 },
            rotation_deg: if rotation_deg.is_finite() {
                rotation_deg
            } else {
                0.0
            },
        }
    }

    /// The picture's place of the face's frame's point `at` (pixels in a frame of `frame`
    /// pixels, top left the origin).
    fn place(&self, at: [f64; 2], frame: [f64; 2]) -> [f64; 2] {
        let (dx, dy) = (at[0] - frame[0] * 0.5, at[1] - frame[1] * 0.5);
        let (sin, cos) = gamecraft_math::deg_to_rad(self.rotation_deg).psin_cos();
        [
            self.centre[0] + (dx * cos - dy * sin) * self.scale,
            self.centre[1] + (dx * sin + dy * cos) * self.scale,
        ]
    }
}

/// What is drawn of a held view: the item's declaration, how far the view is raised, where its
/// card points, what its readouts say, and where on the picture the face lies. The window sets
/// it on the renderer every frame ([`crate::WorldRenderer::set_held_view`]); a picture takes it
/// settled.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldViewFrame {
    /// The item's declaration.
    pub view: Arc<HeldView>,
    /// How far the view is raised, 0 to 1: the opacity of everything drawn.
    pub raise: f64,
    /// Where the card points ([`Needle::card_deg`]), degrees clockwise on the picture.
    pub card_deg: f64,
    /// What the readouts show.
    pub values: Values,
    /// Where the face lies: the window itself for a raised view.
    pub place: Transform,
    /// Whether the overlay is drawn over the whole picture (a raised view does; a face laid on
    /// another screen does not).
    pub overlay: bool,
}

/// A quad over the whole picture showing `size` (the image's width and height in pixels) with
/// its aspect kept, as large as fits, centred: the rest of the picture stretches the image's
/// edge (a black-rimmed optic gives black bars; a transparent rim gives none). `None` for an
/// image of no size.
pub fn overlay_quad(
    image: &str,
    size: (u32, u32),
    width: f64,
    height: f64,
    alpha: f64,
) -> Option<Quad> {
    let (iw, ih) = (f64::from(size.0), f64::from(size.1));
    if !(iw > 0.0 && ih > 0.0 && width > 0.0 && height > 0.0) {
        return None;
    }
    let fit = (width / iw).min(height / ih);
    let (shown_w, shown_h) = (iw * fit, ih * fit);
    let (x0, y0) = ((width - shown_w) * 0.5, (height - shown_h) * 0.5);
    // The image's uv at a picture point: 0 to 1 inside the shown rectangle, and past those
    // outside it, where the sampler holds the edge.
    let uv_at = |x: f64, y: f64| [(x - x0) / shown_w, (y - y0) / shown_h];
    let corners = [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]];
    let uv = corners.map(|[x, y]| uv_at(x, y));
    Some(Quad::new(image, corners, uv, alpha))
}

/// The card of a needle, a square of the picture's height `radius` either way (twice that
/// across) about its `centre` (shares of the picture's width and height), turned by `card_deg`
/// clockwise: its top edge is the image's, turned. `None` for a picture of no size or numbers
/// that are not finite.
pub fn card_quad(
    needle: &Card,
    width: f64,
    height: f64,
    card_deg: f64,
    alpha: f64,
) -> Option<Quad> {
    let [cx, cy] = needle.centre;
    let numbers = [width, height, needle.radius, card_deg, alpha, cx, cy];
    if !numbers.iter().all(|v| v.is_finite()) || !(width > 0.0 && height > 0.0) {
        return None;
    }
    let centre = [cx * width, cy * height];
    let half = needle.radius * height;
    let (sin, cos) = gamecraft_math::deg_to_rad(card_deg).psin_cos();
    let turn = |[dx, dy]: [f64; 2]| {
        [
            centre[0] + dx * cos - dy * sin,
            centre[1] + dx * sin + dy * cos,
        ]
    };
    let corners = [
        turn([-half, -half]),
        turn([half, -half]),
        turn([half, half]),
        turn([-half, half]),
    ];
    Some(Quad::new(
        &needle.image,
        corners,
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        alpha,
    ))
}

/// How wide `text` is in a bitmap `font` (its image `size` pixels wide and tall, its
/// characters in a row, each one cell) at `height_px` tall: a glyph is `height_px` tall and
/// as wide as its cell, and a character the font lacks takes its place all the same. `0` for
/// a font of no size or a height that is not above 0.
pub fn text_width(font: &BitmapFont, size: (u32, u32), text: &str, height_px: f64) -> f64 {
    let (iw, ih) = (f64::from(size.0), f64::from(size.1));
    let cells = font.chars.chars().count() as f64;
    if !(iw > 0.0 && ih > 0.0 && height_px > 0.0 && cells > 0.0) {
        return 0.0;
    }
    let glyph_w = height_px * (iw / cells) / ih;
    glyph_w * text.chars().count() as f64
}

/// The text `text` in a bitmap `font` (its image `size` pixels wide and tall, its characters
/// in a row), `height_px` tall and centred on `centre`, left to right: one quad a character
/// the font holds, and a blank (no quad) for one it lacks. Nothing for a font of no size.
pub fn text_quads(
    font: &BitmapFont,
    size: (u32, u32),
    text: &str,
    centre: [f64; 2],
    height_px: f64,
    alpha: f64,
) -> Vec<Quad> {
    let chars: Vec<char> = font.chars.chars().collect();
    let (iw, ih) = (f64::from(size.0), f64::from(size.1));
    if chars.is_empty()
        || !(iw > 0.0 && ih > 0.0 && height_px > 0.0)
        || !(centre[0].is_finite() && centre[1].is_finite())
    {
        return Vec::new();
    }
    let cells = chars.len() as f64;
    let cell_w = iw / cells;
    let glyph_w = height_px * cell_w / ih;
    let shown: Vec<char> = text.chars().collect();
    let total = text_width(font, size, text, height_px);
    let mut x = centre[0] - total * 0.5;
    let y = centre[1] - height_px * 0.5;
    let mut quads = Vec::new();
    for c in &shown {
        if let Some(i) = chars.iter().position(|k| k == c) {
            let (u0, u1) = (i as f64 / cells, (i + 1) as f64 / cells);
            let mut quad = Quad::new(
                &font.image,
                [
                    [x, y],
                    [x + glyph_w, y],
                    [x + glyph_w, y + height_px],
                    [x, y + height_px],
                ],
                [[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]],
                alpha,
            );
            quad.sampling = Sampling::Linear;
            quads.push(quad);
        }
        x += glyph_w;
    }
    quads
}

/// A face shown on a picture ([`face`]): the picture's size in pixels, the card's turn
/// ([`Needle::card_deg`]), what the readouts say, the opacity (0 to 1: the raise's share
/// while the view is raised) and where the face goes on the picture. [`Transform::window`]
/// fills the picture, as the raised view does; any other transform lays the face on a map's
/// sheet, moved, turned and scaled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face<'a> {
    /// The picture's size in pixels, width and height.
    pub size: [f64; 2],
    /// Where the card points, degrees clockwise on the picture.
    pub card_deg: f64,
    /// The character's heading and place the readouts say.
    pub values: &'a Values,
    /// The opacity, 0 to 1.
    pub alpha: f64,
    /// Where the face goes on the picture.
    pub place: &'a Transform,
}

/// The face of an item's view on a picture, as `shown` places it ([`Face`]): its card turned
/// by the card's turn, its readouts saying what the values hold, at the opacity, laid out for
/// a frame of the picture's size and put on the picture by the transform.
/// `size_of` gives an image's pixels, or `None` when it is not there: an image that is not is
/// not drawn. The overlay is not part of the face: it belongs to the raised view alone
/// ([`quads`]).
pub fn face(
    view: &HeldView,
    shown: &Face<'_>,
    size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
) -> Vec<Quad> {
    let Face {
        size: [width, height],
        card_deg,
        values,
        alpha,
        place,
    } = *shown;
    let mut quads = Vec::new();
    if !(alpha.is_finite() && alpha > 0.0 && width > 0.0 && height > 0.0) {
        return quads;
    }
    let frame = [width, height];
    if let Some(card) = &view.needle
        && size_of(&card.image).is_some()
        && let Some(mut quad) = card_quad(card, width, height, card_deg, alpha)
    {
        quad.corners = quad.corners.map(|at| place.place(at, frame));
        quads.push(quad);
    }
    if let Some(font) = &view.font
        && let Some(size) = size_of(&font.image)
    {
        let height_px = font.height * height;
        for readout in &view.readouts {
            let text = readout_text(readout, values);
            for mut quad in text_quads(
                font,
                size,
                &text,
                [readout.at[0] * width, readout.at[1] * height],
                height_px,
                alpha,
            ) {
                quad.corners = quad.corners.map(|at| place.place(at, frame));
                quads.push(quad);
            }
        }
    }
    quads
}

/// Everything a frame draws of a held view: the overlay over the whole picture when the frame
/// asks for it, then the face ([`face`]). `size_of` gives an image's pixels; an image that is
/// not there is not drawn, and said in the second of the pair. Nothing when the view is not
/// raised (`raise` 0 or less).
pub fn quads(
    frame: &HeldViewFrame,
    width: f64,
    height: f64,
    size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
) -> (Vec<Quad>, Vec<String>) {
    let mut problems = Vec::new();
    let alpha = if frame.raise.is_finite() {
        frame.raise.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if alpha <= 0.0 || !(width > 0.0 && height > 0.0) {
        return (Vec::new(), problems);
    }
    let mut quads = Vec::new();
    if frame.overlay
        && let Some(overlay) = &frame.view.overlay
    {
        match size_of(overlay) {
            Some(size) => quads.extend(overlay_quad(overlay, size, width, height, alpha)),
            None => problems.push(format!(
                "The overlay `{overlay}` of the held view is not drawn: its file was not \
                 handed to the renderer (asset.list shows what the packs hold)."
            )),
        }
    }
    quads.extend(face(
        &frame.view,
        &Face {
            size: [width, height],
            card_deg: frame.card_deg,
            values: &frame.values,
            alpha,
            place: &frame.place,
        },
        size_of,
    ));
    for image in frame.view.images() {
        if size_of(image).is_none() && !problems.iter().any(|p| p.contains(&format!("`{image}`"))) {
            problems.push(format!(
                "The image `{image}` of the held view is not drawn: its file was not handed to \
                 the renderer (asset.list shows what the packs hold)."
            ));
        }
    }
    (quads, problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::MILS_PER_TURN;
    use gamecraft_world::held_view::{ReadoutValue, TurnsWith};

    fn view(json: serde_json::Value) -> HeldView {
        serde_json::from_value(json).unwrap()
    }

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn raising_eases_the_field_of_view_over_the_item_s_time() {
        let binoculars = view(serde_json::json!({"fov_deg": 8.0, "raise_s": 0.35}));
        let mut raise = Raise::over(binoculars.raise_s);
        assert_eq!(fov_deg(70.0, &binoculars, raise.amount()), 70.0);
        raise.hold(true, 10.0);
        assert_eq!(raise.amount(), 0.0, "nothing moves at the press");
        assert_eq!(fov_deg(70.0, &binoculars, raise.amount()), 70.0);
        raise.advance(10.0 + 0.35 / 2.0);
        assert!(close(raise.amount(), 0.5, 1e-9), "{}", raise.amount());
        assert!(
            close(fov_deg(70.0, &binoculars, raise.amount()), 39.0, 1e-9),
            "{}",
            fov_deg(70.0, &binoculars, raise.amount())
        );
        raise.advance(10.0 + 0.35);
        assert_eq!(raise.amount(), 1.0);
        assert_eq!(fov_deg(70.0, &binoculars, raise.amount()), 8.0);
        raise.advance(11.0);
        assert_eq!(raise.amount(), 1.0, "it stays raised while held");
        // A quarter of the way in, a third of the way is gone (eased, not linear).
        raise.hold(false, 20.0);
        raise.advance(20.0 + 0.35 * 0.25);
        let quarter = raise.amount();
        assert!(
            close(quarter, 1.0 - smooth(0.25), 1e-9) && quarter > 0.8,
            "{quarter}"
        );
        assert!(close(quarter, 0.84375, 1e-9), "{quarter}");
        raise.advance(20.0 + 0.35);
        assert_eq!(raise.amount(), 0.0);
        assert_eq!(fov_deg(70.0, &binoculars, raise.amount()), 70.0);
        // Let go half way up: the rest of the way down takes half the time.
        raise.hold(true, 30.0);
        raise.advance(30.0 + 0.35 * 0.5);
        assert!(close(raise.amount(), 0.5, 1e-9));
        raise.hold(false, 30.0 + 0.35 * 0.5);
        raise.advance(30.0 + 0.35 * 0.5 + 0.35 * 0.5 + 1e-9);
        assert_eq!(raise.amount(), 0.0);
        assert_eq!(Raise::settled(true).amount(), 1.0);
        assert_eq!(Raise::settled(false).amount(), 0.0);
        assert_eq!(Raise::over(f64::NAN).raise_s, DEFAULT_RAISE_S);
        // A zoom is a factor on the view's own field: 70 degrees through a 7x optic, 10.
        let optic = view(serde_json::json!({"zoom": 7.0}));
        assert_eq!(fov_deg(70.0, &optic, 1.0), 10.0);
        assert!(close(fov_deg(70.0, &optic, 0.5), 40.0, 1e-9));
        // A compass magnifies nothing: the field does not move.
        let compass = view(serde_json::json!({"zoom": 1.0}));
        assert_eq!(fov_deg(70.0, &compass, 1.0), 70.0);
        assert_eq!(
            fov_deg(70.0, &compass, 7.0),
            70.0,
            "past the whole, no further"
        );
        assert_eq!(fov_deg(70.0, &binoculars, -1.0), 70.0);
        assert!(fov_deg(f64::NAN, &binoculars, 1.0).is_nan());
        assert_eq!(fov_deg(70.0, &binoculars, f64::NAN), 70.0);
    }

    /// The card after `seconds` of following `heading`, in frames of `dt` from `start`.
    fn followed(start: &mut Needle, from: f64, heading: f64, seconds: f64, dt: f64) -> f64 {
        let mut t = 0.0;
        start.follow(from, t, 0.6);
        let mut card = 0.0;
        while t < seconds - 1e-9 {
            t += dt;
            card = start.follow(heading, t, 0.6);
        }
        card
    }

    /// The card's error against the heading it should point at, the short way round.
    fn error(card: f64, heading: f64) -> f64 {
        wrap_deg_signed(card_deg_of(heading) - card).abs()
    }

    #[test]
    fn the_card_follows_the_heading_and_settles_within_half_a_degree() {
        assert_eq!(card_deg_of(0.0), 0.0);
        assert_eq!(
            card_deg_of(90.0),
            270.0,
            "facing east, the north mark is to the left"
        );
        assert_eq!(card_deg_of(271.0), 89.0);
        assert_eq!(card_deg_of(-90.0), 90.0);
        assert_eq!(card_deg_of(f64::NAN), 0.0);
        let mut needle = Needle::STILL;
        assert_eq!(
            needle.follow(0.0, 0.0, 0.6),
            0.0,
            "facing north: the mark is up"
        );
        // A turn to the east: the card swings behind it and is within half a degree of it
        // in settle_s, at every frame rate alike.
        for dt in [1.0 / 30.0, 1.0 / 60.0, 1.0 / 144.0] {
            let mut needle = Needle::settled(0.0);
            let card = followed(&mut needle, 0.0, 90.0, 0.6, dt);
            assert!(error(card, 90.0) < 0.5, "{dt}: {card}");
            let card_271 = followed(&mut needle, 90.0, 271.0, 0.6, dt);
            assert!(error(card_271, 271.0) < 0.5, "{dt}: {card_271}");
        }
        // The same frames' time gives the same card whatever the frame rate: the follow is
        // exact for a heading that stands still within a frame.
        let mut slow = Needle::settled(0.0);
        let mut fast = Needle::settled(0.0);
        let a = followed(&mut slow, 0.0, 90.0, 0.3, 1.0 / 30.0);
        let b = followed(&mut fast, 0.0, 90.0, 0.3, 1.0 / 120.0);
        assert!(close(a, b, 1e-9), "{a} against {b}");
        // It swings past: under-damped, the card overshoots the heading and comes back.
        let mut swinging = Needle::settled(0.0);
        let past = followed(&mut swinging, 0.0, 90.0, 0.2, 1.0 / 240.0);
        let over = wrap_deg_signed(past - card_deg_of(90.0)).abs();
        assert!(
            over > 2.0 && over < 12.0,
            "swung past the heading by a few degrees and no more: {past} ({over})"
        );
        // Settled: nothing left to move.
        let mut settled = Needle::settled(0.0);
        followed(&mut settled, 0.0, 90.0, 3.0, 1.0 / 60.0);
        assert_eq!(settled.card_deg, 270.0);
        assert_eq!(settled.velocity_deg_s, 0.0);
        // A jump of the clock (a restart, a pause) puts the card on the heading at once.
        let mut jumped = Needle::settled(0.0);
        jumped.follow(0.0, 0.0, 0.6);
        assert_eq!(jumped.follow(90.0, 10.0, 0.6), 270.0);
        assert_eq!(jumped.velocity_deg_s, 0.0);
        // A heading that is not a number leaves it where it is; so does a clock that goes back.
        assert_eq!(jumped.follow(f64::NAN, 10.5, 0.6), 270.0);
        assert_eq!(jumped.follow(f64::NAN, f64::NAN, 0.6), 270.0);
        // A clock that goes back is a jump too: the card is put on the heading.
        assert_eq!(jumped.follow(45.0, 9.0, 0.6), 315.0);
        jumped.reset();
        assert_eq!(jumped, Needle::STILL);
        assert_eq!(Needle::settled(271.0).card_deg(), 89.0);
        // Across north: a turn from 350 to 10 is 20 degrees, not 340.
        let mut around = Needle::settled(350.0);
        let card = followed(&mut around, 350.0, 10.0, 0.6, 1.0 / 60.0);
        assert!(error(card, 10.0) < 0.5, "{card}");
        let mut around = Needle::settled(10.0);
        let card = followed(&mut around, 10.0, 350.0, 0.15, 1.0 / 240.0);
        assert!(
            wrap_deg_signed(card - card_deg_of(350.0)).abs() < 25.0,
            "it took the short way: {card}"
        );
        // A settle time out of range is clamped, never a division by nothing.
    }

    #[test]
    fn readouts_say_the_heading_in_degrees_and_mils_and_the_place_in_metres() {
        let values = Values::of_yaw(0.0, [12.0, 1.0, -345.6]);
        let readout = |value: ReadoutValue, format: &str| Readout {
            value,
            at: [0.5, 0.5],
            format: format.to_string(),
        };
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingDeg, "000"), &values),
            "000"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingMils, "0000"), &values),
            "0000"
        );
        let east = Values::of_yaw(270.0, [0.0; 3]);
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingDeg, "000"), &east),
            "090"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingMils, "0000"), &east),
            "1600"
        );
        let almost_west = Values::of_yaw(89.0, [0.0; 3]);
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingDeg, "000"), &almost_west),
            "271"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingMils, "0000"), &almost_west),
            "4818"
        );
        assert_eq!(
            readout_text(
                &readout(ReadoutValue::HeadingMils, "0000"),
                &Values::of_yaw(-2.025, [0.0; 3])
            ),
            "0036",
            "6400 mils to the turn: 36 mils is 2.025 degrees"
        );
        assert_eq!(MILS_PER_TURN, 6400);
        assert_eq!(
            readout_text(&readout(ReadoutValue::PositionX, "0000"), &values),
            "0012"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::PositionZ, "0000"), &values),
            "-0346"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::PositionZ, "0000.0"), &values),
            "-0345.6"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::PositionX, "0"), &values),
            "12",
            "a number too large for its zeros keeps its digits"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingDeg, "000"), &values),
            "000"
        );
        // The default format, and a broken one taken as the default's.
        let default = Readout {
            value: ReadoutValue::HeadingDeg,
            at: [0.5, 0.5],
            format: DEFAULT_TEXT_FORMAT.to_string(),
        };
        assert_eq!(readout_text(&default, &east), "090");
        let broken = Readout {
            format: "###".to_string(),
            ..default.clone()
        };
        assert_eq!(readout_text(&broken, &east), "090");
        // A place that is not a number shows a figure, never a blank.
        let broken = Values {
            heading_deg: f64::NAN,
            position: [f64::NAN; 3],
        };
        assert_eq!(
            readout_text(&readout(ReadoutValue::PositionX, "000"), &broken),
            "000"
        );
        assert_eq!(
            readout_text(&readout(ReadoutValue::HeadingDeg, "000"), &broken),
            "000"
        );
        assert_eq!(Values::of_yaw(-0.0, [0.0; 3]).heading_deg, 0.0);
        assert_eq!(values.position, [12.0, 1.0, -345.6]);
    }

    #[test]
    fn the_overlay_keeps_its_aspect_and_stretches_its_edges_over_the_rest() {
        // A 4:2 image on a 8 x 8 picture: shown 8 wide and 4 tall, the middle band; above and
        // below it the picture samples the image's edge rows.
        let quad = overlay_quad("ui/x.png", (4, 2), 8.0, 8.0, 1.0).unwrap();
        assert_eq!(
            quad.corners,
            [[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]]
        );
        assert_eq!(quad.uv, [[0.0, -0.5], [1.0, -0.5], [1.0, 1.5], [0.0, 1.5]]);
        assert_eq!(quad.alpha, 1.0);
        // A tall image on a wide picture: shown 4 wide and 8 tall, from x = 2 to 6, with bars
        // of 2 pixels at the sides holding the image's edge columns (uv -0.5 to 1.5).
        let quad = overlay_quad("ui/x.png", (2, 4), 8.0, 8.0, 0.5).unwrap();
        assert_eq!(quad.uv, [[-0.5, 0.0], [1.5, 0.0], [1.5, 1.0], [-0.5, 1.0]]);
        assert_eq!(quad.alpha, 0.5);
        // The same aspect: the image is the picture.
        let quad = overlay_quad("ui/x.png", (16, 9), 1920.0, 1080.0, 1.0).unwrap();
        assert_eq!(quad.uv, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        assert!(overlay_quad("ui/x.png", (0, 2), 8.0, 8.0, 1.0).is_none());
        assert!(overlay_quad("ui/x.png", (2, 2), 0.0, 8.0, 1.0).is_none());
    }

    #[test]
    fn the_card_is_a_square_turned_by_its_heading_and_the_text_is_centred() {
        let compass = view(
            serde_json::json!({"zoom": 1, "needle": {"image": "ui/card.png",
            "centre": [0.5, 0.5], "radius": 0.4, "turns_with": "heading"},
            "readouts": [{"value": "heading_deg", "at": [0.5, 0.9], "format": "000"}],
            "font": {"image": "ui/digits.png", "chars": "0123456789-", "height": 0.1}}),
        );
        assert_eq!(
            compass.needle.as_ref().unwrap().turns_with,
            TurnsWith::Heading
        );
        // On a 1000 x 500 picture the card is 400 pixels across, centred.
        let quad = card_quad(compass.needle.as_ref().unwrap(), 1000.0, 500.0, 0.0, 1.0).unwrap();
        assert_eq!(
            quad.corners,
            [[300.0, 50.0], [700.0, 50.0], [700.0, 450.0], [300.0, 450.0]]
        );
        assert_eq!(quad.uv, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        // Turned 90 degrees clockwise: the top edge (uv 0) lies on the right.
        let quad = card_quad(compass.needle.as_ref().unwrap(), 1000.0, 500.0, 90.0, 1.0).unwrap();
        let corners = quad.corners;
        for (c, want) in
            corners
                .iter()
                .zip([[700.0, 50.0], [700.0, 450.0], [300.0, 450.0], [300.0, 50.0]])
        {
            assert!(
                close(c[0], want[0], 1e-6) && close(c[1], want[1], 1e-6),
                "{corners:?}"
            );
        }
        assert!(
            card_quad(
                compass.needle.as_ref().unwrap(),
                1000.0,
                500.0,
                f64::NAN,
                1.0
            )
            .is_none()
        );
        assert_eq!(quad.image, "ui/card.png");
        // The text: three digits of an 11-cell font (the digits and the minus) drawn 100
        // pixels tall; its cells are 100/11 wide and 20 tall, so a glyph is 500/11 = 45.45
        // wide, 136.36 in all, centred at (500, 450): from 431.82 to 568.18.
        let font = compass.font.as_ref().unwrap();
        let cell = 500.0 / 11.0;
        let quads = text_quads(font, (100, 20), "090", [500.0, 450.0], 100.0, 1.0);
        assert_eq!(quads.len(), 3);
        let x0 = 500.0 - 3.0 * cell / 2.0;
        for (i, quad) in quads.iter().enumerate() {
            assert_eq!(quad.sampling, Sampling::Linear);
            let x = x0 + i as f64 * cell;
            let want = [[x, 400.0], [x + cell, 400.0], [x + cell, 500.0], [x, 500.0]];
            for (c, w) in quad.corners.iter().zip(want) {
                assert!(
                    close(c[0], w[0], 1e-9) && close(c[1], w[1], 1e-9),
                    "{quad:?}"
                );
            }
        }
        assert!(
            close(quads[1].uv[0][0], 9.0 / 11.0, 1e-12)
                && close(quads[1].uv[1][0], 10.0 / 11.0, 1e-12),
            "the digit 9 is the tenth cell: {:?}",
            quads[1].uv
        );
        assert!(
            close(quads[2].uv[1][0], 1.0 / 11.0, 1e-12),
            "the digit 0 is the first cell: {:?}",
            quads[2].uv
        );
        // A character the font lacks is a blank that still takes its place.
        let digits = BitmapFont {
            chars: "0123456789".to_string(),
            ..font.clone()
        };
        let quads = text_quads(&digits, (100, 20), "1-2", [0.0, 0.0], 20.0, 0.5);
        assert_eq!(quads.len(), 2);
        assert_eq!(quads[0].corners[0], [-15.0, -10.0]);
        assert_eq!(quads[1].corners[0], [5.0, -10.0]);
        assert_eq!(quads[0].alpha, 0.5);
        // A minus sign the font has is drawn.
        assert_eq!(
            text_quads(font, (100, 20), "-12", [0.0, 0.0], 20.0, 1.0).len(),
            3
        );
        assert!(text_quads(font, (0, 20), "1", [0.0, 0.0], 20.0, 1.0).is_empty());
        assert!(text_quads(font, (100, 20), "1", [f64::NAN, 0.0], 20.0, 1.0).is_empty());
    }

    /// A face on a picture of `size` pixels: the card at `card_deg`, saying `values`, at
    /// `alpha`, put on the picture by `place`.
    fn shown<'a>(
        size: [f64; 2],
        card_deg: f64,
        values: &'a Values,
        alpha: f64,
        place: &'a Transform,
    ) -> Face<'a> {
        Face {
            size,
            card_deg,
            values,
            alpha,
            place,
        }
    }

    #[test]
    fn the_face_is_laid_by_a_transform_and_matches_the_raised_view() {
        let compass = view(
            serde_json::json!({"zoom": 1, "needle": {"image": "ui/card.png",
            "centre": [0.5, 0.5], "radius": 0.25, "turns_with": "heading"},
            "readouts": [{"value": "heading_mils", "at": [0.5, 0.75], "format": "0000"}],
            "font": {"image": "ui/digits.png", "chars": "0123456789", "height": 0.05}}),
        );
        let mut sizes = |image: &str| match image {
            "ui/card.png" => Some((512, 512)),
            "ui/digits.png" => Some((100, 10)),
            _ => None,
        };
        let values = Values::of_yaw(270.0, [0.0; 3]);
        let (width, height) = (800.0, 600.0);
        let window = Transform::window(width, height);
        let raised = face(
            &compass,
            &shown([width, height], 270.0, &values, 1.0, &window),
            &mut sizes,
        );
        // The card, and four digits of the mils.
        assert_eq!(raised.len(), 5, "{raised:?}");
        // A transform that is the window's own gives the same quads, to the bit.
        let same = face(
            &compass,
            &shown(
                [width, height],
                270.0,
                &values,
                1.0,
                &Transform::at([400.0, 300.0], 1.0, 0.0),
            ),
            &mut sizes,
        );
        assert_eq!(same, raised);
        // Shrunk to half, turned 90 degrees clockwise and moved: every corner is half as far
        // from the frame's middle, turned, and moved; the image is sampled as it was.
        let elsewhere = face(
            &compass,
            &shown(
                [width, height],
                270.0,
                &values,
                1.0,
                &Transform::at([600.0, 150.0], 0.5, 90.0),
            ),
            &mut sizes,
        );
        assert_eq!(elsewhere.len(), raised.len());
        for (moved, was) in elsewhere.iter().zip(raised.iter()) {
            for (m, w) in moved.corners.iter().zip(was.corners.iter()) {
                let (dx, dy) = ((w[0] - 400.0) * 0.5, (w[1] - 300.0) * 0.5);
                let want = [600.0 - dy, 150.0 + dx];
                assert!(
                    close(m[0], want[0], 1e-9) && close(m[1], want[1], 1e-9),
                    "{m:?} against {want:?}"
                );
            }
            assert_eq!(moved.uv, was.uv, "the image is sampled as it was");
            assert_eq!(moved.image, was.image);
        }
        // The card is first, centred, 150 pixels either way, turned 270 degrees clockwise (the
        // character faces east): its top left corner lies at the bottom left now.
        assert_eq!(raised[0].image, "ui/card.png");
        let card = raised[0].corners;
        for (c, want) in card.iter().zip([
            [250.0, 450.0],
            [250.0, 150.0],
            [550.0, 150.0],
            [550.0, 450.0],
        ]) {
            assert!(
                close(c[0], want[0], 1e-9) && close(c[1], want[1], 1e-9),
                "{card:?}"
            );
        }
        // The text says the mils: 1600, four glyphs 30 tall and 30 wide, centred at (400, 450).
        assert_eq!(
            readout_text(compass.readouts.first().unwrap(), &values),
            "1600"
        );
        assert_eq!(
            raised[1].corners,
            [
                [340.0, 435.0],
                [370.0, 435.0],
                [370.0, 465.0],
                [340.0, 465.0]
            ]
        );
        assert_eq!(
            raised[4].uv,
            [[0.0, 0.0], [0.1, 0.0], [0.1, 1.0], [0.0, 1.0]]
        );
        // Nothing is drawn at no opacity, or on a picture of no size.
        assert!(
            face(
                &compass,
                &shown([width, height], 0.0, &values, 0.0, &window),
                &mut sizes
            )
            .is_empty()
        );
        assert!(
            face(
                &compass,
                &shown([width, height], 0.0, &values, f64::NAN, &window),
                &mut sizes
            )
            .is_empty()
        );
        assert!(
            face(
                &compass,
                &shown([0.0, height], 0.0, &values, 1.0, &window),
                &mut sizes
            )
            .is_empty()
        );
        // An image that is not there is not drawn.
        let mut none = |_: &str| None;
        assert!(
            face(
                &compass,
                &shown([width, height], 0.0, &values, 1.0, &window),
                &mut none
            )
            .is_empty()
        );
        // A binoculars' view has no face parts: only its overlay, which is not the face's.
        let binoculars = view(serde_json::json!({"fov_deg": 8.0, "overlay": "ui/reticle.png"}));
        let frame = HeldViewFrame {
            view: Arc::new(binoculars),
            raise: 1.0,
            card_deg: 0.0,
            values,
            place: window,
            overlay: true,
        };
        let mut reticle = |image: &str| (image == "ui/reticle.png").then_some((16, 9));
        let (quads, problems) = super::quads(&frame, width, height, &mut reticle);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(quads.len(), 1);
        assert_eq!(quads[0].image, "ui/reticle.png");
        assert_eq!(
            quads[0].uv,
            [
                [0.0, -1.0 / 6.0],
                [1.0, -1.0 / 6.0],
                [1.0, 7.0 / 6.0],
                [0.0, 7.0 / 6.0]
            ],
            "a 16:9 image on a 4:3 picture: bars above and below, the image's edge in them"
        );
        // An image that is not there is not drawn, and said.
        let (quads, problems) = super::quads(&frame, width, height, &mut none);
        assert!(quads.is_empty());
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("`ui/reticle.png`"), "{problems:?}");
        // Not raised: nothing, and nothing said.
        let down = HeldViewFrame {
            raise: 0.0,
            ..frame.clone()
        };
        assert_eq!(
            super::quads(&down, width, height, &mut none),
            (Vec::new(), Vec::<String>::new())
        );
        let mut broken = frame.clone();
        broken.raise = f64::NAN;
        assert!(super::quads(&broken, width, height, &mut none).0.is_empty());
        // A compass laid on a map draws its face and not the overlay.
        let on_map = HeldViewFrame {
            view: Arc::new(compass.clone()),
            raise: 1.0,
            card_deg: 90.0,
            values,
            place: Transform::at([400.0, 300.0], 0.25, 0.0),
            overlay: false,
        };
        let (quads, problems) = super::quads(&on_map, width, height, &mut sizes);
        assert!(problems.is_empty());
        assert_eq!(quads.len(), 5);
        // The card on the map: a quarter of the frame, so 75 pixels either way about the
        // middle, turned 90 degrees clockwise (card_deg 90): its top left corner is the top
        // right now.
        let card = quads[0].corners;
        for (c, want) in card.iter().zip([
            [437.5, 262.5],
            [437.5, 337.5],
            [362.5, 337.5],
            [362.5, 262.5],
        ]) {
            assert!(
                close(c[0], want[0], 1e-9) && close(c[1], want[1], 1e-9),
                "{card:?}"
            );
        }
        // Without a font nothing can draw the readouts: the card alone, and nothing is said
        // of a font there is none of.
        let fontless = HeldView {
            font: None,
            ..compass.clone()
        };
        let mut bare = on_map.clone();
        bare.view = Arc::new(fontless);
        let (quads, problems) = super::quads(&bare, width, height, &mut sizes);
        assert_eq!((quads.len(), problems.len()), (1, 0));
        // Each image that is not there is said once, and only what is drawn is missed.
        let mut no_card = |image: &str| (image != "ui/card.png").then_some((100, 10));
        let (quads, problems) = super::quads(&on_map, width, height, &mut no_card);
        assert_eq!(quads.len(), 4, "the digits, not the card");
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("`ui/card.png`"), "{problems:?}");
        let (quads, problems) = super::quads(&on_map, width, height, &mut none);
        assert!(quads.is_empty());
        let mut said = problems.clone();
        said.sort();
        assert_eq!(said.len(), 2, "{problems:?}");
        assert!(
            said[0].contains("`ui/card.png`") && said[1].contains("`ui/digits.png`"),
            "sorted, the card first: {said:?}"
        );
        // Values for the readouts.
        assert_eq!(values.heading_deg, 90.0);
    }
}
