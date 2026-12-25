//! What plays on the renderer's models between frames, as plain data on the clock the
//! pictures are drawn with: clips started by an event (a shot, a reload, a trigger pulled on
//! an empty magazine, a change of fire mode) or played by name, the recoil that follows a
//! shot, and muzzle flashes.
//! The host hands the moments over ([`crate::WorldRenderer::shot`], [`crate::WorldRenderer::play`]);
//! nothing here reads a clock, so a film made of pictures at given times and a live frame at
//! the same time show the same thing. All of it is forgotten with the world it belonged to.
//!
//! A play of what a launcher did is fitted to the simulation's numbers ([`Cycle`], [`fit`]):
//! the clip is sped up to end when the simulation says the cycle ends, never slowed, so the
//! pose at a time is a function of the clip, the event's tick, the launcher's data and the
//! clock alone (`docs/design/clips.md`).
//!
//! The same rules as VisionCraft's playback (`visioncraft-core`, MIT): a play and a flash
//! start at a time given in `f64` seconds, a flash lives one or two frames whatever the frame
//! rate, and both are capped.

use crate::keyframes::Trs;
use crate::{keyframes, model};
use gamecraft_world::{EntityId, FireMode};

/// Plays kept at once, over every entity and clip: a play past the cap is refused.
pub const MAX_PLAYS: usize = 256;
/// Flashes that show at once; one more is refused until the earliest ends.
pub const MAX_FLASHES: usize = 16;
/// Flashes kept with their start, over: the one that ends earliest goes first.
pub const MAX_STORED_FLASHES: usize = 256;
/// How long a flash shows: two frames at 60 a second, whatever the frame rate (a slower one
/// shows it in one frame, never none within that time).
pub const FLASH_LIFE_S: f64 = 2.0 / 60.0;

/// The clip a play plays: one of the file's by name, or what a launcher did, which is a clip
/// of the file by the agreed naming ([`Clip::name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clip {
    /// The clip of this name, as the file names it.
    Named(String),
    /// What a launcher did ([`Shot`]): chosen per model, so a model with `reload_empty` plays
    /// that for a reload and one without plays `reload`.
    Of(Shot),
}

impl Clip {
    /// The clip of this name, as the file names it.
    pub fn named(name: impl Into<String>) -> Clip {
        Clip::Named(name.into())
    }

    /// What a launcher did.
    pub fn of(shot: Shot) -> Clip {
        Clip::Of(shot)
    }

    /// The clip of a change of fire mode, `selector_<mode>` (`selector_semi`,
    /// `selector_auto`): what [`Shot::Selector`] plays ([`Clip::of`]). The simulation reports
    /// the change of a launcher that declares a selector lever with a state of the new mode
    /// (`gamecraft_sim::Fired::SELECTOR`); a host that knows of another change plays it by
    /// this name.
    pub fn selector(mode: &str) -> Clip {
        Clip::Named(format!("selector_{mode}"))
    }

    /// The name of the clip in a model, `has` saying which clips it has: `fire` for a shot
    /// and `dry` for a pull on an empty magazine, whatever the model has; for a reload
    /// `reload_empty` when the model has it (the magazine ran empty: the only reload the
    /// simulation reports) and else `reload`; `selector_<mode>` for a change of fire mode, a
    /// model without it plays nothing and the lever is simply where its state holds it. A
    /// model without the clip the name gives plays nothing. A clip by name is taken as named.
    pub fn name(&self, has: impl Fn(&str) -> bool) -> &str {
        match self {
            Clip::Named(name) => name,
            Clip::Of(Shot::Fire) => "fire",
            Clip::Of(Shot::Dry) => "dry",
            Clip::Of(Shot::Selector(mode)) => match mode {
                FireMode::Safe => "selector_safe",
                FireMode::Semi => "selector_semi",
                FireMode::Burst => "selector_burst",
                FireMode::Auto => "selector_auto",
            },
            Clip::Of(Shot::Reload) => {
                if has("reload_empty") {
                    "reload_empty"
                } else {
                    "reload"
                }
            }
        }
    }
}

/// A launcher's numbers as the simulation keeps them, for the fit rule ([`fit`]): what a shot
/// cycle and a reload take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    /// Seconds between two shots while firing is held (`rate_s`).
    pub rate_s: f64,
    /// Seconds a reload takes (`reload_s`).
    pub reload_s: f64,
}

impl Cycle {
    /// From the launcher component.
    pub fn of(launcher: &gamecraft_world::Launcher) -> Cycle {
        Cycle {
            rate_s: launcher.rate_s,
            reload_s: launcher.reload_s,
        }
    }
}

/// How a clip runs in a play: the fit rule's answer for one clip and one duration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Seconds the play takes on the clock from its start: the simulation's duration when
    /// the play has one, else the clip's own.
    pub played_s: f64,
    /// Seconds of clip a second of the clock runs: 1, or more when the clip is longer than
    /// the simulation's duration. Never under 1: a clip is never played slower than authored.
    pub rate: f64,
}

/// The fit rule. With `fit_s`, the simulation's duration of what started the play, a clip of
/// `authored_s` longer than it is sped up to end with it: a 0.12 s `fire` on a launcher of
/// `rate_s` 0.075 runs 1.6 times as fast and is over at 0.075 s; a 3.0 s `reload` on
/// `reload_s` 2.4 ends at 2.4 s, and the pose at 1.2 s is the authored pose at 1.5 s. A clip
/// shorter than the duration plays as authored and holds its last key until the duration is
/// over (a cycle's last key is its rest pose). Without a duration, or with one that is not a
/// positive finite number, the clip plays as authored.
pub fn fit(authored_s: f64, fit_s: Option<f64>) -> Fit {
    let authored = if authored_s.is_finite() && authored_s > 0.0 {
        authored_s
    } else {
        0.0
    };
    let Some(duration) = fit_s.filter(|d| d.is_finite() && *d > 0.0) else {
        return Fit {
            played_s: authored,
            rate: 1.0,
        };
    };
    Fit {
        played_s: duration,
        rate: if authored > duration {
            authored / duration
        } else {
            1.0
        },
    }
}

impl Fit {
    /// The time into the clip `since` seconds after the play started; the keys' end holds
    /// past the clip (the last key's).
    pub fn clip_time(self, since: f64) -> f64 {
        since * self.rate
    }

    /// Whether the play is over at `since`: from the end of its duration on.
    pub fn over(self, since: f64) -> bool {
        since.is_finite() && since >= self.played_s
    }
}

/// A clip playing on an entity's models from a moment on the clock: every model of the entity
/// (its own and its attachments) that has a clip of this name plays it, its other copies
/// elsewhere at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub entity: EntityId,
    /// The clip, by name or as the event that started the play.
    pub clip: Clip,
    /// Seconds on the clock when the clip started: the tick of the event, never "now".
    pub start_s: f64,
    /// The simulation's duration of what started the play, seconds ([`fit`]): a shot's
    /// `rate_s`, a reload's `reload_s`. `None` (and for any clip by name): as authored.
    pub fit_s: Option<f64>,
    pub looped: bool,
}

