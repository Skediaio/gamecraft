//! The effects of combat as plain data, and the GPU-free geometry they are drawn with: tracer
//! streaks, impact puffs and the crosshair. The caller (the window) fills [`Effects`] from the
//! running simulation each frame; this crate never sees the simulation.

use crate::{Camera, CameraView};
use gamecraft_math::{DMat4, DVec3, Portable, deg_to_rad};
use gamecraft_world::EntityId;

/// How long an impact puff lasts, seconds: an [`Impact`] older than this is not drawn.
pub const IMPACT_LIFE_S: f64 = 1.0;
/// The largest radius of an impact puff, metres.
pub const IMPACT_RADIUS_M: f64 = 0.3;
/// The share of [`IMPACT_LIFE_S`] a puff takes to swell to its full radius.
const IMPACT_SWELL_SHARE: f64 = 0.12;
/// Linear emissive colour of a puff: hot dust.
pub const IMPACT_EMISSIVE: [f32; 3] = [1.0, 0.33, 0.04];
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

/// The two lines a tracer is drawn with: a wide dim glow under a thin bright core, sRGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TracerLook {
    /// The glow's colour.
    pub glow_rgb: [u8; 3],
    /// The core's colour.
    pub core_rgb: [u8; 3],
}

impl TracerLook {
    /// The streak of every projectile of a launcher that names no ammunition of its own: a
    /// warm white core over an orange glow, as every projectile drew before rounds had
    /// tracers of their own.
    pub const DEFAULT: TracerLook = TracerLook {
        glow_rgb: TRACER_GLOW_RGB,
        core_rgb: TRACER_CORE_RGB,
    };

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
        }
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

/// Where a projectile hit: a puff that swells and shrinks away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impact {
    /// The point hit, world metres.
    pub point: [f64; 3],
    /// The surface's outward normal there (the puff rises off the surface along it).
    pub normal: [f64; 3],
    /// Seconds since the hit; at [`IMPACT_LIFE_S`] the puff is gone.
    pub age_s: f64,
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
    /// The recent impacts.
    pub impacts: Vec<Impact>,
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

fn alpha_byte(alpha: f64) -> u8 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The segments of a tracer: a wide dim glow under a thin bright core, in its look. A
/// tracer with a non-finite end is left out.
pub fn tracer_segments(t: &Tracer) -> Vec<Segment> {
    let finite = t.from.iter().chain(&t.to).all(|v| v.is_finite());
    if !finite {
        return Vec::new();
    }
    let age = if t.age_s.is_finite() {
        t.age_s.max(0.0)
    } else {
        0.0
    };
    let alpha = 1.0 - (1.0 - TRACER_MIN_ALPHA) * (age / TRACER_DIM_S).min(1.0);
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

/// The puff of an impact as (centre, radius): it swells fast to [`IMPACT_RADIUS_M`], then
/// shrinks to nothing at [`IMPACT_LIFE_S`]. `None` when it is over, not yet born or not finite.
pub fn impact_puff(i: &Impact) -> Option<([f64; 3], f64)> {
    let finite = i
        .point
        .iter()
        .chain(&i.normal)
        .chain(std::iter::once(&i.age_s))
        .all(|v| v.is_finite());
    if !finite || i.age_s < 0.0 || i.age_s >= IMPACT_LIFE_S {
        return None;
    }
    let swell = IMPACT_SWELL_SHARE * IMPACT_LIFE_S;
    let share = if i.age_s < swell {
        i.age_s / swell
    } else {
        1.0 - (i.age_s - swell) / (IMPACT_LIFE_S - swell)
    };
    let radius = IMPACT_RADIUS_M * share;
    let normal = DVec3::from_array(i.normal).normalize_or_zero();
    // The puff sits a little off the surface, so half of it is not buried.
    let centre = DVec3::from_array(i.point) + normal * (radius * 0.5);
    Some((centre.to_array(), radius))
}

/// The model matrix of a puff: a unit sphere scaled to `radius` at `centre`.
pub fn puff_matrix(centre: [f64; 3], radius: f64) -> glam::Mat4 {
    DMat4::from_scale_rotation_translation(
        DVec3::splat(radius * 2.0),
        gamecraft_math::DQuat::IDENTITY,
        DVec3::from_array(centre),
    )
    .as_mat4()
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
