//! The effects of combat as plain data, and the GPU-free geometry they are drawn with: tracer
//! streaks and the crosshair. The caller (the window) fills [`Effects`] from the
//! running simulation each frame; this crate never sees the simulation.

use crate::{Camera, CameraView};
use gamecraft_math::{DVec3, Portable, deg_to_rad};
use gamecraft_world::EntityId;

/// A tracer's core colour, sRGB: near white, warm.
pub const TRACER_CORE_RGB: [u8; 3] = [255, 246, 205];
/// A tracer's glow colour, sRGB: orange.
pub const TRACER_GLOW_RGB: [u8; 3] = [255, 150, 40];
/// A tracer's core thickness, physical pixels.
pub const TRACER_CORE_PX: f32 = 3.0;
/// A tracer's glow thickness, physical pixels.
pub const TRACER_GLOW_PX: f32 = 8.0;
/// Seconds of flight after which a tracer has dimmed to [`TRACER_MIN_ALPHA`].
const TRACER_DIM_S: f64 = 3.0;
/// The faintest a tracer gets with age, 0 to 1.
const TRACER_MIN_ALPHA: f64 = 0.4;
/// How far in front of the eye the crosshair is placed, metres.
const CROSSHAIR_DEPTH_M: f64 = 1.0;
/// The gap in the middle of the crosshair, and where its arms end, pixels from the centre.
pub const CROSSHAIR_INNER_PX: f64 = 5.0;
/// Where the crosshair's arms end, pixels from the centre.
pub const CROSSHAIR_OUTER_PX: f64 = 14.0;

/// A projectile's streak: a short bright line behind its head, in its look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tracer {
    /// The tail, world metres.
    pub from: [f64; 3],
    /// The head, world metres.
    pub to: [f64; 3],
    /// Seconds since the projectile was fired (older ones are a little dimmer).
    pub age_s: f64,
    /// Its glow and its core: [`TracerLook::DEFAULT`] for a shot that names no tracer of its
    /// own, [`TracerLook::of_color`] for a round's tracer.
    pub look: TracerLook,
}

/// How a line of light is drawn: a wide dim glow under a thin bright core, sRGB, the same from
/// end to end; with a [`Fire`], a burning head whose tail fades away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TracerLook {
    /// The glow's colour.
    pub glow_rgb: [u8; 3],
    /// The core's colour.
    pub core_rgb: [u8; 3],
    /// What burns at the head of a round's streak; `None` for a plain line (a marker).
    pub fire: Option<Fire>,
}

/// The fire of a round in flight ([`TracerLook::fire`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fire {
    /// How wide it is, metres.
    pub width_m: f64,
    /// The least width of its core, pixels of a picture [`FIRE_HEIGHT_PX`] high: the engine's
    /// ([`FIRE_CORE_PX`]'s least) or what the round's tracer says over it.
    pub min_width_px: f64,
    /// How bright, candela.
    pub brightness_cd: f64,
}

impl TracerLook {
    /// The streak of every projectile of a launcher that names no ammunition of its own: a
    /// warm white core over an orange glow, as every projectile drew before rounds had
    /// tracers of their own.
    pub const DEFAULT: TracerLook = TracerLook {
        glow_rgb: TRACER_GLOW_RGB,
        core_rgb: TRACER_CORE_RGB,
        fire: None,
    };

    /// The look of a round in flight: of its tracer's colour, or the warm one of a shot that
    /// names none, burning `width_m` metres wide, its core at least `min_width_px` pixels of a
    /// picture 720 high, with `brightness_cd` candela. A least width that is not a number or
    /// under the engine's is the engine's.
    pub fn of_round(
        color: Option<[f64; 3]>,
        width_m: f64,
        brightness_cd: f64,
        min_width_px: f64,
    ) -> TracerLook {
        TracerLook {
            fire: Some(Fire {
                width_m,
                min_width_px: least_width(min_width_px),
                brightness_cd,
            }),
            ..color.map_or(TracerLook::DEFAULT, TracerLook::of_color)
        }
    }

