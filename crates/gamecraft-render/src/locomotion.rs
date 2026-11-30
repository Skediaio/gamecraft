//! Clips by name, blending and the locomotion graph (M6, stage 5; `docs/design/animation.md`,
//! *Clips by name and the locomotion graph*).
//!
//! A character's file holds its locomotion as clips named by what they are, as a weapon's file
//! holds `fire` and `reload`: [`IDLE`], [`WALK`], [`RUN`], [`CROUCH_IDLE`], [`CROUCH_WALK`],
//! [`PRONE_IDLE`] and [`CRAWL`], each with optional eight-direction variants (`walk_back`,
//! `walk_left`, `walk_forward_left`, ...; [`DIRECTIONS`]), and optionally [`TURN_LEFT`],
//! [`TURN_RIGHT`], [`JUMP`] and [`LAND`]. A clip that is missing falls back along a chain
//! (`crouch_walk` to `walk` to `idle`, then the stance pose of `pose`), said once per asset.
//!
//! - [`LocomotionClips`]: what a file holds, resolved once: the clips with the directions the
//!   file has, what each state plays, and the sentences of what fell back.
//! - [`LocomotionState`]: what a character plays now. The host keeps one per character and
//!   hands it the [`Motion`] each frame; [`LocomotionState::step`] says which state the motion
//!   asks for (a band of the ladder by `upright`, and idle, moving or running; a turn in place
//!   above a turn rate; in the air, and landing), fades to it over [`FADE_S`], and blends the
//!   clips that play: over the direction of travel when the file has the variants, the forward
//!   clip alone otherwise. A moving clip plays at the simulation's speed over its own
//!   ([`ClipInfo::speed_mps`]), clamped to [`RATE_MIN`] to [`RATE_MAX`].
//! - [`LocomotionPose`]: what to draw ([`Skeleton::in_posture`] on the blended pose) and the
//!   weights, which sum to one at every time.
//!
//! Like `pose`, this is `f32` `glam` with `libm` on an `f64` clock handed in as a number: the
//! same inputs give the same bits. Clips are in place: the root's travel is never applied,
//! since the simulation moves the character and the instance matrix is its. Nothing here is
//! hashed, and nothing reaches the simulation.

use crate::keyframes::{self, Clip, Path, Rig};
use crate::pose::{
    Motion, POSE_CROUCH_UPRIGHT, POSE_MISS_WARN_M, POSE_PRONE_UPRIGHT, POSE_STAND_UPRIGHT, Pose,
    Skeleton, StanceClips, StancePose,
};
use gamecraft_math::{Portable, rad_to_deg, wrap_deg_signed, yaw_forward};
use glam::{Mat4, Vec3};

/// The clips a character's file holds for its locomotion, by name.
pub const IDLE: &str = "idle";
pub const WALK: &str = "walk";
pub const RUN: &str = "run";
pub const CROUCH_IDLE: &str = "crouch_idle";
pub const CROUCH_WALK: &str = "crouch_walk";
pub const PRONE_IDLE: &str = "prone_idle";
pub const CRAWL: &str = "crawl";
/// Turning in place, standing: to the left (counter-clockwise) and to the right.
pub const TURN_LEFT: &str = "turn_l";
pub const TURN_RIGHT: &str = "turn_r";
/// Leaving the ground and landing on it again: played once each.
pub const JUMP: &str = "jump";
pub const LAND: &str = "land";

/// The eight-direction variants of a moving clip: the suffix of the clip's name and where it
/// moves towards, in degrees from the facing (0 ahead, positive counter-clockwise, so 90 is
/// the character's left, -90 its right). `walk` itself is the forward one.
pub const DIRECTIONS: [(&str, f32); 8] = [
    ("", 0.0),
    ("_forward_left", 45.0),
    ("_left", 90.0),
    ("_back_left", 135.0),
    ("_back", 180.0),
    ("_back_right", -135.0),
    ("_right", -90.0),
    ("_forward_right", -45.0),
];

/// How long a crossfade from one state to the next takes, seconds (the plan allows 0.15 to
/// 0.25).
pub const FADE_S: f64 = 0.2;
/// A moving clip plays at the simulation's speed over its own; never slower or faster than
/// this, so a character slowed to a crawl does not freeze its gait and a sprinting one does
/// not flail.
pub const RATE_MIN: f32 = 0.5;
pub const RATE_MAX: f32 = 2.0;
/// Below this speed, metres per second, a character stands still (the simulation's own
/// `MOVING_SPEED_MPS`: below it nothing is heard to move).
pub const IDLE_SPEED_MPS: f32 = 0.05;
/// A still character turns in place when its facing turns faster than this, degrees per
/// second, and goes on turning in place until it turns slower than [`TURN_STOP_DPS`]. The
/// simulation turns a character in one tick, so the host hands a turn rate over a few ticks.
pub const TURN_RATE_DPS: f32 = 60.0;
pub const TURN_STOP_DPS: f32 = 30.0;
/// How many states may still be fading out at once; the oldest is dropped beyond, its share
/// spread over the others.
pub const MAX_LAYERS: usize = 4;
/// Below this upright share a body counts as prone, from [`CROUCH_BELOW`] as standing: the
/// middles between the highest prone notch (0.20) and the lowest crouch notch (0.45), and
/// between the highest crouch notch (0.65) and the lowest standing notch (0.80), as the
/// simulation draws the bands (`Stance::of_upright`).
pub const PRONE_BELOW: f32 = 0.5 * (POSE_PRONE_UPRIGHT + 0.45);
pub const CROUCH_BELOW: f32 = 0.5 * (0.65 + 0.80);
/// How far a looping clip may move the root of its skeleton over its cycle, as a share of the
/// model's stand height, before the file is told the clip is not in place.
pub const ROOT_TRAVEL_SHARE: f32 = 0.03;

/// What a file says of one of its animations in `extras.gamecraft`. The renderer's reader
/// does not read extras yet, so the host hands these over by clip name
/// ([`LocomotionClips::from_clips`]); a clip without an entry plays at its own rate and loops
/// unless it is `jump` or `land`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipInfo {
    /// The speed the clip was captured at, metres per second (`speed_mps`): a moving clip
    /// plays at the simulation's speed over it, clamped. `None`, or not a positive finite
    /// number: the clip plays at its own rate.
    pub speed_mps: Option<f32>,
    /// Whether the clip loops (`loop`). `None`: a locomotion clip loops, `jump` and `land`
    /// play once and hold their last key.
    pub looped: Option<bool>,
}

/// A band of the simulation's ladder: which clips a character's posture asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Band {
    Stand,
    Crouch,
    Prone,
}

impl Band {
    /// The three bands, from the ground up.
    pub const ALL: [Band; 3] = [Band::Prone, Band::Crouch, Band::Stand];

    /// Its name, as a command gives the stance.
    pub fn name(self) -> &'static str {
        match self {
            Band::Stand => "stand",
            Band::Crouch => "crouch",
            Band::Prone => "prone",
        }
    }

    /// The band the upright share lies in, as the simulation counts a body between two
    /// stances as the one it is nearer to. A share that is not finite is standing.
    pub fn of_upright(upright: f32) -> Band {
        if upright < PRONE_BELOW {
            Band::Prone
        } else if upright < CROUCH_BELOW {
            Band::Crouch
        } else {
            Band::Stand
        }
    }

    /// The upright share of the notch a stance asked for by name goes to in this band, which
    /// its clips are authored for.
    pub fn upright(self) -> f32 {
        match self {
            Band::Stand => POSE_STAND_UPRIGHT,
            Band::Crouch => POSE_CROUCH_UPRIGHT,
            Band::Prone => POSE_PRONE_UPRIGHT,
        }
    }
}