/// A muzzle flash: a light and a glowing quad at `position` from `start_s` for
/// [`FLASH_LIFE_S`].
#[derive(Clone, Debug, PartialEq)]
pub struct Flash {
    /// Seconds on the clock when the flash started.
    pub start_s: f64,
    /// The muzzle, world metres.
    pub position: [f32; 3],
    /// The light's colour, linear; warm, as gunpowder burns.
    pub color: [f32; 3],
    /// The light's luminous flux, lumens.
    pub lumens: f32,
    /// How far the light reaches, metres.
    pub range_m: f32,
    /// The glowing quad's width, metres.
    pub size_m: f32,
    /// What fired it. The flash of a weapon a character holds shows at the weapon's muzzle,
    /// wherever it is drawn, and not at `position` (where the simulation's muzzle is, at the
    /// character's eye); with no muzzle known, and for anything but a character, at
    /// `position`. Through the eyes of the one that fired its quad is small
    /// ([`Self::quad_m`]), and with no muzzle known only its light shows.
    pub held: Option<EntityId>,
    /// The mount of the seat that character sits on fired it, not the weapon it holds: the
    /// flash stays at `position`, the mount's muzzle, small as the held weapon's is.
    pub mount: bool,
    /// How far the quad is turned about the line to the eye, radians ([`Self::of_shot`]).
    pub turn_rad: f32,
}

impl Flash {
    /// A muzzle flash of the engine's own at `position`, started at `start_s`.
    pub fn muzzle(start_s: f64, position: [f64; 3]) -> Flash {
        Flash {
            start_s,
            position: position.map(|v| v as f32),
            color: FLASH_COLOR,
            lumens: FLASH_LUMENS,
            range_m: FLASH_RANGE_M,
            size_m: FLASH_SIZE_M,
            held: None,
            mount: false,
            turn_rad: 0.0,
        }
    }

    /// The flash of a shot of `entity`: turned any way and [`FLASH_SIZE_SHARES`] of its width,
    /// both drawn from the shot's tick and who fired it, so that the shots of a burst do not
    /// show one star, and one shot shows the same star in every picture.
    pub fn of_shot(mut self, entity: EntityId) -> Flash {
        let tick = (self.start_s / gamecraft_sim::DT).round() as u64;
        let mut rng = gamecraft_math::Rng::new(tick).fork(entity.0);
        self.turn_rad = rng.range(0.0, core::f64::consts::TAU) as f32;
        let (least, most) = FLASH_SIZE_SHARES;
        self.size_m *= rng.range(least, most) as f32;
        self
    }

    /// Whether the flash shows in a picture at `t`: from its start for [`FLASH_LIFE_S`],
    /// counted in frames of a sixtieth of a second (so a frame exactly two of them later never
    /// shows it, whatever the rounding of the clock).
    pub fn shows_at(&self, t: f64) -> bool {
        if !(t.is_finite() && self.start_s.is_finite() && t >= self.start_s) {
            return false;
        }
        let frame = ((t - self.start_s) * 60.0 + 1e-6).floor();
        (0.0..2.0).contains(&frame)
    }

    /// The width of the flash's glowing quad in a picture: its own `size_m` (the engine's,
    /// 0.45 m) for every flash but the held weapon's own ([`Self::held`], `own`), which the
    /// eye sees from behind however many centimetres ahead its muzzle is: that one spans what
    /// the engine's quad spans at [`FLASH_HELD_DISTANCE_M`]. `distance_m` is how far that
    /// muzzle is from the eye; `None` when it is not known or not finite, and then no quad is
    /// drawn at all (the light still is).
    pub fn quad_m(&self, own: bool, distance_m: f32) -> Option<f32> {
        if !own {
            return Some(self.size_m);
        }
        if !(distance_m.is_finite() && distance_m > 0.0) {
            return None;
        }
        Some(self.size_m * (distance_m / FLASH_HELD_DISTANCE_M).min(1.0))
    }
}

// ------------------------------------------------------------------------- looping clips and blends

/// How long a play blends in over what shows under it on the same node ([`nodes`]), unless
/// the clip's `extras.gamecraft.blend_s` says: 0.15 s, nine frames at sixty a second, long
/// enough to hide a jump and short enough to keep a shot's clip crisp. An **estimate**, to be
/// matched by a play test.
pub const BLEND_S: f64 = 0.15;
/// The longest blend a clip may name (`blend_s`): a longer one is cut to it.
pub const MAX_BLEND_S: f64 = 10.0;
/// How many plays are folded into one node's pose, at the most: what is deeper is shown
/// unblended from there up.
pub const MAX_LAYERS: usize = 16;

/// One clip as it plays on a model's nodes: a play of the renderer's list resolved to a clip
/// of the model ([`NodePlay::of`]), or the clip the model autoplays
/// ([`NodePlay::autoplay`]). Plain numbers on the clock the picture is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodePlay<'a> {
    /// The model's clip.
    pub clip: &'a keyframes::Clip,
    /// Seconds on the clock when the play started: the tick of its event, never "now".
    pub start_s: f64,
    /// The fit rule's answer for the clip and the play's duration ([`fit`]).
    pub fit: Fit,
    /// Whether it starts over at its end: the host's word, or the file's where the play is as
    /// authored.
    pub looped: bool,
    /// Seconds it blends in over ([`NodeClipPlay::blend_s`], [`BLEND_S`]).
    pub blend_s: f64,
}