    /// The streak of a round's tracer in its colour (linear RGB, 0 to 1): the glow in the
    /// colour, and the core the same colour lightened halfway to white, so that it reads
    /// against a bright sky by day as well as over a dark one at night. A channel that is not
    /// a number counts as 0.
    pub fn of_color(color: [f64; 3]) -> TracerLook {
        let byte = |l: f64| {
            (srgb_encode(if l.is_finite() {
                l.clamp(0.0, 1.0)
            } else {
                0.0
            }) * 255.0)
                .round() as u8
        };
        TracerLook {
            glow_rgb: [byte(color[0]), byte(color[1]), byte(color[2])],
            core_rgb: [
                byte(mix_white(color[0])),
                byte(mix_white(color[1])),
                byte(mix_white(color[2])),
            ],
            fire: None,
        }
    }
}

/// The least width of a fire's core from what a round's tracer says: the engine's for what is
/// not a number or lies under it.
fn least_width(min_width_px: f64) -> f64 {
    if min_width_px.is_finite() && min_width_px > FIRE_CORE_PX[0] {
        min_width_px
    } else {
        FIRE_CORE_PX[0]
    }
}

/// A linear channel lightened halfway to white.
fn mix_white(l: f64) -> f64 {
    if l.is_finite() {
        l.clamp(0.0, 1.0) + (1.0 - l.clamp(0.0, 1.0)) * 0.5
    } else {
        0.5
    }
}

/// sRGB's curve (IEC 61966-2-1), linear to the byte curve's value from 0 to 1.
fn srgb_encode(l: f64) -> f64 {
    if l <= 0.003_130_8 {
        12.92 * l
    } else {
        1.055 * l.ppowf(1.0 / 2.4) - 0.055
    }
}

/// How far from its launch a view's own tracer has come onto the true path, metres: the
/// streak leaves the drawn muzzle and, over this distance, closes the gap to where the
/// simulation's projectile flies, as a first-person view model does in other engines.
pub const TRACER_CONVERGE_M: f64 = 15.0;

/// The streak of a projectile the view's own character fired: as the simulation has it
/// (`tracer`), and the point it was launched from (`launch`, the simulation's bore), which is
/// not where the first-person weapon is drawn. See [`converge`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnTracer {
    /// The streak on the true path.
    pub tracer: Tracer,
    /// The true launch point, world metres.
    pub launch: [f64; 3],
}

/// Whose weapon one of [`Effects::tracers`] left, and where from in the simulation, so that
/// its streak leaves the muzzle of that weapon as it is drawn ([`converge`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    /// The streak's place in [`Effects::tracers`].
    pub tracer: usize,
    /// The character that holds the weapon.
    pub shooter: EntityId,
    /// The true launch point, world metres.
    pub at: [f64; 3],
}

/// The streak of `own` as drawn when the weapon's muzzle is at `drawn`: each end of the true
/// streak is moved by the gap from the launch point to `drawn`, less of it the farther the
/// end is from the launch, none from [`TRACER_CONVERGE_M`] on (linearly, so the gap only
/// shrinks along the flight). At the launch point it is `drawn` itself; past the distance it
/// is the true path, exactly. Not finite numbers are left as they are.
pub fn converge(own: &OwnTracer, drawn: [f64; 3]) -> Tracer {
    let launch = DVec3::from_array(own.launch);
    let gap = DVec3::from_array(drawn) - launch;
    let moved = |p: [f64; 3]| {
        let p = DVec3::from_array(p);
        let share = (1.0 - (p - launch).length() / TRACER_CONVERGE_M).clamp(0.0, 1.0);
        if !share.is_finite() || !gap.is_finite() {
            return p.to_array();
        }
        (p + gap * share).to_array()
    };
    Tracer {
        from: moved(own.tracer.from),
        to: moved(own.tracer.to),
        age_s: own.tracer.age_s,
        look: own.tracer.look,
    }
}