/// What a character does in its band.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Still: an idle clip, or the stance pose.
    Idle,
    /// Moving at its walking speed: `walk`, `crouch_walk` or `crawl`.
    Move,
    /// Moving at its running speed: `run`, standing only.
    Run,
    /// Turning in place to the left.
    TurnLeft,
    /// Turning in place to the right.
    TurnRight,
    /// Off the ground: `jump`, once.
    Air,
    /// Just back on it: `land`, once.
    Land,
}

impl Mode {
    /// How it is said: the gait's own name.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Idle => "idle",
            Mode::Move => "walk",
            Mode::Run => "run",
            Mode::TurnLeft => "turn left",
            Mode::TurnRight => "turn right",
            Mode::Air => "jump",
            Mode::Land => "land",
        }
    }

    /// Whether it moves over the ground at a speed a clip was captured at.
    fn is_moving(self) -> bool {
        matches!(self, Mode::Move | Mode::Run)
    }

    /// Whether its clip, when there is one, plays over and over.
    fn is_cyclic(self) -> bool {
        !matches!(self, Mode::Air | Mode::Land)
    }
}

/// A state of the graph: a band and what the character does in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub band: Band,
    pub mode: Mode,
}

impl State {
    /// Off the ground: standing, as only a standing character jumps (a fall from a ledge is
    /// drawn the same).
    pub const AIR: State = State {
        band: Band::Stand,
        mode: Mode::Air,
    };
    /// Back on the ground.
    pub const LAND: State = State {
        band: Band::Stand,
        mode: Mode::Land,
    };

    /// The state of `band` and `mode`.
    pub fn new(band: Band, mode: Mode) -> State {
        State { band, mode }
    }

    /// How it is said: `stand walk`, `prone crawl`, `jump`.
    pub fn name(self) -> String {
        if self == State::AIR || self == State::LAND {
            self.mode.name().to_string()
        } else if self == (State::new(Band::Prone, Mode::Move)) {
            format!("{} {}", self.band.name(), CRAWL)
        } else {
            format!("{} {}", self.band.name(), self.mode.name())
        }
    }
}

/// Every state a file may hold a clip for.
fn states() -> Vec<State> {
    let mut out = Vec::new();
    for band in Band::ALL {
        for mode in [Mode::Idle, Mode::Move] {
            out.push(State::new(band, mode));
        }
    }
    out.push(State::new(Band::Stand, Mode::Run));
    out.push(State::new(Band::Stand, Mode::TurnLeft));
    out.push(State::new(Band::Stand, Mode::TurnRight));
    out.push(State::AIR);
    out.push(State::LAND);
    out
}

/// Whether a state exists only when the file holds its clip: a turn in place, a jump and a
/// landing have nothing to fall back to.
fn is_optional(state: State) -> bool {
    !state.mode.is_cyclic() || matches!(state.mode, Mode::TurnLeft | Mode::TurnRight)
}

/// The clips a state plays, in order of preference: the first the file holds, then the
/// stance pose.
fn chain(state: State) -> &'static [&'static str] {
    match state.mode {
        Mode::Air => &[JUMP],
        Mode::Land => &[LAND],
        Mode::TurnLeft => &[TURN_LEFT],
        Mode::TurnRight => &[TURN_RIGHT],
        mode => match (state.band, mode) {
            (Band::Stand, Mode::Idle) => &[IDLE],
            (Band::Stand, Mode::Move) => &[WALK, IDLE],
            (Band::Stand, Mode::Run) => &[RUN, WALK, IDLE],
            (Band::Crouch, Mode::Idle) => &[CROUCH_IDLE],
            (Band::Crouch, Mode::Move) => &[CROUCH_WALK, WALK, IDLE],
            (Band::Prone, Mode::Idle) => &[PRONE_IDLE],
            (Band::Prone, Mode::Move) => &[CRAWL, PRONE_IDLE],
            _ => &[],
        },
    }
}

/// The band a clip's name belongs to.
fn band_of(name: &str) -> Option<Band> {
    if matches!(
        name,
        IDLE | WALK | RUN | TURN_LEFT | TURN_RIGHT | JUMP | LAND
    ) {
        Some(Band::Stand)
    } else if matches!(name, CROUCH_IDLE | CROUCH_WALK) {
        Some(Band::Crouch)
    } else if matches!(name, PRONE_IDLE | CRAWL) {
        Some(Band::Prone)
    } else {
        None
    }
}

/// What is blended: one of the set's clips, or the stance pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The clip at this index of [`LocomotionClips::clips`], by name
    /// [`LocomotionClips::clip_name`].
    Clip(usize),
    /// The stance pose of `StanceClips` at the posture's upright share: no locomotion clip.
    Stance,
}

/// How much of one source is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weight {
    pub source: Source,
    pub weight: f32,
}

/// A moving clip with the directional variants the file holds.
#[derive(Clone, Debug, PartialEq)]
struct Family {
    /// The clip as the file names it (`walk`).
    name: String,
    /// The forward clip, an index into the set's clips: the family's clock is its duration.
    base: usize,
    /// The variants by where they move towards: degrees from the facing, 0 to 360 ascending
    /// (0 ahead, 90 left, 180 back, 270 right), and the clip's index. The forward one is
    /// among them.
    directions: Vec<(f32, usize)>,
}

impl Family {
    /// How the variants are blended for a move towards `dir_deg` from the facing
    /// ([`direction_weights`]).
    fn weights(&self, dir_deg: f32) -> Vec<(usize, f32)> {
        direction_weights(&self.directions, dir_deg)
    }
}