impl<'a> NodePlay<'a> {
    /// The play `play` of the model's clip `clip` (an index into [`model::Animation::clips`]),
    /// fitted to the play's duration. It loops by the host's word (`Play::looped`), or by the
    /// file's (`extras.gamecraft.loop`) where the play is as authored: a play fitted to the
    /// simulation's numbers ends with them, whatever the file says.
    pub fn of(animation: &'a model::Animation, clip: usize, play: &Play) -> NodePlay<'a> {
        let said = animation.play_of(clip);
        let fit = fit(
            animation
                .clips
                .get(clip)
                .map_or(0.0, |c| f64::from(c.duration)),
            play.fit_s,
        );
        NodePlay {
            clip: animation.clips.get(clip).unwrap_or(&EMPTY_CLIP),
            start_s: play.start_s,
            fit,
            looped: play.looped || (said.looped && play.fit_s.is_none()),
            blend_s: f64::from(said.blend_s),
        }
    }

    /// The clip the model autoplays ([`model::Animation::autoplay`]), from the start of the
    /// clock: looping by the file's word, blending over its own time. `None` for a model that
    /// autoplays nothing.
    pub fn autoplay(animation: &'a model::Animation) -> Option<NodePlay<'a>> {
        let index = animation.autoplay?;
        let said = animation.play_of(index);
        let clip = animation.clips.get(index)?;
        Some(NodePlay {
            clip,
            start_s: 0.0,
            fit: fit(f64::from(clip.duration), None),
            looped: said.looped,
            blend_s: f64::from(said.blend_s),
        })
    }

    /// Seconds of clip `since` seconds after the play started; the keys' end holds past the
    /// clip, unless it loops.
    pub fn clip_time(&self, since: f64) -> f64 {
        self.fit.clip_time(since)
    }

    /// When the play ends on the clock, seconds: its start and its duration. A looping play
    /// never does, but says it here all the same.
    pub fn end(&self) -> f64 {
        self.start_s + self.fit.played_s
    }

    /// Whether the play has started at `t`: both times finite, and `t` at or past the start.
    pub fn started(&self, t: f64) -> bool {
        t.is_finite() && self.start_s.is_finite() && t >= self.start_s
    }

    /// Whether the play shows at `t` on its own: started, and looping or not over
    /// ([`Fit::over`]).
    pub fn live(&self, t: f64) -> bool {
        self.started(t) && (self.looped || !self.fit.over(t - self.start_s))
    }

    /// The local transform of `node` of `rig` at `t` under this play alone.
    fn sample(&self, rig: &keyframes::Rig, node: usize, t: f64) -> Trs {
        keyframes::sample_node(
            rig,
            self.clip,
            self.clip_time(t - self.start_s),
            self.looped,
            node,
        )
    }

    /// Whether the clip keys `node`.
    fn keys(&self, node: usize) -> bool {
        self.clip.channels.iter().any(|c| c.node == node)
    }

    /// Whether this clip and `other`'s key a node in common.
    fn overlaps(&self, other: &NodePlay) -> bool {
        self.clip.channels.iter().any(|c| other.keys(c.node))
    }
}

/// A clip with nothing in it, for a play whose index names no clip of the model.
static EMPTY_CLIP: keyframes::Clip = keyframes::Clip {
    name: String::new(),
    duration: 0.0,
    channels: Vec::new(),
};

/// The local transform of every node of `rig` at `t` under `plays`, whatever order they are
/// in: a node no play keys keeps its rest transform. The plays that started by `t` are
/// stacked on each node they key, oldest first; the newest that shows (looping, or not over)
/// owns the node, and blends in over its [`NodePlay::blend_s`] from the pose that showed
/// just before it took over:
///
/// - a clip that **starts while another shows the node** blends from that play's pose at
///   the start (kept where it was), so the node does not jump: a clip starting over nothing
///   shows from its first key, as clips are authored from the rest pose;
/// - when a play **ends while a loop shows under it**, the loop takes over from the play's
///   last pose with its own blend, so the sails do not snap back into step;
/// - a play that ends with nothing under it is not an owner: the node is at rest, as it was
///   when the play was forgotten ([`wanted`]).
///
/// Each pose a blend starts from is itself the stack below, folded at that instant, so two
/// clips starting at one instant stack in order, at most [`MAX_LAYERS`] deep. A time that is
/// not a number, or a play that never started, shows nothing. The translation is on the
/// line, the rotation along the short arc, with the engine's portable maths
/// ([`crate::pose::blend_trs`]): the same plays at the same time give the same bits.
pub fn nodes(rig: &keyframes::Rig, plays: &[NodePlay], t: f64) -> Vec<Trs> {
    let mut out = rig.rest.clone();
    if !t.is_finite() {
        return out;
    }
    // What started, oldest first (two at one instant in the order of the list).
    let mut order: Vec<&NodePlay> = plays.iter().filter(|p| p.started(t)).collect();
    order.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
    let mut keyed: Vec<usize> = order
        .iter()
        .flat_map(|p| p.clip.channels.iter().map(|c| c.node))
        .collect();
    keyed.sort_unstable();
    keyed.dedup();
    let mut layers = Vec::new();
    for node in keyed {
        layers.clear();
        layers.extend(order.iter().filter(|p| p.keys(node)).copied());
        if let Some(trs) = out.get_mut(node) {
            *trs = folded(rig, node, &layers, t, MAX_LAYERS);
        }
    }
    out
}

/// Whether a blend is under way at weight `w` (how far the clock is into it): from the
/// instant of the take-over, where the pose that showed is kept, to before its end. A weight
/// that is not a number (a blend of no seconds) is none.
fn blending(w: f64) -> bool {
    (0.0..1.0).contains(&w)
}

/// The transform of `node` at `t` under the plays `layers`, which all started by `t` and are
/// oldest first ([`nodes`]). [`MAX_LAYERS`] folds deep, then a play shows unblended.
fn folded(rig: &keyframes::Rig, node: usize, layers: &[&NodePlay], t: f64, depth: usize) -> Trs {
    let rest = || match rig.rest.get(node) {
        Some(r) if r.is_finite() => *r,
        _ => Trs::IDENTITY,
    };
    // Everything ended, with nothing showing under it: the node is at rest.
    let Some(at) = layers.iter().rposition(|p| p.live(t)) else {
        return rest();
    };
    let Some(owner) = layers.get(at).copied() else {
        return rest();
    };
    // The instant the owner took over: its own start, or the end of the newest play above it
    // that ended by now (it owned the node until then).
    let above = layers.get(at + 1..).unwrap_or(&[]);
    let (mut since, mut newest) = (owner.start_s, None);
    for (k, p) in above.iter().enumerate() {
        if p.end() <= t && p.end() >= since {
            since = p.end();
            newest = Some(k);
        }
    }
    let own = || owner.sample(rig, node, t);
    // A blend of no seconds, one that is over, or a stack too deep: the owner's own pose.
    let w = (t - since) / owner.blend_s;
    if !blending(w) || depth == 0 {
        return own();
    }
    let from = match newest {
        // The owner started over the stack below it: the pose that showed at its start.
        None if at == 0 => return own(),
        None => folded(rig, node, layers.get(..at).unwrap_or(&[]), since, depth - 1),
        // The play above ended at `since`: what it showed at its end.
        Some(k) => shown(rig, node, layers, at + 1 + k, since, depth - 1),
    };
    crate::pose::blend_trs(&from, &own(), w as f32)
}

/// What the play `layers[j]` showed of `node` at `at`, while it was showing (its start or
/// later): its own pose, blended in over the stack below it as it was at its start.
fn shown(
    rig: &keyframes::Rig,
    node: usize,
    layers: &[&NodePlay],
    j: usize,
    at: f64,
    depth: usize,
) -> Trs {
    let Some(play) = layers.get(j).copied() else {
        return Trs::IDENTITY;
    };
    let own = || play.sample(rig, node, at);
    let w = (at - play.start_s) / play.blend_s;
    if !blending(w) || depth == 0 || j == 0 {
        return own();
    }
    let from = folded(
        rig,
        node,
        layers.get(..j).unwrap_or(&[]),
        play.start_s,
        depth - 1,
    );
    crate::pose::blend_trs(&from, &own(), w as f32)
}

/// Whether the play `i` of `plays` is still wanted at `t`, in any order: it has not started;
/// it shows ([`NodePlay::live`]); or it ended, and a play that started before it shows under
/// it on a node they both key, within that play's blend of the end, which folds from this
/// play's last pose ([`nodes`]). A play that ended any other way is forgotten, as one whose
/// model has no clip is; at a time that is not a number nothing is wanted. `false` for an
/// index that is no play.
pub fn wanted(plays: &[NodePlay], i: usize, t: f64) -> bool {
    if !t.is_finite() {
        return false;
    }
    let Some(p) = plays.get(i) else {
        return false;
    };
    if !p.started(t) {
        return p.start_s.is_finite();
    }
    if p.live(t) {
        return true;
    }
    let ended = p.end();
    plays.iter().enumerate().any(|(j, q)| {
        j != i
            && (q.start_s < p.start_s || (q.start_s == p.start_s && j < i))
            && q.live(t)
            && t - ended < q.blend_s
            && p.overlaps(q)
    })
}

/// The colour, flux, reach and width of a muzzle flash.
pub const FLASH_COLOR: [f32; 3] = [1.0, 0.72, 0.36];
pub const FLASH_LUMENS: f32 = 6_000.0;
pub const FLASH_RANGE_M: f32 = 12.0;
pub const FLASH_SIZE_M: f32 = 0.45;
/// The least and the most of [`FLASH_SIZE_M`] a shot's flash is wide ([`Flash::of_shot`]).
pub const FLASH_SIZE_SHARES: (f64, f64) = (0.85, 1.1);
/// The side of a muzzle flash's image, pixels ([`flash_image`]).
pub const FLASH_IMAGE_PX: u32 = 64;

/// The image a muzzle flash's quad shows (since 2026-12-22, request 113: before it, a plain
/// square): a white-hot body that cools to orange at its rim, four long tongues of flame
/// towards the quad's sides and four short ones between them, clear outside it and so in the
/// quad's corners.
/// RGBA8 in sRGB, rows top to bottom, [`FLASH_IMAGE_PX`] square; its colour is what the flash
/// emits (times the flash's own colour and strength) and its alpha what it covers.
pub fn flash_image() -> Vec<u8> {
    use gamecraft_math::Portable;
    let n = FLASH_IMAGE_PX as usize;
    let to_byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut pixels = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (
                (x as f64 + 0.5) / n as f64 * 2.0 - 1.0,
                (y as f64 + 0.5) / n as f64 * 2.0 - 1.0,
            );
            let r2 = u * u + v * v;
            let r = r2.sqrt();
            // How near the direction is to the quad's sides (|cos 2θ|) and to its diagonals
            // (|sin 2θ|), sharpened into tongues.
            let (side, diagonal) = if r2 > 0.0 {
                (
                    ((u * u - v * v) / r2).abs().ppowf(12.0),
                    ((2.0 * u * v) / r2).abs().ppowf(12.0),
                )
            } else {
                (1.0, 1.0)
            };
            // How far the flame reaches this way, and how deep inside its edge the pixel is, as
            // a share of that: 0 at the edge and outside it.
            let reach = 0.58 + 0.38 * side + 0.2 * diagonal;
            let depth = (1.0 - r / reach).max(0.0);
            // White inside, cooling to the orange of burning powder in the rim.
            let heat = (depth / 0.3).min(1.0);
            let rgb = [1.0, 0.4 + 0.6 * heat, 0.02 + 0.98 * heat * heat]
                .map(|c: f64| to_byte(c.ppowf(1.0 / 2.2)));
            pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], to_byte(depth / 0.1)]);
        }
    }
    pixels
}