/// What is in flight and what just hit, to draw on top of the world.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    /// The projectiles' streaks.
    pub tracers: Vec<Tracer>,
    /// Which of `tracers` left a weapon a character holds. One that is not named here, or
    /// whose weapon is not drawn, is drawn where the simulation has it.
    pub launches: Vec<Launch>,
    /// The streaks of the projectiles the view's own character fired, drawn from its weapon's
    /// muzzle when it holds one ([`converge`]); the others are in `tracers`.
    pub own_tracers: Vec<OwnTracer>,
    /// The holes and the dust where rounds hit or went through, and the scuffs where they
    /// glanced off ([`crate::marks`]), the oldest first, with the age the simulation's tick gives them. Drawn in live frames and in
    /// pictures alike.
    pub marks: Vec<crate::marks::Mark>,
}

/// One straight piece of a drawn effect, with its look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// Start, world metres.
    pub from: [f64; 3],
    /// End, world metres.
    pub to: [f64; 3],
    /// sRGB colour with alpha.
    pub rgba: [u8; 4],
    /// Thickness, physical pixels.
    pub width_px: f32,
}

/// One straight piece of a fire's streak, as thick at both ends (the shader of the lines cuts
/// one that is not), whose colour and opacity run evenly from its start to its end. One whose
/// ends are the same is a round spot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fading {
    /// The piece, with the colour of its start.
    pub start: Segment,
    /// The colour at its end, sRGB with alpha.
    pub end_rgba: [u8; 4],
}

/// What a fire's streak is drawn against: where the eye is, how many pixels a metre covers one
/// metre from it, the picture's height and its exposure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// The eye, world metres.
    pub eye: DVec3,
    /// Pixels to a metre, one metre away.
    pub px_per_m: f64,
    /// The height of the picture, physical pixels.
    pub height_px: u32,
    /// The exposure, EV100.
    pub ev: f64,
}

/// The thinnest and the thickest the core of a fire is drawn, pixels of a picture
/// [`FIRE_HEIGHT_PX`] tall: a tracer a kilometre away is still seen, one that passes the eye
/// is no bar.
pub const FIRE_CORE_PX: [f64; 2] = [2.0, 6.0];
/// The widest the glow round a fire's head gets, pixels of such a picture.
pub const FIRE_GLOW_MAX_PX: f64 = 20.0;
/// The height of a picture the pixels of a fire are said for; a taller one draws it larger.
pub const FIRE_HEIGHT_PX: f64 = 720.0;
/// The share of a streak, from its head, that burns; the rest is the tail that fades away.
pub const FIRE_HEAD_SHARE: f64 = 0.25;
/// The opacity where the burning head goes over into the tail, a share of the head's.
const FIRE_NECK_ALPHA: f64 = 0.35;
/// The least opacity of a fire's head: by day a tracer burns against a sky brighter than it.
const FIRE_MIN_ALPHA: f64 = 0.6;
/// How far the glow reaches out on every side for each doubling of the fire's luminance over
/// what the exposure shows as white, pixels.
const FIRE_GLOW_PX_PER_STOP: f64 = 0.7;
/// The opacity of a full glow at its middle, under the core.
const FIRE_GLOW_ALPHA: f64 = 0.6;
/// How many round spots, one over the other, make a glow that falls off softly.
const FIRE_GLOW_SPOTS: u8 = 6;
/// How far the core goes towards its lightened colour where the fire is no brighter than the
/// exposure's white; brighter, it goes there whole.
const FIRE_LIGHT_SHARE: f64 = 0.25;
/// The nearest a fire is taken to be, metres: nearer, its width is drawn no larger.
const FIRE_NEAREST_M: f64 = 0.3;

/// The luminance a picture exposed at `ev` (EV100) shows as white, cd/m2 (ISO 2720's
/// saturation: 1.2 times two to the exposure).
fn white_cd_m2(ev: f64) -> f64 {
    1.2 * 2.0_f64.ppowf(ev.clamp(-20.0, 30.0))
}