/// How the variants of a clip (degrees from the facing, 0 to 360 ascending, each different)
/// are blended for a move towards `dir_deg`: the two neighbouring directions on the circle
/// and their shares by the angle between them; one clip alone when it is the only one or the
/// direction is one of them exactly. A direction that is not finite is straight ahead.
fn direction_weights(variants: &[(f32, usize)], dir_deg: f32) -> Vec<(usize, f32)> {
    let Some(&(_, first_clip)) = variants.first() else {
        return Vec::new();
    };
    let n = variants.len();
    if n < 2 {
        return vec![(first_clip, 1.0)];
    }
    let d = if dir_deg.is_finite() {
        dir_deg.rem_euclid(360.0)
    } else {
        0.0
    };
    // The directions `d` lies between: `lo`, the last one at or clockwise of it, and `hi`,
    // the next, the last wrapping onto the first round the circle.
    let above = variants.partition_point(|&(deg, _)| deg <= d);
    let (lo, hi) = (above.checked_sub(1).unwrap_or(n - 1), above % n);
    let (Some(&(deg_lo, clip_lo)), Some(&(deg_hi, clip_hi))) = (variants.get(lo), variants.get(hi))
    else {
        return vec![(first_clip, 1.0)];
    };
    let a = if above == 0 { deg_lo - 360.0 } else { deg_lo };
    let b = if above == n { deg_hi + 360.0 } else { deg_hi };
    let share = if b > a {
        ((d - a) / (b - a)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = Vec::with_capacity(2);
    if share < 1.0 {
        out.push((clip_lo, 1.0 - share));
    }
    if share > 0.0 {
        out.push((clip_hi, share));
    }
    if out.is_empty() {
        out.push((clip_lo, 1.0));
    }
    out
}

/// What one state plays at a moment.
#[derive(Clone, Debug, PartialEq)]
struct Blend {
    /// Its sources and their shares, summing to one.
    sources: Vec<Weight>,
    /// How fast its clock runs against the clips' own.
    rate: f32,
    /// The forward clip's duration, seconds: the length of its clock.
    period_s: f32,
}

/// What a state plays: a clip family, or the stance pose when the file holds none of its
/// chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Family(usize),
    Stance,
}

/// The locomotion clips of a character's file, resolved once for the host to keep per asset
/// ([`LocomotionClips::from_clips`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LocomotionClips {
    /// The clips it plays, each only with the channels that carry a joint of the skin.
    clips: Vec<Clip>,
    /// Per clip: the speed it was captured at, when the file says.
    speeds: Vec<Option<f32>>,
    /// Per clip: whether it loops.
    looped: Vec<bool>,
    /// The clip families.
    families: Vec<Family>,
    /// Each state the file holds a clip for, and what it plays.
    slots: Vec<(State, Slot)>,
    /// The stance pose the chains end in.
    stance: StanceClips,
    /// What fell back or is wrong with the file, one sentence each, for `asset.list`.
    sentences: Vec<String>,
}

impl LocomotionClips {
    /// The locomotion of a character's file: the clips of each state's chain are found by
    /// name (the first of a name), a moving one with the directional variants the file holds,
    /// and each state is given what it plays: the first clip of its chain, else the stance
    /// pose. `info` says of a clip, by name, its [`ClipInfo`] (what the file has in
    /// `extras.gamecraft`); a clip without an entry plays at its own rate.
    ///
    /// What is wrong or missing is said once, in sentences
    /// ([`LocomotionClips::sentences`]): a clip of the locomotion that is not well-formed, a
    /// declared speed that is not a positive number, channels that carry no joint of the
    /// skin (left out), a looping clip whose root travels, each state that falls back along
    /// its chain, and a clip that puts the head far from where the simulation has it. A file
    /// with none of the clips is not a character's locomotion ([`LocomotionClips::is_empty`])
    /// and says nothing.
    pub fn from_clips(
        skeleton: &Skeleton,
        stance: &StanceClips,
        clips: &[Clip],
        info: &[(String, ClipInfo)],
    ) -> LocomotionClips {
        let mut reader = Reader {
            skeleton,
            clips,
            info,
            carries: carried_nodes(skeleton),
            looked_up: Vec::new(),
            taken: Vec::new(),
            speeds: Vec::new(),
            looped: Vec::new(),
            sentences: Vec::new(),
        };
        // A file that holds none of the clips is no character's locomotion: nothing to say.
        let any = states().into_iter().any(|state| {
            chain(state)
                .iter()
                .any(|name| clips.iter().any(|c| c.name == *name))
        });
        if !any {
            return LocomotionClips {
                clips: Vec::new(),
                speeds: Vec::new(),
                looped: Vec::new(),
                families: Vec::new(),
                slots: Vec::new(),
                stance: stance.clone(),
                sentences: Vec::new(),
            };
        }
        let mut families: Vec<Family> = Vec::new();
        let mut slots: Vec<(State, Slot)> = Vec::new();
        let mut measured: Vec<(usize, Band)> = Vec::new();
        for state in states() {
            let names = chain(state);
            let mut plays: Option<(usize, &'static str, usize)> = None;
            for (k, &name) in names.iter().enumerate() {
                if let Some(base) = reader.take(name) {
                    plays = Some((k, name, base));
                    break;
                }
            }
            let Some((k, name, base)) = plays else {
                if !is_optional(state) {
                    reader.say_no_clip(state, names);
                }
                continue;
            };
            let mut directions = vec![(0.0, base)];
            for &(suffix, deg) in DIRECTIONS.iter().skip(1) {
                if let Some(clip) = reader.take(&format!("{name}{suffix}")) {
                    directions.push((deg.rem_euclid(360.0), clip));
                }
            }
            directions.sort_by(|a, b| a.0.total_cmp(&b.0));
            let family = families.len();
            families.push(Family {
                name: name.to_string(),
                base,
                directions,
            });
            reader.say_fallback(state, names, k);
            if state.mode.is_cyclic() && !measured.contains(&(family, state.band)) {
                measured.push((family, state.band));
                if let Some(played) = families.get(family) {
                    reader.say_head_miss(state, played);
                }
            }
            slots.push((state, Slot::Family(family)));
        }
        LocomotionClips {
            clips: reader.taken,
            speeds: reader.speeds,
            looped: reader.looped,
            families,
            slots,
            stance: stance.clone(),
            sentences: reader.sentences,
        }
    }

    /// Whether the file holds no locomotion clip at all: every state is the stance pose, and
    /// the character is drawn as before.
    pub fn is_empty(&self) -> bool {
        self.families.is_empty()
    }

    /// The clips it plays, each only with the channels that carry a joint.
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// The name of the clip a [`Source::Clip`] refers to.
    pub fn clip_name(&self, source: Source) -> Option<&str> {
        match source {
            Source::Clip(i) => self.clips.get(i).map(|c| c.name.as_str()),
            Source::Stance => None,
        }
    }

    /// What the file says of a clip it plays, by name.
    pub fn info(&self, name: &str) -> Option<ClipInfo> {
        let i = self.clips.iter().position(|c| c.name == name)?;
        Some(ClipInfo {
            speed_mps: self.speeds.get(i).copied().flatten(),
            looped: self.looped.get(i).copied(),
        })
    }

    /// Whether the file holds a clip for `state`: false for a turn, a jump or a landing it
    /// lacks, and for a state that fell all the way back to the stance pose.
    pub fn has(&self, state: State) -> bool {
        self.slots.iter().any(|&(s, _)| s == state)
    }

    /// The clip a state plays: the forward one of its family; `None` for a state that falls
    /// back to the stance pose or that the file does not have.
    pub fn plays(&self, state: State) -> Option<&str> {
        match self.slot(state) {
            Slot::Family(f) => self.families.get(f).map(|f| f.name.as_str()),
            Slot::Stance => None,
        }
    }

    /// The states the file holds a clip for.
    pub fn states(&self) -> impl Iterator<Item = State> + '_ {
        self.slots.iter().map(|(s, _)| *s)
    }

    /// What fell back or is wrong with the file, one sentence each.
    pub fn sentences(&self) -> &[String] {
        &self.sentences
    }

    /// How long the landing clip plays, seconds.
    fn land_duration(&self) -> f64 {
        self.period(State::LAND).map_or(0.0, f64::from)
    }

    fn slot(&self, state: State) -> Slot {
        self.slots
            .iter()
            .find(|(s, _)| *s == state)
            .map_or(Slot::Stance, |(_, slot)| *slot)
    }