/// How far away the flash of the held weapon looks, metres: seen from behind, its quad spans
/// what [`FLASH_SIZE_M`] spans at this distance (6 degrees), so it is a small flash at the
/// muzzle and not a square in the eye.
pub const FLASH_HELD_DISTANCE_M: f32 = 4.0;

/// How far a shot kicks what fired it: the muzzle rises this many degrees and the weapon
/// slides back this many metres, at the top of the kick.
pub const RECOIL_PITCH_DEG: f64 = 2.0;
pub const RECOIL_BACK_M: f64 = 0.05;
/// The spring a kick returns on: its frequency and damping (an under-damped spring, so the
/// weapon settles with a small dip the other way).
const RECOIL_HZ: f64 = 8.0;
const RECOIL_DAMPING: f64 = 0.5;
/// After this the kick is nothing, exactly.
pub const RECOIL_END_S: f64 = 0.5;
/// The kick's rise, seconds: its top is at this share of the first half-period.
fn recoil_shape() -> (f64, f64) {
    let omega = core::f64::consts::TAU * RECOIL_HZ;
    (
        RECOIL_DAMPING * omega,
        omega * (1.0 - RECOIL_DAMPING * RECOIL_DAMPING).sqrt(),
    )
}

/// The kick `tau` seconds after a shot, as a share of its top: 0 before the shot and from
/// [`RECOIL_END_S`] on, 1 at the top, negative for the dip the spring makes on its way back.
pub fn recoil_share(tau_s: f64) -> f64 {
    if !(tau_s.is_finite() && (0.0..RECOIL_END_S).contains(&tau_s)) {
        return 0.0;
    }
    let (decay, damped) = recoil_shape();
    let top_tau = (damped / decay).atan() / damped;
    let top = (-decay * top_tau).exp() * (damped * top_tau).sin();
    let share = (-decay * tau_s).exp() * (damped * tau_s).sin() / top;
    // Numerical noise past the end is cut short: a share under a thousandth is nothing.
    if share.abs() < 1e-3 { 0.0 } else { share }
}

/// Where a shot `tau_s` seconds old holds what fired it: the muzzle up by so many degrees
/// and the weapon back by so many metres, in its own frame.
pub fn recoil_offset(tau_s: f64) -> (f64, f64) {
    let share = recoil_share(tau_s);
    (RECOIL_PITCH_DEG * share, RECOIL_BACK_M * share)
}

/// What a launcher did when it fired, as the picture takes it: the event a weapon's clip is
/// chosen for ([`Clip::name`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shot {
    /// A projectile left the muzzle: the clip `fire`, a kick and a muzzle flash.
    Fire,
    /// The magazine ran empty and is refilled: the clip `reload_empty`, else `reload`.
    Reload,
    /// The trigger was pulled on an empty magazine: the clip `dry`.
    Dry,
    /// The selector lever moved to a fire mode: the clip `selector_<mode>`, as authored. No
    /// flash and no kick.
    Selector(FireMode),
}

impl Shot {
    /// The duration the clip is fitted to for a launcher of `cycle` ([`Cycle`]): a shot's
    /// cycle `rate_s`, a reload's `reload_s`; nothing for a dry pull or a change of fire mode,
    /// which the simulation takes no time over; nothing without a launcher's numbers.
    pub fn fit(self, cycle: Option<Cycle>) -> Option<f64> {
        let cycle = cycle?;
        match self {
            Self::Fire => Some(cycle.rate_s),
            Self::Reload => Some(cycle.reload_s),
            Self::Dry | Self::Selector(_) => None,
        }
    }
}

/// What a picture shows of the shots a host handed it ([`Playback::shots_drawn`]): how many
/// flashes show, how many kicks hold what fired, and how many clips play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShotsDrawn {
    /// The muzzle flashes that show at the picture's time.
    pub flashes: usize,
    /// The kicks that hold what fired at the picture's time (a kick is nothing from half a
    /// second on).
    pub kicks: usize,
    /// The plays of what a launcher did that are not over at the picture's time, on a model
    /// that has the clip.
    pub clips: usize,
}

/// A shot's kick on an entity, from a moment on the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recoil {
    pub entity: EntityId,
    pub start_s: f64,
    /// The mount of the seat the entity sits on fired: the shot springs the entity's view
    /// ([`Playback::recoil_deg`]) and leaves the weapon in its hands where it is.
    pub mount: bool,
}

/// The plays, flashes and kicks the frame is drawn with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playback {
    plays: Vec<Play>,
    flashes: Vec<Flash>,
    recoils: Vec<Recoil>,
}