/// How a fire is drawn at `at`: its core's width in pixels, and how many doublings its luminance
/// is over white (0 for one that is under it). The core is no thinner than the engine's least
/// or the tracer's own, and no thicker than the engine's most or that least: a round that asks
/// for a wide one is drawn wide, near too.
fn fire_at(fire: Fire, at: [f64; 3], seen: &Seen) -> (f64, f64) {
    let distance = (DVec3::from_array(at) - seen.eye)
        .length()
        .max(FIRE_NEAREST_M);
    let scale = (f64::from(seen.height_px) / FIRE_HEIGHT_PX).max(1.0);
    let thin = least_width(fire.min_width_px);
    let thick = FIRE_CORE_PX[1].max(thin);
    let px_per_m = (seen.px_per_m / distance).max(1e-6);
    let core = (fire.width_m * px_per_m).clamp(thin * scale, thick * scale);
    // The light of the fire over the disc it is drawn as.
    let drawn_m = core / px_per_m;
    let luminance = fire.brightness_cd / (core::f64::consts::FRAC_PI_4 * drawn_m * drawn_m);
    let stops = (1.0 + luminance / white_cd_m2(seen.ev)).plog2();
    (core, if stops.is_finite() { stops } else { 0.0 })
}

/// The pieces of a round's streak ([`TracerLook::fire`]), the glow first and the core last: a
/// short head that burns, a tail that fades to nothing behind it, and round the head a glow,
/// the wider the brighter the fire is against the picture's exposure: at night a halo, by day
/// hardly any. Nothing for a plain line and for ends that are not finite.
pub fn fire_segments(t: &Tracer, seen: &Seen) -> Vec<Fading> {
    let (tail, head) = (DVec3::from_array(t.from), DVec3::from_array(t.to));
    let Some(fire) = t.look.fire else {
        return Vec::new();
    };
    if !tail.is_finite() || !head.is_finite() {
        return Vec::new();
    }
    let neck = (head + (tail - head) * FIRE_HEAD_SHARE).to_array();
    let scale = (f64::from(seen.height_px) / FIRE_HEIGHT_PX).max(1.0);
    let (core_px, stops) = fire_at(fire, t.to, seen);
    let over_white = stops.min(1.0);
    let bright = aged_alpha(t.age_s) * (FIRE_MIN_ALPHA + (1.0 - FIRE_MIN_ALPHA) * over_white);
    let neck_alpha = bright * FIRE_NECK_ALPHA;
    let piece = |[from, to]: [[f64; 3]; 2], [start, end]: [[u8; 4]; 2]| Fading {
        start: Segment {
            from,
            to,
            rgba: start,
            width_px: core_px as f32,
        },
        end_rgba: end,
    };
    let colour = |alpha: f64| {
        let [r, g, b] = t.look.glow_rgb;
        [r, g, b, alpha_byte(alpha)]
    };
    let glow_px = (core_px + 2.0 * FIRE_GLOW_PX_PER_STOP * scale * stops)
        .min(FIRE_GLOW_MAX_PX * scale)
        .max(core_px + 1.0);
    let glow = FIRE_GLOW_ALPHA * bright * (stops / 3.0).clamp(0.3, 1.0);
    // The widest spot is the faintest: the shares 1, 2, ... of all of them together.
    let spots = f64::from(FIRE_GLOW_SPOTS);
    let mut pieces: Vec<Fading> = (1..=FIRE_GLOW_SPOTS)
        .rev()
        .map(|k| {
            let share = f64::from(k) / spots;
            let alpha = glow * 2.0 * (spots + 1.0 - f64::from(k)) / (spots * (spots + 1.0));
            let mut spot = piece([t.to, t.to], [colour(alpha); 2]);
            spot.start.width_px = (core_px + (glow_px - core_px) * share * share) as f32;
            spot
        })
        .collect();
    let light = FIRE_LIGHT_SHARE + (1.0 - FIRE_LIGHT_SHARE) * over_white;
    let [r, g, b] = mixed(t.look.glow_rgb, t.look.core_rgb, light);
    pieces.push(piece([neck, t.from], [colour(neck_alpha), colour(0.0)]));
    pieces.push(piece(
        [t.to, neck],
        [[r, g, b, alpha_byte(bright)], colour(neck_alpha)],
    ));
    pieces
}