    /// The forward clip's duration of the family `state` plays.
    fn period(&self, state: State) -> Option<f32> {
        match self.slot(state) {
            Slot::Family(f) => self
                .families
                .get(f)
                .and_then(|f| self.clips.get(f.base))
                .map(|c| c.duration.max(0.0))
                .filter(|d| d.is_finite()),
            Slot::Stance => None,
        }
    }

    /// Whether the clip `state` plays loops.
    fn loops(&self, state: State) -> bool {
        match self.slot(state) {
            Slot::Family(f) => self
                .families
                .get(f)
                .and_then(|f| self.looped.get(f.base))
                .copied()
                .unwrap_or(state.mode.is_cyclic()),
            Slot::Stance => true,
        }
    }

    /// What `state` plays for the motion `m`: its sources and their shares, and how fast its
    /// clock runs. A moving state's clock runs at the simulation's speed over the speed its
    /// clips were captured at (their shares weighed), clamped; a clip that does not say plays
    /// at its own rate.
    fn blend_of(&self, state: State, m: &Motion) -> Blend {
        let Slot::Family(f) = self.slot(state) else {
            return Blend {
                sources: vec![Weight {
                    source: Source::Stance,
                    weight: 1.0,
                }],
                rate: 1.0,
                period_s: 0.0,
            };
        };
        let Some(family) = self.families.get(f) else {
            return Blend {
                sources: Vec::new(),
                rate: 1.0,
                period_s: 0.0,
            };
        };
        let picks = family.weights(m.move_dir_deg);
        let (mut weighed, mut total) = (0.0f32, 0.0f32);
        for &(clip, share) in &picks {
            if let Some(speed) = self.speeds.get(clip).copied().flatten()
                && speed.is_finite()
                && speed > 0.0
            {
                weighed += share * speed;
                total += share;
            }
        }
        let rate = if state.mode.is_moving() && total > 0.0 {
            (m.speed_mps / (weighed / total)).clamp(RATE_MIN, RATE_MAX)
        } else {
            1.0
        };
        let period_s = self
            .clips
            .get(family.base)
            .map_or(0.0, |c| c.duration.max(0.0));
        Blend {
            sources: picks
                .into_iter()
                .map(|(clip, weight)| Weight {
                    source: Source::Clip(clip),
                    weight,
                })
                .collect(),
            rate,
            period_s: if period_s.is_finite() { period_s } else { 0.0 },
        }
    }

    /// Where the clock of a state is after `dt` seconds: a looping clock wraps at the clip's
    /// duration, so a loop that ran for days keeps its phase; one that plays once stops at
    /// the end.
    fn advance(&self, loops: bool, blend: &Blend, time_s: f64, dt: f64) -> f64 {
        let period = f64::from(blend.period_s);
        if period <= 0.0 {
            return 0.0;
        }
        let t = time_s + dt * f64::from(blend.rate);
        if loops {
            t.rem_euclid(period)
        } else {
            t.min(period)
        }
    }

    /// The pose of `state` at its clock's `time_s` (seconds of the forward clip; a variant is
    /// taken at the same share of its own duration, so the directions keep step): its clips
    /// blended as [`Self::blend_of`] says, or the stance pose at the posture's upright share.
    fn pose_of(&self, rig: &Rig, state: State, time_s: f64, blend: &Blend, m: &Motion) -> Pose {
        let period = f64::from(blend.period_s);
        let looped = self.loops(state);
        let mut pose: Option<Pose> = None;
        let mut mixed = 0.0f32;
        for weight in &blend.sources {
            let next = match weight.source {
                Source::Stance => self.stance.pose_at(rig, m.upright),
                Source::Clip(i) => {
                    let Some(clip) = self.clips.get(i) else {
                        continue;
                    };
                    let t = if period > 0.0 {
                        time_s / period * f64::from(clip.duration.max(0.0))
                    } else {
                        0.0
                    };
                    Pose {
                        locals: keyframes::sample(rig, clip, t, looped),
                    }
                }
            };
            let total = mixed + weight.weight;
            pose = Some(match pose {
                None => next,
                Some(acc) => {
                    let share = if total > 0.0 {
                        weight.weight / total
                    } else {
                        0.0
                    };
                    acc.blend(&next, share)
                }
            });
            mixed = total;
        }
        pose.unwrap_or_else(|| Pose::rest(rig))
    }
}

/// Reads the file's clips while the set is built.
struct Reader<'a> {
    skeleton: &'a Skeleton,
    clips: &'a [Clip],
    info: &'a [(String, ClipInfo)],
    /// Per node of the rig: a joint of the skin or above one, so a channel to it is kept.
    carries: Vec<bool>,
    /// The names looked up so far and what they gave.
    looked_up: Vec<(String, Option<usize>)>,
    taken: Vec<Clip>,
    speeds: Vec<Option<f32>>,
    looped: Vec<bool>,
    sentences: Vec<String>,
}