impl Playback {
    /// Starts `play` in place of the entity's play of the same clip. `false` when
    /// [`MAX_PLAYS`] play already and none is replaced.
    pub fn play(&mut self, play: Play) -> bool {
        match self
            .plays
            .iter()
            .position(|p| p.entity == play.entity && p.clip == play.clip)
        {
            Some(at) => {
                if let Some(slot) = self.plays.get_mut(at) {
                    *slot = play;
                }
                true
            }
            None if self.plays.len() < MAX_PLAYS => {
                self.plays.push(play);
                true
            }
            None => false,
        }
    }

    /// Adds `flash`. `false` while [`MAX_FLASHES`] flash at the same time. A flash that is
    /// kept already changes nothing and is not kept twice: a host may hand the same shots
    /// over with every picture ([`WorldRenderer::shot`]).
    pub fn flash(&mut self, flash: Flash) -> bool {
        if self.flashes.contains(&flash) {
            return true;
        }
        if self
            .flashes
            .iter()
            .filter(|f| f.shows_at(flash.start_s))
            .count()
            >= MAX_FLASHES
        {
            return false;
        }
        self.flashes.push(flash);
        // The oldest by end goes when more than the cap are kept.
        if self.flashes.len() > MAX_STORED_FLASHES {
            let earliest = self
                .flashes
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.start_s.total_cmp(&b.start_s))
                .map_or(0, |(i, _)| i);
            self.flashes.remove(earliest);
        }
        true
    }

    /// A shot of `entity` at `start_s` kicks it, in place of its earlier kicks: the latest
    /// shot of an entity is the one that kicks. The same shot again changes nothing (a host
    /// hands the same shots over with every picture).
    pub fn recoil(&mut self, entity: EntityId, start_s: f64) {
        self.kick(entity, start_s, false);
    }

    /// [`Self::recoil`] by the shot of the mount `entity` serves ([`Recoil::mount`]).
    pub fn mount_recoil(&mut self, entity: EntityId, start_s: f64) {
        self.kick(entity, start_s, true);
    }

    fn kick(&mut self, entity: EntityId, start_s: f64, mount: bool) {
        self.recoils
            .retain(|r| !(r.entity == entity && r.start_s <= start_s));
        self.recoils.push(Recoil {
            entity,
            start_s,
            mount,
        });
    }

    pub fn plays(&self) -> &[Play] {
        &self.plays
    }

    pub fn flashes(&self) -> &[Flash] {
        &self.flashes
    }

    /// Forgets what ended before `t`: the plays `ended` says are over, the flashes and the
    /// kicks. Returns how many plays went.
    pub fn forget(&mut self, t: f64, ended: impl Fn(&Play) -> bool) -> usize {
        let before = self.plays.len();
        self.plays
            .retain(|p| !(t.is_finite() && p.start_s.is_finite() && ended(p)));
        self.flashes
            .retain(|f| !(t.is_finite() && f.start_s.is_finite() && t - f.start_s >= FLASH_LIFE_S));
        self.recoils
            .retain(|r| !(t.is_finite() && r.start_s.is_finite() && t - r.start_s >= RECOIL_END_S));
        before - self.plays.len()
    }

    /// Forgets play `i` of [`Self::plays`]: one whose every clip is over.
    pub fn remove_play(&mut self, i: usize) {
        if i < self.plays.len() {
            let _ = self.plays.remove(i);
        }
    }

    /// The kicks of what the entities hold or are, the latest shot of each: a mount's shot
    /// ([`Recoil::mount`]) kicks nothing of its gunner's.
    pub fn recoils(&self) -> impl Iterator<Item = &Recoil> {
        self.recoils.iter().filter(|r| !r.mount)
    }

    /// Forgets everything: a world closed or another opened starts with nothing playing.
    pub fn clear(&mut self) {
        self.plays.clear();
        self.flashes.clear();
        self.recoils.clear();
    }

    /// What a picture at `t` shows of the shots it was told: the flashes that show
    /// ([`Flash::shows_at`]), the kicks that hold what fired (an offset that is not nothing)
    /// and the plays of what a launcher did that are not over: a play fitted to a duration is
    /// over from its end on, one as authored until the pose forgets it. A time that is no
    /// number shows none.
    pub fn shots_drawn(&self, t: f64) -> ShotsDrawn {
        if !t.is_finite() {
            return ShotsDrawn::default();
        }
        ShotsDrawn {
            flashes: self.flashes.iter().filter(|f| f.shows_at(t)).count(),
            kicks: self
                .recoils()
                .filter(|r| r.start_s.is_finite() && recoil_offset(t - r.start_s) != (0.0, 0.0))
                .count(),
            clips: self
                .plays
                .iter()
                .filter(|p| {
                    matches!(p.clip, Clip::Of(_)) && p.start_s.is_finite() && t >= p.start_s
                })
                .filter(|p| {
                    p.fit_s
                        .filter(|fit_s| fit_s.is_finite() && *fit_s > 0.0)
                        .is_none_or(|fit_s| t - p.start_s < fit_s)
                })
                .count(),
        }
    }

    /// How many degrees up the kick of `entity`'s latest shot holds the camera at `t`, its
    /// own or that of the mount it serves.
    pub fn recoil_deg(&self, entity: EntityId, t: f64) -> f64 {
        self.recoils
            .iter()
            .filter(|r| r.entity == entity)
            .map(|r| recoil_offset(t - r.start_s).0)
            .sum()
    }

    /// Where the shots of `entity` hold what fired them at `t`: the muzzle up by so many
    /// degrees and the weapon back by so many metres, in its own frame, every shot of it
    /// summed.
    pub fn recoil_of(&self, entity: EntityId, t: f64) -> (f64, f64) {
        self.recoils()
            .filter(|r| r.entity == entity)
            .map(|r| recoil_offset(t - r.start_s))
            .fold((0.0, 0.0), |(a, b), (c, d)| (a + c, b + d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: EntityId = EntityId(7);

    /// A kick rises to its top within 30 ms, comes back through rest, dips a little the other
    /// way and is nothing half a second on; it never passes its top.
    #[test]
    fn a_kick_springs_back_to_rest() {
        assert_eq!(recoil_offset(-0.01), (0.0, 0.0), "before the shot");
        assert_eq!(recoil_offset(0.0), (0.0, 0.0));
        let top = (0..1000)
            .map(|i| recoil_offset(i as f64 * 0.001))
            .map(|(pitch, _)| pitch)
            .fold(0.0, f64::max);
        assert!(
            (top - RECOIL_PITCH_DEG).abs() < 0.01 * RECOIL_PITCH_DEG,
            "{top}"
        );
        let at = |tau: f64| recoil_offset(tau).0;
        assert!(at(0.02) > 0.9 * RECOIL_PITCH_DEG && at(0.004) < 0.5 * RECOIL_PITCH_DEG);
        assert!(
            at(0.0721).abs() < 0.05 * RECOIL_PITCH_DEG,
            "back through rest: {}",
            at(0.0721)
        );
        assert!(at(0.0962) < -0.05 * RECOIL_PITCH_DEG && at(0.0962) > -0.3 * RECOIL_PITCH_DEG);
        assert_eq!(at(RECOIL_END_S), 0.0);
        assert_eq!(at(10.0), 0.0);
        assert_eq!(recoil_offset(f64::NAN), (0.0, 0.0));
        for i in 0..1000 {
            let (pitch, back) = recoil_offset(i as f64 * 0.001);
            assert!(pitch.abs() <= RECOIL_PITCH_DEG && back.abs() <= RECOIL_BACK_M);
        }
    }

    /// A flash shows for two frames at 60 a second, one at 30, and never before it starts;
    /// 16 show at once, and the oldest end is dropped past 256 kept.
    #[test]
    fn the_same_flash_and_kick_twice_are_one() {
        let mut p = Playback::default();
        assert!(p.flash(Flash::muzzle(10.0, [1.0; 3])));
        assert!(p.flash(Flash::muzzle(10.0, [1.0; 3])));
        assert_eq!(p.flashes().len(), 1);
        // Another place is another flash.
        assert!(p.flash(Flash::muzzle(10.0, [2.0; 3])));
        assert_eq!(p.flashes().len(), 2);
        p.recoil(EntityId(1), 10.0);
        p.recoil(EntityId(1), 10.0);
        assert_eq!(p.recoils().count(), 1, "the same shot kicks once");
        p.recoil(EntityId(1), 10.1);
        assert_eq!(p.recoils().count(), 1, "the latest shot of an entity");
        p.recoil(EntityId(2), 10.1);
        assert_eq!(p.recoils().count(), 2);
    }

    #[test]
    fn a_flash_lives_one_or_two_frames() {
        let f = Flash::muzzle(10.0, [1.0, 2.0, 3.0]);
        assert!(!f.shows_at(9.99) && !f.shows_at(f64::NAN));
        assert!(f.shows_at(10.0) && f.shows_at(10.0 + 1.0 / 60.0));
        assert!(!f.shows_at(10.0 + 2.0 / 60.0) && !f.shows_at(10.035));
        let mut p = Playback::default();
        for i in 0..MAX_FLASHES {
            assert!(
                p.flash(Flash::muzzle(5.0 + i as f64 * 0.001, [0.0; 3])),
                "{i}"
            );
        }
        // A 17th while they show is refused; one a second later is not.
        assert!(!p.flash(Flash::muzzle(5.0165, [0.0; 3])));
        assert!(p.flash(Flash::muzzle(20.0, [0.0; 3])));
        for i in 0..MAX_STORED_FLASHES {
            assert!(p.flash(Flash::muzzle(100.0 + i as f64, [0.0; 3])));
        }
        assert_eq!(p.flashes().len(), MAX_STORED_FLASHES);
        assert_eq!(
            p.flashes().first().expect("one").start_s,
            100.0,
            "the earliest ends went"
        );
    }

    /// A shot's flash is one star, whoever draws it and however often; the shots of a burst
    /// and two that fire in one tick differ, none beyond the bounds.
    #[test]
    fn a_shot_s_flash_is_turned_and_sized_by_its_own_tick() {
        let star = |tick: u64, entity: u64| {
            let f =
                Flash::muzzle(tick as f64 * gamecraft_sim::DT, [0.0; 3]).of_shot(EntityId(entity));
            (f.turn_rad, f.size_m)
        };
        assert_eq!(star(600, 1), star(600, 1));
        assert_ne!(star(600, 1), star(606, 1));
        assert_ne!(star(600, 1), star(600, 2));
        let mut turns = [0_usize; 8];
        for tick in 0..400 {
            let (turn, size) = star(tick, 7);
            assert!((0.0..=core::f32::consts::TAU).contains(&turn), "{turn}");
            assert!((0.84 * FLASH_SIZE_M..=1.11 * FLASH_SIZE_M).contains(&size));
            turns[((turn / core::f32::consts::TAU * 8.0) as usize).min(7)] += 1;
        }
        assert!(turns.iter().all(|n| *n > 20), "every way: {turns:?}");
        // A clock from outside is anything.
        for at in [f64::NAN, f64::INFINITY, -1.0, 1e300] {
            let f = Flash::muzzle(at, [0.0; 3]).of_shot(EntityId(1));
            assert!(f.turn_rad.is_finite() && f.size_m.is_finite());
        }
    }

    /// The quad of a flash is the engine's, 0.45 m, at any distance; the flash of the held
    /// weapon spans what that quad spans at `FLASH_HELD_DISTANCE_M`, however close its muzzle
    /// is: 54 mm at 0.62 m, twice as wide twice as far, never wider than the engine's. Without
    /// a distance (no muzzle known, or one that is not finite) there is no quad: the light
    /// stays.
    #[test]
    fn a_flash_s_image_is_a_hot_core_with_tongues_and_clear_corners() {
        let image = flash_image();
        let n = FLASH_IMAGE_PX as usize;
        assert_eq!(image.len(), n * n * 4);
        let at = |x: usize, y: usize| {
            let i = (y * n + x) * 4;
            [image[i], image[i + 1], image[i + 2], image[i + 3]]
        };
        let middle = at(n / 2, n / 2);
        assert!(
            middle.iter().all(|&c| c > 240),
            "white-hot core: {middle:?}"
        );
        // A tongue along a side reaches far out; between it and the next, nothing at that
        // distance; and the corners are clear.
        let tip = at(n / 2, n / 2 + n * 7 / 16);
        // 0.83 of the way out, 23 degrees off a side: between a side's tongue and a
        // diagonal's.
        let between = at(n / 2 + n * 3 / 8, n / 2 + n * 5 / 32);
        assert!(tip[3] > 20 && tip[0] > tip[2], "an orange tongue: {tip:?}");
        assert_eq!(between[3], 0, "clear between the tongues: {between:?}");
        for (x, y) in [
            (0, 0),
            (n - 1, 0),
            (0, n - 1),
            (n - 1, n - 1),
            (n / 8, n / 8),
        ] {
            assert_eq!(at(x, y)[3], 0, "a clear corner at {x}, {y}");
        }
    }

    #[test]
    fn the_quad_of_the_held_weapon_s_flash_is_small_and_needs_its_muzzle() {
        let f = Flash::muzzle(0.0, [0.0; 3]);
        assert_eq!(f.quad_m(false, 0.3), Some(FLASH_SIZE_M));
        assert_eq!(f.quad_m(false, 50.0), Some(FLASH_SIZE_M));
        let near = f.quad_m(true, 0.62).expect("the muzzle is known");
        let expected = FLASH_SIZE_M * 0.62 / FLASH_HELD_DISTANCE_M;
        assert!((near - expected).abs() < 1e-6, "{near} against {expected}");
        let far = f.quad_m(true, 1.24).expect("known");
        assert!(
            (far - 2.0 * near).abs() < 1e-6,
            "{far} against twice {near}"
        );
        // Never wider than the engine's own.
        assert_eq!(f.quad_m(true, FLASH_HELD_DISTANCE_M), Some(FLASH_SIZE_M));
        assert_eq!(f.quad_m(true, 40.0), Some(FLASH_SIZE_M));
        // No muzzle: no quad.
        for none in [f32::NAN, 0.0, -0.5, f32::INFINITY] {
            assert_eq!(f.quad_m(true, none), None, "{none}");
        }
    }

    /// A play of the same clip on the same entity replaces the one before; what ended is
    /// forgotten, everything is forgotten at once, and a kick of the same entity replaces the
    /// one before.
    #[test]
    fn plays_replace_forget_and_clear() {
        let mut p = Playback::default();
        assert!(p.play(Play {
            entity: E,
            clip: Clip::named("fire"),
            start_s: 1.0,
            fit_s: None,
            looped: false
        }));
        assert!(p.play(Play {
            entity: E,
            clip: Clip::named("fire"),
            start_s: 4.0,
            fit_s: None,
            looped: false
        }));
        assert!(p.play(Play {
            entity: EntityId(8),
            clip: Clip::named("dry"),
            start_s: 2.0,
            fit_s: None,
            looped: true
        }));
        assert_eq!(p.plays().len(), 2);
        assert_eq!(p.plays().first().expect("one").start_s, 4.0);
        p.recoil(E, 3.0);
        p.recoil(E, 4.0);
        p.flash(Flash::muzzle(4.09, [0.0; 3]));
        // At 4.1 s the dry clip that ended at 4.05 goes, the flash and the kick stay.
        assert_eq!(
            p.forget(4.1, |play| play.clip == Clip::named("dry")
                && play.start_s < 4.05),
            1
        );
        assert_eq!(
            (p.plays().len(), p.flashes().len(), p.recoils.len()),
            (1, 1, 1)
        );
        assert_eq!(p.forget(4.5, |_| false), 0);
        assert!((p.flashes().len(), p.recoils.len()) == (0, 0), "both ended");
        p.clear();
        assert_eq!(p, Playback::default());
        assert_eq!(p.recoil_deg(E, 4.0), 0.0);
    }

    #[test]
    fn the_kick_of_the_latest_shot_holds_the_camera() {
        let mut p = Playback::default();
        p.recoil(E, 1.0);
        p.recoil(EntityId(9), 1.0);
        let at = p.recoil_deg(E, 1.02);
        assert!(at > 1.5 && at < 2.0, "{at}");
        assert_eq!(p.recoil_deg(EntityId(9), 1.02), at);
        p.recoil(E, 1.5);
        assert_eq!(p.recoil_deg(E, 1.02), 0.0, "the earlier shot was replaced");
    }

    /// A play by any name is a play; what a launcher did is one of three names, with the
    /// reload choosing `reload_empty` where the model has it; a change of fire mode names
    /// `selector_<mode>`; a model without the clip plays nothing.
    #[test]
    fn a_play_names_any_clip_and_an_event_names_one_of_the_agreed_clips() {
        let none = |_: &str| false;
        assert_eq!(Clip::named("charge").name(none), "charge");
        assert_eq!(Clip::named("selector_semi").name(none), "selector_semi");
        assert_eq!(Clip::selector("auto").name(none), "selector_auto");
        assert_eq!(Clip::of(Shot::Fire).name(none), "fire");
        assert_eq!(Clip::of(Shot::Dry).name(none), "dry");
        let with_empty = |n: &str| n == "reload_empty" || n == "fire";
        assert_eq!(Clip::of(Shot::Reload).name(with_empty), "reload_empty");
        assert_eq!(Clip::of(Shot::Fire).name(with_empty), "fire");
        let with_plain = |n: &str| n == "reload";
        assert_eq!(
            Clip::of(Shot::Reload).name(with_plain),
            "reload",
            "no `reload_empty`: the plain clip"
        );
        assert_eq!(Clip::of(Shot::Reload).name(none), "reload");
        // A change of fire mode: the lever's clip of the mode it moved to, whatever the model
        // has (one without it plays nothing: the lever is where its state holds it).
        for mode in FireMode::ALL {
            assert_eq!(
                Clip::of(Shot::Selector(*mode)).name(none),
                Clip::selector(mode.name()).name(none)
            );
        }
        assert_eq!(
            Clip::of(Shot::Selector(FireMode::Semi)).name(none),
            "selector_semi"
        );
        assert_eq!(
            Clip::of(Shot::Selector(FireMode::Burst)).name(none),
            "selector_burst"
        );
        // A model without the clip: no play of it is kept (`WorldRenderer::pose` forgets it).
        let mut p = Playback::default();
        assert!(p.play(Play {
            entity: E,
            clip: Clip::of(Shot::Reload),
            start_s: 1.0,
            fit_s: Some(2.4),
            looped: false
        }));
        // A shot's play replaces the entity's shot, not its reload; a play by name is its own.
        assert!(p.play(Play {
            entity: E,
            clip: Clip::of(Shot::Fire),
            start_s: 1.0,
            fit_s: Some(0.075),
            looped: false
        }));
        assert!(p.play(Play {
            entity: E,
            clip: Clip::named("fire"),
            start_s: 1.0,
            fit_s: None,
            looped: false
        }));
        assert!(p.play(Play {
            entity: E,
            clip: Clip::of(Shot::Fire),
            start_s: 1.075,
            fit_s: Some(0.075),
            looped: false
        }));
        let plays: Vec<(&Clip, f64)> = p.plays().iter().map(|q| (&q.clip, q.start_s)).collect();
        assert_eq!(
            plays,
            vec![
                (&Clip::of(Shot::Reload), 1.0),
                (&Clip::of(Shot::Fire), 1.075),
                (&Clip::named("fire"), 1.0),
            ]
        );
    }

    /// The fit rule's numbers: a 0.12 s `fire` on a `rate_s` of 0.075 is over at 0.075 s, at
    /// 1.6 times its speed; a 3.0 s `reload` on `reload_s` 2.4 is over at 2.4 s, at 1.25
    /// times; at half the duration the clip is at half its own length. A clip shorter than
    /// the duration runs as authored and holds its end for the rest of it. No duration, or one
    /// that is not a positive number, plays as authored.
    #[test]
    fn a_clip_is_sped_up_to_the_simulation_and_never_slowed() {
        let fire = fit(0.12, Some(0.075));
        assert_eq!(
            fire,
            Fit {
                played_s: 0.075,
                rate: 1.6
            }
        );
        assert!(!fire.over(0.0749) && fire.over(0.075));
        assert!((fire.clip_time(0.0375) - 0.06).abs() < 1e-12, "half way");
        let reload = fit(3.0, Some(2.4));
        assert_eq!(
            reload,
            Fit {
                played_s: 2.4,
                rate: 1.25
            }
        );
        assert!(!reload.over(2.399) && reload.over(2.4));
        assert!((reload.clip_time(1.2) - 1.5).abs() < 1e-12, "half way");
        assert!(
            (reload.clip_time(2.4) - 3.0).abs() < 1e-12,
            "its last key at the end"
        );
        // Shorter than the simulation's duration: as authored, held to the end of the duration.
        let held = fit(0.05, Some(0.1));
        assert_eq!(
            held,
            Fit {
                played_s: 0.1,
                rate: 1.0
            }
        );
        assert_eq!(
            held.clip_time(0.1),
            0.1,
            "past the clip: the last key holds"
        );
        assert!(!held.over(0.099) && held.over(0.1));
        // Nothing to fit to.
        assert_eq!(
            fit(0.12, None),
            Fit {
                played_s: 0.12,
                rate: 1.0
            }
        );
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                fit(3.0, Some(bad)),
                Fit {
                    played_s: 3.0,
                    rate: 1.0
                },
                "{bad}"
            );
        }
        assert_eq!(
            fit(f64::NAN, Some(2.0)),
            Fit {
                played_s: 2.0,
                rate: 1.0
            }
        );
        assert_eq!(fit(0.0, Some(2.0)).rate, 1.0);
        // A shot's duration is its launcher's: the cycle for a shot, the reload for a reload,
        // nothing for a pull on an empty magazine.
        let cycle = Cycle {
            rate_s: 0.075,
            reload_s: 2.4,
        };
        assert_eq!(Shot::Fire.fit(Some(cycle)), Some(0.075));
        assert_eq!(Shot::Reload.fit(Some(cycle)), Some(2.4));
        assert_eq!(Shot::Dry.fit(Some(cycle)), None);
        // A change of fire mode is as authored too: the simulation takes no time over it.
        assert_eq!(Shot::Selector(FireMode::Auto).fit(Some(cycle)), None);
        assert_eq!(Shot::Fire.fit(None), None);
    }

    /// The same events twice give the same plays, and the same plays the same pose frame by
    /// frame: the pose is a function of the clip, the start, the duration and the time.
    #[test]
    fn the_same_events_twice_give_the_same_plays_and_poses() {
        use crate::keyframes::{self, Clip as Keyframes, Path};
        let clip = Keyframes {
            name: "fire".into(),
            duration: 0.12,
            channels: vec![keyframes::Channel {
                node: 0,
                path: Path::Translation,
                interpolation: keyframes::Interpolation::Linear,
                times: vec![0.0, 0.03, 0.09, 0.12],
                values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.0, 0.0, 0.1, 0.0, 0.0, 0.0],
            }],
        };
        let rig = keyframes::Rig {
            rest: vec![keyframes::Trs::IDENTITY],
            parents: vec![None],
        };
        let cycle = Some(Cycle {
            rate_s: 0.075,
            reload_s: 2.4,
        });
        let events = |p: &mut Playback| {
            for (shot, at_s) in [(Shot::Fire, 1.0), (Shot::Fire, 1.075), (Shot::Reload, 1.15)] {
                p.play(Play {
                    entity: E,
                    clip: Clip::of(shot),
                    start_s: at_s,
                    fit_s: shot.fit(cycle),
                    looped: false,
                });
            }
        };
        let pose = |p: &Playback, t: f64| -> Vec<[f64; 3]> {
            p.plays()
                .iter()
                .map(|play| {
                    let f = fit(f64::from(clip.duration), play.fit_s);
                    let since = t - play.start_s;
                    let v = keyframes::sample(&rig, &clip, f.clip_time(since), play.looped);
                    v.first()
                        .map_or([f64::NAN; 3], |t| t.translation.map(f64::from))
                })
                .collect()
        };
        let (mut a, mut b) = (Playback::default(), Playback::default());
        events(&mut a);
        events(&mut b);
        assert_eq!(a, b);
        for i in 0..=150 {
            let t = 1.0 + i as f64 * 0.001;
            let (pa, pb) = (pose(&a, t), pose(&b, t));
            assert_eq!(pa.len(), pb.len());
            for (x, y) in pa.iter().zip(&pb) {
                for k in 0..3 {
                    assert!((x[k] - y[k]).abs() <= 1e-9, "{t}: {x:?} against {y:?}");
                }
            }
        }
        // The fitted shot cycle ends with the simulation's: at 0.075 s the bolt is home, where
        // the authored clip is at 0.12 s; at half the cycle it is at the authored half.
        let f = fit(0.12, Shot::Fire.fit(cycle));
        let home = keyframes::sample(&rig, &clip, f.clip_time(0.075), false)[0].translation;
        assert_eq!(home, [0.0, 0.0, 0.0]);
        let half = keyframes::sample(&rig, &clip, f.clip_time(0.0375), false)[0].translation;
        let authored = keyframes::sample(&rig, &clip, 0.06, false)[0].translation;
        assert_eq!(half, authored);
    }

    /// What a picture shows of the shots it was told: nothing before the shot; the flash for
    /// two frames, the kick for half a second, the fitted play until the simulation's duration
    /// is over; a play as authored until the pose forgets it.
    #[test]
    fn what_a_picture_shows_of_the_shots_is_counted() {
        let mut p = Playback::default();
        p.recoil(E, 10.0);
        p.flash(Flash::muzzle(10.0, [0.0, 1.2, 0.0]));
        p.play(Play {
            entity: E,
            clip: Clip::of(Shot::Fire),
            start_s: 10.0,
            fit_s: Some(0.075),
            looped: false,
        });
        p.play(Play {
            entity: E,
            clip: Clip::of(Shot::Dry),
            start_s: 10.0,
            fit_s: None,
            looped: false,
        });
        p.play(Play {
            entity: E,
            clip: Clip::named("wave"),
            start_s: 10.0,
            fit_s: None,
            looped: false,
        });
        fn drawn(p: &Playback, t: f64) -> ShotsDrawn {
            p.shots_drawn(t)
        }
        assert_eq!(drawn(&p, 9.0), ShotsDrawn::default(), "before the shot");
        // The shot's own time: the flash's first frame and both clips; the kick is nothing
        // yet (the spring starts at rest).
        assert_eq!(
            drawn(&p, 10.0),
            ShotsDrawn {
                flashes: 1,
                kicks: 0,
                clips: 2
            }
        );
        let frame = drawn(&p, 10.0 + 1.0 / 60.0);
        assert_eq!((frame.flashes, frame.kicks), (1, 1), "a frame in");
        // The flash is over, the kick and the dry clip stay; the fitted fire clip is over at
        // its duration.
        let after_flash = drawn(&p, 10.05);
        assert_eq!(
            (after_flash.flashes, after_flash.kicks, after_flash.clips),
            (0, 1, 2)
        );
        assert_eq!(drawn(&p, 10.08).clips, 1, "the fire clip ended at 0.075 s");
        // The spring is past its dip and holds the weapon still a little: a share under a
        // thousandth is nothing, and from half a second on the kick is exactly nothing.
        assert_eq!(drawn(&p, 10.2).kicks, 1, "held at 0.2 s");
        assert_eq!(
            drawn(&p, 10.3).kicks,
            0,
            "at rest from 0.3 s: a share under a thousandth"
        );
        assert_eq!(
            (drawn(&p, 10.5).kicks, drawn(&p, 10.5).clips),
            (0, 1),
            "the dry clip plays as authored until the pose forgets it"
        );
        assert_eq!(drawn(&p, f64::NAN), ShotsDrawn::default());
        // The same shots handed over again change nothing (a host hands them with every
        // picture), so they are not counted twice.
        p.recoil(E, 10.0);
        assert!(p.flash(Flash::muzzle(10.0, [0.0, 1.2, 0.0])));
        assert_eq!(drawn(&p, 10.05).kicks, 1);
        // What the pose forgot (the clip of a pull that ended, the kick half a second on) is
        // not counted.
        let ended = |p: &Play| p.clip == Clip::of(Shot::Dry);
        p.forget(10.6, ended);
        assert_eq!(drawn(&p, 10.61), ShotsDrawn::default());
        assert_eq!(
            p.plays().len(),
            2,
            "the fitted play and the clip by name stay listed"
        );
    }
}