/// The colour `share` (0 to 1) of the way from `a` to `b`.
fn mixed(a: [u8; 3], b: [u8; 3], share: f64) -> [u8; 3] {
    let channel = |a: u8, b: u8| {
        let value = f64::from(a) + (f64::from(b) - f64::from(a)) * share;
        value.round().clamp(0.0, 255.0) as u8
    };
    let ([ar, ag, ab], [br, bg, bb]) = (a, b);
    [channel(ar, br), channel(ag, bg), channel(ab, bb)]
}

/// The opacity of a streak `age_s` old: a tracer dims a little as it flies.
fn aged_alpha(age_s: f64) -> f64 {
    let age = if age_s.is_finite() {
        age_s.max(0.0)
    } else {
        0.0
    };
    1.0 - (1.0 - TRACER_MIN_ALPHA) * (age / TRACER_DIM_S).min(1.0)
}

fn alpha_byte(alpha: f64) -> u8 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The segments of a plain line: a wide dim glow under a thin bright core, in its look. One
/// with a non-finite end is left out, and so is a round's streak ([`fire_segments`]).
pub fn tracer_segments(t: &Tracer) -> Vec<Segment> {
    let finite = t.from.iter().chain(&t.to).all(|v| v.is_finite());
    if !finite || t.look.fire.is_some() {
        return Vec::new();
    }
    let alpha = aged_alpha(t.age_s);
    let [gr, gg, gb] = t.look.glow_rgb;
    let [cr, cg, cb] = t.look.core_rgb;
    vec![
        Segment {
            from: t.from,
            to: t.to,
            rgba: [gr, gg, gb, alpha_byte(alpha * 0.45)],
            width_px: TRACER_GLOW_PX,
        },
        Segment {
            from: t.from,
            to: t.to,
            rgba: [cr, cg, cb, alpha_byte(alpha)],
            width_px: TRACER_CORE_PX,
        },
    ]
}

/// The crosshair of a first-person view: four arms round a gap, as world segments one metre in
/// front of the eye whose length is a fixed number of pixels on a frame `height_px` tall. Dark
/// outlines come first, the bright arms after.
pub fn crosshair_segments(camera: &Camera, height_px: u32) -> Vec<Segment> {
    crosshair_segments_view(&CameraView::from(*camera), height_px)
}

pub(crate) fn crosshair_segments_view(view: &CameraView, height_px: u32) -> Vec<Segment> {
    let Some((eye, forward, right, up)) = view.basis() else {
        return Vec::new();
    };
    if height_px == 0 {
        return Vec::new();
    }
    let depth = view.clip_override().map_or(CROSSHAIR_DEPTH_M, |clip| {
        if CROSSHAIR_DEPTH_M > clip.near && CROSSHAIR_DEPTH_M < clip.far {
            CROSSHAIR_DEPTH_M
        } else {
            (clip.near + clip.far) * 0.5
        }
    });
    let height = view
        .orthographic_height()
        .unwrap_or_else(|| 2.0 * depth * deg_to_rad(view.camera.fov_y_deg / 2.0).tan());
    let metres_per_px = height / f64::from(height_px);
    let centre = eye + forward * depth;
    let arm = |axis: DVec3, from_px: f64, to_px: f64, rgba: [u8; 4], width_px: f32| Segment {
        from: (centre + axis * from_px * metres_per_px).to_array(),
        to: (centre + axis * to_px * metres_per_px).to_array(),
        rgba,
        width_px,
    };
    let axes = [right, -right, up, -up];
    let outline = axes.map(|a| {
        arm(
            a,
            CROSSHAIR_INNER_PX - 1.0,
            CROSSHAIR_OUTER_PX + 1.0,
            [0, 0, 0, 170],
            4.0,
        )
    });
    let bright = axes.map(|a| {
        arm(
            a,
            CROSSHAIR_INNER_PX,
            CROSSHAIR_OUTER_PX,
            [255, 255, 255, 230],
            2.0,
        )
    });
    outline.into_iter().chain(bright).collect()
}