impl Reader<'_> {
    fn info_of(&self, name: &str) -> ClipInfo {
        self.info
            .iter()
            .find(|(n, _)| n == name)
            .map_or(ClipInfo::default(), |(_, i)| *i)
    }

    /// The set's clip for the file's clip `name`, taking it once; `None`, with a sentence the
    /// first time, when the file has none or it is not well-formed.
    fn take(&mut self, name: &str) -> Option<usize> {
        if let Some((_, found)) = self.looked_up.iter().find(|(n, _)| n == name) {
            return *found;
        }
        let found = self.read(name);
        self.looked_up.push((name.to_string(), found));
        found
    }

    fn read(&mut self, name: &str) -> Option<usize> {
        let clip = self.clips.iter().find(|c| c.name == name)?;
        if let Err(e) = clip.validate() {
            self.sentences
                .push(format!("clip `{name}` is not played: {e}"));
            return None;
        }
        let mut clip = clip.clone();
        // Only the channels that carry a joint are kept; the others are said, by node: a
        // node that is no joint has no name.
        let left_out: Vec<usize> = {
            let mut nodes: Vec<usize> = clip
                .channels
                .iter()
                .map(|ch| ch.node)
                .filter(|node| !carried(&self.carries, *node))
                .collect();
            nodes.sort_unstable();
            nodes.dedup();
            nodes
        };
        if !left_out.is_empty() {
            let nodes: Vec<String> = left_out.iter().map(|n| format!("node {n}")).collect();
            let several = listed(&nodes);
            let (what, one) = match nodes.first() {
                Some(one) if nodes.len() == 1 => (one.as_str(), true),
                _ => (several.as_str(), false),
            };
            self.sentences.push(format!(
                "clip `{name}` moves {what}, which {} no joint of the skin and {} none: {} \
                 left out",
                if one { "is" } else { "are" },
                if one { "carries" } else { "carry" },
                if one { "it is" } else { "they are" }
            ));
        }
        clip.channels.retain(|ch| carried(&self.carries, ch.node));
        let info = self.info_of(name);
        let speed_mps = match info.speed_mps {
            Some(speed) if speed.is_finite() && speed > 0.0 => Some(speed),
            Some(speed) => {
                self.sentences.push(format!(
                    "clip `{name}` declares speed_mps {speed}, which is not a positive \
                     number: ignored, the clip plays at its own rate"
                ));
                None
            }
            None => None,
        };
        let looped = info.looped.unwrap_or(!matches!(name, JUMP | LAND));
        if looped {
            self.say_root_travel(name, &clip);
        }
        self.speeds.push(speed_mps);
        self.looped.push(looped);
        let index = self.taken.len();
        self.taken.push(clip);
        Some(index)
    }

    /// That the file holds no clip of a state's chain: the stance pose plays, still.
    fn say_no_clip(&mut self, state: State, names: &[&str]) {
        let Some(&own) = names.first() else {
            return;
        };
        self.sentences.push(format!(
            "the file has no clip `{own}` for {}: the stance pose plays, still; author `{own}`",
            state.name()
        ));
    }

    /// That `state` has no clip of its own: what plays instead, and what it means.
    fn say_fallback(&mut self, state: State, names: &[&str], k: usize) {
        let (Some(&own), Some(&plays)) = (names.first(), names.get(k)) else {
            return;
        };
        if plays == own {
            return;
        }
        let foreign = match band_of(plays) {
            Some(band) if band != state.band => format!(
                ", a {} clip: the body {} while the simulation has it {}",
                band.name(),
                match band {
                    Band::Stand => "stands",
                    Band::Crouch => "crouches",
                    Band::Prone => "lies",
                },
                state.band.name()
            ),
            _ => String::new(),
        };
        self.sentences.push(format!(
            "the file has no clip `{own}` for {}: `{plays}` plays instead{foreign}; author \
             `{own}`",
            state.name()
        ));
    }

    /// That the clip a state plays puts the head far from where the simulation has it.
    fn say_head_miss(&mut self, state: State, family: &Family) {
        let Some(clip) = self.taken.get(family.base) else {
            return;
        };
        let upright = state.band.upright();
        let motion = Motion {
            upright,
            ..Motion::default()
        };
        let mut worst = 0.0f32;
        for share in [0.0, 0.25, 0.5, 0.75] {
            let t = f64::from(share * clip.duration);
            let pose = Pose::from_clip(&self.skeleton.rig, clip, t);
            worst = worst.max(self.skeleton.in_posture(&pose, &motion).report.head_miss_m);
        }
        if worst > POSE_MISS_WARN_M {
            self.sentences.push(format!(
                "clip `{}` puts the top of the head up to {worst:.2} m from where the \
                 simulation has it while {} plays (upright {upright:.2}): author it for that \
                 stance's height",
                family.name,
                state.name()
            ));
        }
    }

    /// That a looping clip moves the root of its skeleton over its cycle: it must be in place.
    fn say_root_travel(&mut self, name: &str, clip: &Clip) {
        let Some((node, travel)) = root_travel(clip, self.skeleton) else {
            return;
        };
        let stand = self.skeleton.stand_height();
        if !(stand.is_finite() && stand > 0.0) || travel <= ROOT_TRAVEL_SHARE * stand {
            return;
        }
        let what = self
            .skeleton
            .joints
            .iter()
            .find(|j| j.node == node)
            .map_or_else(|| format!("node {node}"), |j| format!("`{}`", j.name));
        self.sentences.push(format!(
            "clip `{name}` moves {what} {travel:.2} m over its cycle: a looping clip must be \
             in place, as the simulation moves the character and the root's travel is not \
             applied"
        ));
    }
}

/// Whether a node carries a joint of the skin ([`carried_nodes`]); a node beyond the list
/// carries none.
fn carried(carries: &[bool], node: usize) -> bool {
    carries.get(node).copied().unwrap_or(false)
}

/// A list in words: `a`, `a and b`, `a, b and c`.
fn listed(names: &[String]) -> String {
    let last = names.len().saturating_sub(1);
    match (names.first(), names.get(1)) {
        (Some(one), None) => one.clone(),
        (Some(one), Some(two)) if names.len() == 2 => format!("{one} and {two}"),
        (Some(_), Some(_)) => format!(
            "{} and {}",
            names
                .iter()
                .take(last)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            names.get(last).map_or("", String::as_str)
        ),
        _ => String::new(),
    }
}

/// How far a clip moves the root of its skeleton over its cycle, horizontally, and which node
/// does it: for each translation channel of a node from the pelvis up to the rig's root, the
/// last key against the first. `None` when the file names no pelvis or no such channel moves.
fn root_travel(clip: &Clip, skeleton: &Skeleton) -> Option<(usize, f32)> {
    let hips = skeleton.roles.hips?;
    let nodes = skeleton.rig.parents.len();
    let mut at = Some(skeleton.joints.get(hips)?.node);
    let mut worst: Option<(usize, f32)> = None;
    // Bounded: each node of the chain at most once.
    for _ in 0..nodes {
        let Some(node) = at else {
            break;
        };
        for ch in clip
            .channels
            .iter()
            .filter(|ch| ch.node == node && ch.path == Path::Translation)
        {
            let keys = ch.times.len();
            if keys > 1
                && let (Some(first), Some(last)) =
                    (translation_at(ch, 0), translation_at(ch, keys - 1))
            {
                let travel = ((last[0] - first[0]).powi(2) + (last[2] - first[2]).powi(2)).sqrt();
                if travel.is_finite() && travel > worst.map_or(0.0, |(_, w)| w) {
                    worst = Some((node, travel));
                }
            }
        }
        at = skeleton.rig.parents.get(node).copied().flatten();
    }
    worst
}

/// A translation channel's value at `key`: (x, y, z), wherever a cubic key keeps it.
fn translation_at(ch: &keyframes::Channel, key: usize) -> Option<[f32; 3]> {
    let stride = ch.interpolation.stride(Path::Translation);
    let value = if ch.interpolation == keyframes::Interpolation::CubicSpline {
        3
    } else {
        0
    };
    let at = key.checked_mul(stride)?.checked_add(value)?;
    let v = ch.values.get(at..at.checked_add(3)?)?;
    Some([v.first().copied()?, v.get(1).copied()?, v.get(2).copied()?])
}

/// Per node of the rig: whether a joint of the skin lies there or below it. A file's clip
/// may move any node; only these reach the palette. Without joints (nothing to pose) every
/// node counts as carried.
fn carried_nodes(skeleton: &Skeleton) -> Vec<bool> {
    let n = skeleton.rig.parents.len();
    let mut carries = vec![false; n];
    for joint in &skeleton.joints {
        // Bounded: a chain that loops meets a node it marked and stops.
        let mut at = Some(joint.node);
        while let Some(node) = at
            && node < n
        {
            let Some(carried) = carries.get_mut(node) else {
                break;
            };
            if *carried {
                break;
            }
            *carried = true;
            at = skeleton.rig.parents.get(node).copied().flatten();
        }
    }
    if skeleton.joints.is_empty() {
        carries.iter_mut().for_each(|c| *c = true);
    }
    carries
}

/// One state that still plays: which one, where its clock is, and how long it has been fading
/// in (0 for the one everything else fades out under).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layer {
    state: State,
    time_s: f64,
    faded_s: f64,
}

/// What a character plays now: the host keeps one per character and steps it every frame
/// ([`LocomotionState::step`]). It holds a few states and clocks, nothing of the simulation.
/// A new one is on the ground, so that its first step is not a landing.
#[derive(Clone, Debug, PartialEq)]
pub struct LocomotionState {
    /// What still plays, the oldest first; the last is the state now.
    layers: Vec<Layer>,
    /// Seconds since the character last landed, while the landing clip plays.
    landing: Option<f64>,
    /// Whether the character was on the ground at the last step.
    was_grounded: bool,
}

impl Default for LocomotionState {
    /// Nothing playing yet, on the ground: the first step enters a state without a fade and
    /// is no landing.
    fn default() -> Self {
        LocomotionState {
            layers: Vec::new(),
            landing: None,
            was_grounded: true,
        }
    }
}

impl LocomotionState {
    /// The state now; `None` before anything was stepped.
    pub fn state(&self) -> Option<State> {
        self.layers.last().map(|l| l.state)
    }

    /// The state the motion asks for: in the air when the file has a clip for it; landing
    /// while the landing clip plays; else in the band of the posture (`upright`), turning in
    /// place when still and turning faster than [`TURN_RATE_DPS`] (standing, with the clips),
    /// running when the simulation lets it and it asks to, moving, or idle.
    fn wanted(&self, set: &LocomotionClips, m: &Motion) -> State {
        if !m.grounded && set.has(State::AIR) {
            return State::AIR;
        }
        if m.grounded && self.landing.is_some() && set.has(State::LAND) {
            return State::LAND;
        }
        let band = Band::of_upright(m.upright);
        let state = |mode| State::new(band, mode);
        if m.speed_mps < IDLE_SPEED_MPS {
            // Going on with a turn needs half the rate it took to start one, each way.
            let turning = |mode| self.layers.last().is_some_and(|l| l.state.mode == mode);
            let (enter, stay) = (f64::from(TURN_RATE_DPS), f64::from(TURN_STOP_DPS));
            let rate = f64::from(m.turn_rate_deg);
            if rate > 0.0
                && set.has(state(Mode::TurnLeft))
                && (rate > enter || (turning(Mode::TurnLeft) && rate > stay))
            {
                return state(Mode::TurnLeft);
            }
            if rate < 0.0
                && set.has(state(Mode::TurnRight))
                && (rate < -enter || (turning(Mode::TurnRight) && rate < -stay))
            {
                return state(Mode::TurnRight);
            }
            return state(Mode::Idle);
        }
        if m.run && band == Band::Stand && set.has(state(Mode::Run)) {
            return state(Mode::Run);
        }
        if set.has(state(Mode::Move)) {
            return state(Mode::Move);
        }
        state(Mode::Idle)
    }

    /// One frame: the state the `motion` asks for is entered (fading in over [`FADE_S`] when
    /// it changes), every state still playing runs its clock for `dt_s` seconds (a `dt_s`
    /// that is not a positive finite number is 0), and their clips are blended into the pose
    /// to draw, under the posture. The first step enters a state without a fade. Deterministic:
    /// the same motions and steps give the same bits.
    pub fn step(
        &mut self,
        set: &LocomotionClips,
        skeleton: &Skeleton,
        motion: &Motion,
        dt_s: f64,
    ) -> LocomotionPose {
        let m = motion.sane();
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s
        } else {
            0.0
        };

        // 1. What plays runs on.
        let mut blends: Vec<Blend> = Vec::with_capacity(self.layers.len());
        for layer in &mut self.layers {
            let blend = set.blend_of(layer.state, &m);
            layer.time_s = set.advance(set.loops(layer.state), &blend, layer.time_s, dt);
            layer.faded_s += dt;
            blends.push(blend);
        }
        if let Some(since) = self.landing.as_mut() {
            *since += dt;
        }
        if self.landing.is_some_and(|t| t >= set.land_duration()) {
            self.landing = None;
        }

        // 2. What the motion asks for. A landing is an edge: on the ground now, off it last step.
        if m.grounded && !self.was_grounded {
            self.landing = Some(0.0);
        }
        let wanted = self.wanted(set, &m);

        // 3. A new state fades in over what plays.
        let (changed, time_s) = {
            let top = self.layers.last();
            (
                top.is_none_or(|l| l.state != wanted),
                entry_time(set, top, wanted, &m),
            )
        };
        if changed {
            self.layers.push(Layer {
                state: wanted,
                time_s,
                faded_s: 0.0,
            });
            blends.push(set.blend_of(wanted, &m));
            if self.layers.len() > MAX_LAYERS {
                self.layers.remove(0);
                blends.remove(0);
            }
        }
        self.was_grounded = m.grounded;

        // 4. What a finished fade leaves nothing of goes: exactly the target is left.
        let cut = covered(&self.layers);
        if cut > 0 {
            self.layers.drain(..cut);
            blends.drain(..cut);
        }

        // 5. The shares: each state's fade-in, times what is left under it.
        let shares = layer_shares(&self.layers);

        // 6. The pose: the sources of every state that still counts, and their clips blended.
        let mut weights: Vec<Weight> = Vec::new();
        let mut pose: Option<Pose> = None;
        let mut mixed = 0.0f32;
        for ((layer, blend), &share) in self.layers.iter().zip(&blends).zip(&shares) {
            if share <= 0.0 {
                continue;
            }
            for src in &blend.sources {
                weights.push(Weight {
                    source: src.source,
                    weight: src.weight * share,
                });
            }
            let next = set.pose_of(&skeleton.rig, layer.state, layer.time_s, blend, &m);
            let total = mixed + share;
            pose = Some(match pose {
                None => next,
                Some(acc) => {
                    let t = if total > 0.0 { share / total } else { 0.0 };
                    acc.blend(&next, t)
                }
            });
            mixed = total;
        }
        let pose = pose.unwrap_or_else(|| Pose::rest(&skeleton.rig));
        let drawn = skeleton.in_posture(&pose, &m);

        // 7. What the state now plays.
        let fading = if self.layers.len() > 1 {
            shares.last().copied()
        } else {
            None
        };
        LocomotionPose {
            drawn,
            weights,
            state: wanted,
            rate: blends.last().map_or(1.0, |b| b.rate),
            time_s: self.layers.last().map_or(0.0, |l| l.time_s),
            fading,
        }
    }
}

/// Where a new state's clock starts: a moving state that follows a moving one starts where
/// the old one is in its cycle, so the feet change gait in step; anything else starts at 0.
fn entry_time(set: &LocomotionClips, top: Option<&Layer>, wanted: State, m: &Motion) -> f64 {
    let Some(top) = top else {
        return 0.0;
    };
    if !(wanted.mode.is_moving() && top.state.mode.is_moving()) {
        return 0.0;
    }
    let (from, to) = (set.blend_of(top.state, m), set.blend_of(wanted, m));
    let (a, b) = (f64::from(from.period_s), f64::from(to.period_s));
    if a > 0.0 && b > 0.0 {
        top.time_s / a * b
    } else {
        0.0
    }
}

/// How far a state's fade-in has come, 0 to 1: exactly 1 from [`FADE_S`] on.
fn faded_share(layer: &Layer) -> f32 {
    ((layer.faded_s / FADE_S).min(1.0)) as f32
}

/// How many of the oldest states a finished fade leaves nothing of: those under a state that
/// has faded in completely (its share is exactly the whole picture).
fn covered(layers: &[Layer]) -> usize {
    let mut covered = false;
    let mut cut = layers.len();
    for (i, layer) in layers.iter().enumerate().rev() {
        if !covered {
            cut = i;
        }
        if faded_share(layer) >= 1.0 {
            covered = true;
        }
    }
    cut
}

/// How much of the picture each still-playing state is: the state now by how far its fade-in
/// has come (0 to 1), each one under it by what the fades above leave (so that they sum to
/// one at every time). When an unfinished state was dropped for lack of room, the rest are
/// scaled to sum to one again.
fn layer_shares(layers: &[Layer]) -> Vec<f32> {
    let mut shares = vec![0.0; layers.len()];
    let mut left = 1.0f32;
    for i in (0..layers.len()).rev() {
        let Some(layer) = layers.get(i) else {
            continue;
        };
        let faded = if i == 0 { 1.0 } else { faded_share(layer) };
        if let Some(share) = shares.get_mut(i) {
            *share = left * faded;
        }
        left *= 1.0 - faded;
    }
    let total: f32 = shares.iter().sum();
    if total > 0.0 && (total - 1.0).abs() > 1e-5 {
        shares.iter_mut().for_each(|s| *s /= total);
    }
    shares
}

/// What a character's locomotion draws at a moment ([`LocomotionState::step`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LocomotionPose {
    /// What to draw: the blended clips under the posture, and the fit (the character's
    /// height, a lying body's eyes at the simulation's reach).
    pub drawn: StancePose,
    /// What was blended, over every clip that plays now ([`Source`]): sums to one.
    pub weights: Vec<Weight>,
    /// The state now.
    pub state: State,
    /// How fast its clips play against their own rate.
    pub rate: f32,
    /// How far its clock has run: seconds of its forward clip at its own rate.
    pub time_s: f64,
    /// How far the crossfade into the state has come, 0 to 1, while more than one state
    /// still plays; `None` once it is alone.
    pub fading: Option<f32>,
}

impl LocomotionPose {
    /// The palette to draw with ([`StancePose::palette`]).
    pub fn palette(&self, skeleton: &Skeleton) -> Vec<Mat4> {
        self.drawn.palette(skeleton)
    }

    /// Where a joint is, in metres over the entity's position
    /// ([`StancePose::joint_position`]).
    pub fn joint_position(&self, skeleton: &Skeleton, joint: usize) -> Option<Vec3> {
        self.drawn.joint_position(skeleton, joint)
    }

    /// The top of the head, in metres over the entity's position ([`StancePose::head_top`]).
    pub fn head_top(&self, skeleton: &Skeleton) -> Option<Vec3> {
        self.drawn.head_top(skeleton)
    }

    /// The share of one source in the picture, 0 when it does not play.
    pub fn weight_of(&self, source: Source) -> f32 {
        self.weights
            .iter()
            .filter(|w| w.source == source)
            .map(|w| w.weight)
            .sum()
    }
}

impl Motion {
    /// `speed_mps` and `move_dir_deg` ([`Motion`]) of a velocity in world axes for a body
    /// that faces `yaw_deg`: 0 straight ahead, 90 to its left, -90 to its right, 180 back. A
    /// velocity that is not finite, or only vertical, is standing still.
    pub fn direction_of(velocity: [f32; 3], yaw_deg: f32) -> (f32, f32) {
        let (Some(&vx), Some(&vz)) = (velocity.first(), velocity.get(2)) else {
            return (0.0, 0.0);
        };
        // A facing that is not finite is no facing (the portable sine of one is not NaN).
        if !yaw_deg.is_finite() {
            return (0.0, 0.0);
        }
        let (vx, vz) = (f64::from(vx), f64::from(vz));
        let f = yaw_forward(f64::from(yaw_deg));
        if !(vx.is_finite() && vz.is_finite() && f.x.is_finite() && f.z.is_finite()) {
            return (0.0, 0.0);
        }
        // The facing turned 90 degrees clockwise seen from above, as the simulation has it.
        let (rx, rz) = (-f.z, f.x);
        let ahead = vx * f.x + vz * f.z;
        let right = vx * rx + vz * rz;
        let speed = (vx * vx + vz * vz).sqrt();
        if speed <= 0.0 {
            return (0.0, 0.0);
        }
        let dir = wrap_deg_signed(rad_to_deg(ahead.patan2(right)) - 90.0);
        (speed as f32, dir as f32)
    }

    /// `turn_rate_deg` ([`Motion`]) for a facing that went from `yaw_before_deg` to
    /// `yaw_deg` in `dt_s` seconds: 0 for a `dt_s` that is not a positive finite number.
    pub fn turn_rate(yaw_deg: f32, yaw_before_deg: f32, dt_s: f32) -> f32 {
        if !(dt_s.is_finite() && dt_s > 0.0) {
            return 0.0;
        }
        let turned = wrap_deg_signed(f64::from(yaw_deg) - f64::from(yaw_before_deg));
        (turned / f64::from(dt_s)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, what: &str) {
        assert!((a - b).abs() < 1e-5, "{what}: {a} against {b}");
    }

    /// The bands are the simulation's: prone below the middle between its highest notch and
    /// the lowest crouch, crouch below the middle between its highest notch and the lowest
    /// standing one.
    #[test]
    fn the_bands_follow_the_ladder() {
        assert_eq!(Band::of_upright(0.1), Band::Prone);
        assert_eq!(Band::of_upright(0.2), Band::Prone);
        assert_eq!(Band::of_upright(0.3), Band::Prone);
        assert_eq!(Band::of_upright(0.45), Band::Crouch);
        assert_eq!(Band::of_upright(0.65), Band::Crouch);
        assert_eq!(Band::of_upright(0.72), Band::Crouch);
        assert_eq!(Band::of_upright(0.73), Band::Stand);
        assert_eq!(Band::of_upright(0.8), Band::Stand);
        assert_eq!(Band::of_upright(1.0), Band::Stand);
        assert_eq!(Band::of_upright(f32::NAN), Band::Stand);
        assert_eq!(
            (
                Band::Stand.upright(),
                Band::Crouch.upright(),
                Band::Prone.upright()
            ),
            (1.0, 0.55, 0.2)
        );
        assert_eq!(State::AIR.name(), "jump");
        assert_eq!(State::LAND.name(), "land");
        assert_eq!(State::new(Band::Prone, Mode::Move).name(), "prone crawl");
        assert_eq!(State::new(Band::Prone, Mode::Idle).name(), "prone idle");
        assert_eq!(listed(&["a".into()]), "a");
        assert_eq!(listed(&["a".into(), "b".into()]), "a and b");
        assert_eq!(listed(&["a".into(), "b".into(), "c".into()]), "a, b and c");
        assert_eq!(listed(&[]), "");
    }

    /// The eight directions blend along the circle: exactly on one, that clip alone; between
    /// two neighbours by the angle; across the seam (back to back-right) the same way; one
    /// clip is every direction.
    #[test]
    fn directions_blend_along_the_circle() {
        // Degrees from the facing, 0 to 360 ascending, as a family keeps them: ahead,
        // forward_left, left, back_left, back, back_right (225), right (270), forward_right
        // (315).
        let all: Vec<(f32, usize)> = DIRECTIONS
            .iter()
            .enumerate()
            .map(|(i, &(_, d))| (d.rem_euclid(360.0), i))
            .collect();
        assert!(all.windows(2).all(|w| w[0].0 < w[1].0), "{all:?}");
        let same = |got: Vec<(usize, f32)>, want: &[(usize, f32)]| {
            assert_eq!(got.len(), want.len(), "{got:?} against {want:?}");
            for ((a, x), &(b, y)) in got.iter().zip(want) {
                assert_eq!(*a, b, "{got:?} against {want:?}");
                assert!((x - y).abs() < 1e-6, "{got:?} against {want:?}");
            }
        };
        let only = |i: usize| vec![(i, 1.0)];
        same(direction_weights(&all, 0.0), &only(0));
        same(direction_weights(&all, 90.0), &only(2));
        same(direction_weights(&all, 180.0), &only(4));
        same(direction_weights(&all, -90.0), &only(6));
        same(direction_weights(&all, -180.0), &only(4));
        same(direction_weights(&all, 45.0), &only(1));
        same(direction_weights(&all, 22.5), &[(0, 0.5), (1, 0.5)]);
        same(direction_weights(&all, 67.5), &[(1, 0.5), (2, 0.5)]);
        same(direction_weights(&all, -22.5), &[(7, 0.5), (0, 0.5)]);
        // Across the seam: between back (180) and back_right (225).
        same(direction_weights(&all, -157.5), &[(4, 0.5), (5, 0.5)]);
        same(direction_weights(&all, 157.5), &[(3, 0.5), (4, 0.5)]);
        // Wrapped and hostile directions are directions.
        same(direction_weights(&all, 360.0), &only(0));
        same(direction_weights(&all, 405.0), &only(1));
        same(direction_weights(&all, f32::NAN), &only(0));
        // Forward alone is every direction; so is nothing.
        let alone = vec![(0.0, 3usize)];
        same(direction_weights(&alone, 120.0), &only(3));
        assert!(direction_weights(&[], 0.0).is_empty());
        // With a gap: between left (90) and forward (0) across the back, 270 degrees of
        // circle, the share is by the angle.
        let sparse = vec![(0.0, 0usize), (90.0, 1usize)];
        same(
            direction_weights(&sparse, 180.0),
            &[(1, 2.0 / 3.0), (0, 1.0 / 3.0)],
        );
        same(
            direction_weights(&sparse, 270.0),
            &[(1, 1.0 / 3.0), (0, 2.0 / 3.0)],
        );
    }

    /// The shares of still-playing states sum to one at every time, the newest grows with its
    /// fade and is exactly one when it has faded in, and a finished fade covers everything
    /// under it.
    #[test]
    fn shares_sum_to_one_and_the_fade_ends_exactly() {
        let layer = |state: State, faded: f64| Layer {
            state,
            time_s: 0.0,
            faded_s: faded,
        };
        let (a, b, c) = (
            State::new(Band::Stand, Mode::Idle),
            State::new(Band::Stand, Mode::Move),
            State::new(Band::Stand, Mode::Run),
        );
        let one = vec![layer(a, 10.0)];
        assert_eq!(layer_shares(&one), vec![1.0]);
        assert_eq!(covered(&one), 0);
        for step in 0..=5 {
            let faded = f64::from(step) * 0.05;
            let two = vec![layer(a, 10.0), layer(b, faded)];
            let w = layer_shares(&two);
            near(w[0] + w[1], 1.0, "two layers");
            near(
                w[1],
                ((faded / FADE_S).min(1.0)) as f32,
                "the newest's share",
            );
            assert_eq!(covered(&two), if faded >= FADE_S { 1 } else { 0 });
        }
        // Three: the oldest under a fade that is half way, under one that has just begun.
        let three = vec![layer(a, 10.0), layer(b, 0.1), layer(c, 0.0)];
        let w = layer_shares(&three);
        near(w[0] + w[1] + w[2], 1.0, "three layers");
        assert_eq!(w, vec![0.5, 0.5, 0.0]);
        assert_eq!(covered(&three), 0);
        let three = vec![layer(a, 10.0), layer(b, 0.1), layer(c, FADE_S)];
        assert_eq!(layer_shares(&three), vec![0.0, 0.0, 1.0]);
        assert_eq!(covered(&three), 2);
        let mut uneven = vec![layer(a, 10.0), layer(b, 0.1)];
        uneven[0].faded_s = 0.0;
        uneven[1].faded_s = 0.0;
        assert_eq!(layer_shares(&uneven), vec![1.0, 0.0]);
    }

    /// The host's numbers: a velocity ahead, behind, to the left and to the right of the
    /// facing; a turn rate across the seam; nothing hostile gets through.
    #[test]
    fn the_host_s_numbers() {
        let north = 0.0;
        let (speed, dir) = Motion::direction_of([0.0, 0.0, -1.6], north);
        near(speed, 1.6, "ahead: speed");
        near(dir, 0.0, "ahead");
        let (speed, dir) = Motion::direction_of([1.6, 0.0, 0.0], north);
        near(speed, 1.6, "speed");
        near(dir, -90.0, "right");
        let (_, dir) = Motion::direction_of([-1.6, 0.0, 0.0], north);
        near(dir, 90.0, "left");
        let (speed, dir) = Motion::direction_of([0.0, 0.0, 1.6], north);
        near(speed, 1.6, "speed");
        assert!(dir.abs() == 180.0, "{dir}");
        // Facing west (yaw 90): north is on the right.
        let (_, dir) = Motion::direction_of([0.0, 0.0, -1.6], 90.0);
        near(dir, -90.0, "north when facing west");
        // Diagonal: forward and left in equal parts: 45 degrees, root two over two.
        let (speed, dir) = Motion::direction_of([-1.0, 3.0, -1.0], north);
        near(speed, 2.0f32.sqrt(), "the vertical part is not speed");
        near(dir, 45.0, "diagonal");
        assert_eq!(Motion::direction_of([0.0, 1.0, 0.0], north), (0.0, 0.0));
        assert_eq!(
            Motion::direction_of([f32::NAN, 0.0, 1.0], north),
            (0.0, 0.0)
        );
        assert_eq!(Motion::direction_of([1.0, 0.0, 1.0], f32::NAN), (0.0, 0.0));
        near(
            Motion::turn_rate(-170.0, 170.0, 0.1),
            200.0,
            "across the seam",
        );
        near(Motion::turn_rate(170.0, -170.0, 0.1), -200.0, "back across");
        near(Motion::turn_rate(10.0, 20.0, 1.0), -10.0, "to the right");
        assert_eq!(Motion::turn_rate(10.0, 20.0, 0.0), 0.0);
        assert_eq!(Motion::turn_rate(10.0, 20.0, f32::NAN), 0.0);
        near(
            Motion::turn_rate(f32::NAN, 20.0, 1.0),
            0.0,
            "a facing that is not finite",
        );
    }

    /// Every state has a chain whose first clip is its band's own, the optional ones a single
    /// clip; the eleven clips are distinct.
    #[test]
    fn every_state_has_its_chain() {
        let mut names: Vec<&str> = Vec::new();
        for state in states() {
            let chain = chain(state);
            assert!(!chain.is_empty(), "{}", state.name());
            assert_eq!(band_of(chain[0]), Some(state.band), "{}", state.name());
            for &name in chain {
                assert!(band_of(name).is_some(), "{name} in {}", state.name());
            }
            if is_optional(state) {
                assert_eq!(chain.len(), 1);
            }
            names.extend(chain);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 11, "eleven distinct clips");
        assert_eq!(states().len(), 11);
    }
}
