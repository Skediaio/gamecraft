//! Clips by name, blending and the locomotion graph (M6, stage 5; `docs/design/animation.md`,
//! *Clips by name and the locomotion graph*, and `docs/design/state-machines.md`).
//!
//! A character's file holds its locomotion as clips named by what they are, as a weapon's file
//! holds `fire` and `reload`: [`IDLE`], [`WALK`], [`RUN`], [`CROUCH_IDLE`], [`CROUCH_WALK`],
//! [`PRONE_IDLE`] and [`CRAWL`], each with optional eight-direction variants (`walk_back`,
//! `walk_left`, `walk_forward_left`, ...; [`DIRECTIONS`]), and optionally [`TURN_LEFT`],
//! [`TURN_RIGHT`], [`JUMP`] and [`LAND`]. Which state plays is **data**: a state machine
//! (`gamecraft_world::statemachine`), the engine's own (the built-in locomotion graph) or one
//! a pack gives, with parameters the host feeds from the simulation each frame (speed,
//! direction, turn rate, posture, grounded, run) and transitions with conditions on them. A
//! clip that is missing falls back along the state's chain (`crouch_walk` to `walk` to
//! `idle`, then the stance pose), said once per asset.
//!
//! - [`LocomotionClips`]: what a file holds for a machine, resolved once: the clips with the
//!   directions the file has, what each state plays, and the sentences of what fell back.
//! - [`LocomotionState`]: what a character plays now. The host keeps one per character and
//!   hands it the [`Motion`] each frame; [`LocomotionState::step`] runs the machine's
//!   evaluator with what the file plays ([`gamecraft_world::statemachine::Clips`]), fades a
//!   new state in over its transition's fade ([`FADE_S`]), and blends the clips that play:
//!   over the direction of travel when the file has the variants, the forward clip alone
//!   otherwise. A moving clip plays at the simulation's speed over its own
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
    Skeleton, StanceClips, StancePose, lying, origin,
};
use gamecraft_math::{Portable, rad_to_deg, wrap_deg_signed, yaw_forward};
use gamecraft_world::EntityId;
use gamecraft_world::statemachine::{
    self as graph, Active, Instance, Machine, Params, Play, Rate, StateDef,
};
use glam::{Mat4, Vec3};
use std::sync::Arc;

/// The clips a character's file holds for its locomotion, by name: the ids of the states of
/// the built-in graph ([`gamecraft_project::builtin_locomotion`]).
pub const IDLE: &str = "idle";
pub const WALK: &str = "walk";
pub const RUN: &str = "run";
/// A run faster than the plain one (from [`SPRINT_MPS`]), optional: without the clip the run
/// plays at every speed.
pub const SPRINT: &str = "sprint";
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

/// The names of the parameters the host feeds a locomotion graph ([`locomotion_params`]).
pub const SPEED_MPS: &str = "speed_mps";
pub const MOVE_DIR_DEG: &str = "move_dir_deg";
pub const TURN_RATE_DEG: &str = "turn_rate_deg";
pub const UPRIGHT: &str = "upright";
pub const LEAN: &str = "lean";
pub const GROUNDED: &str = "grounded";
pub const RUN_FLAG: &str = "run";
pub const AIMING: &str = "aiming";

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
/// 0.25): the built-in graph's `fade_s`, what every state of a pack's graph fades in over
/// unless its transition says otherwise.
pub const FADE_S: f64 = 0.2;
/// A moving clip plays at the simulation's speed over its own; never slower or faster than
/// this, so a character slowed to a crawl does not freeze its gait and a sprinting one does
/// not flail.
pub const RATE_MIN: f32 = 0.5;
pub const RATE_MAX: f32 = 2.0;
/// Below this speed, metres per second, a character stands still (the simulation's own
/// `MOVING_SPEED_MPS`: below it nothing is heard to move): the built-in graph's threshold.
pub const IDLE_SPEED_MPS: f32 = 0.05;
/// A still character turns in place when its facing turns faster than this, degrees per
/// second, and goes on turning in place until it turns slower than [`TURN_STOP_DPS`]: two
/// transitions of the built-in graph with these thresholds. The simulation turns a character
/// in one tick, so the host hands a turn rate over a few ticks.
pub const TURN_RATE_DPS: f32 = 60.0;
pub const TURN_STOP_DPS: f32 = 30.0;
/// A character that runs at this speed or faster, metres per second, sprints when its file
/// holds the clip, and goes on until it runs slower than [`SPRINT_STOP_MPS`]: two transitions
/// of the built-in graph with these thresholds.
pub const SPRINT_MPS: f32 = 4.0;
pub const SPRINT_STOP_MPS: f32 = 3.5;
/// How many states may still be fading out at once; the oldest is dropped beyond, its share
/// spread over the others ([`gamecraft_world::statemachine::MAX_LAYERS`]).
pub const MAX_LAYERS: usize = graph::MAX_LAYERS;
/// Below this upright share a body counts as prone, from [`CROUCH_BELOW`] as standing: the
/// middles between the highest prone notch (0.20) and the lowest crouch notch (0.45), and
/// between the highest crouch notch (0.65) and the lowest standing notch (0.80), as the
/// simulation draws the bands (`Stance::of_upright`). The built-in graph's thresholds.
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
    /// The moments of a get-up clip (`interruptible_s`, `weight_bearing_s`;
    /// [`crate::getup`]): what the file or the recipe beside the model says of a clip named
    /// `get_up` or `get_up_supine`. Nothing for any other clip.
    pub get_up: crate::getup::Moments,
}

/// A band of the simulation's ladder: which clips a character's posture asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Band {
    Stand,
    Crouch,
    Prone,
}

impl From<graph::Band> for Band {
    fn from(band: graph::Band) -> Band {
        match band {
            graph::Band::Stand => Band::Stand,
            graph::Band::Crouch => Band::Crouch,
            graph::Band::Prone => Band::Prone,
        }
    }
}

impl Band {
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

/// What a character does in its band: the states of the built-in graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Still: an idle clip, or the stance pose.
    Idle,
    /// Moving at its walking speed: `walk`, `crouch_walk` or `crawl`.
    Move,
    /// Moving at its running speed: `run`, standing only.
    Run,
    /// Running fast, with a clip of its own: `sprint`, standing only.
    Sprint,
    /// Turning in place to the left.
    TurnLeft,
    /// Turning in place to the right.
    TurnRight,
    /// Off the ground: `jump`, once.
    Air,
    /// Just back on it: `land`, once.
    Land,
    /// A state a pack's graph adds, by its place among that graph's states.
    Custom(u16),
}

impl Mode {
    /// How it is said: the gait's own name.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Idle => "idle",
            Mode::Move => "walk",
            Mode::Run => "run",
            Mode::Sprint => "sprint",
            Mode::TurnLeft => "turn left",
            Mode::TurnRight => "turn right",
            Mode::Air => "jump",
            Mode::Land => "land",
            Mode::Custom(_) => "custom",
        }
    }
}

/// A state of the built-in graph: a band and what the character does in it; a state a pack's
/// graph adds, by its place.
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

    /// The state a pack's graph adds at `index` among its states, authored for `band`.
    pub fn custom(index: usize, band: Band) -> State {
        State {
            band,
            mode: Mode::Custom(index.min(usize::from(u16::MAX)) as u16),
        }
    }

    /// The built-in state whose id in the graph is `id`; `None` for any other id.
    pub fn of_id(id: &str) -> Option<State> {
        match id {
            IDLE => Some(State::new(Band::Stand, Mode::Idle)),
            WALK => Some(State::new(Band::Stand, Mode::Move)),
            RUN => Some(State::new(Band::Stand, Mode::Run)),
            SPRINT => Some(State::new(Band::Stand, Mode::Sprint)),
            CROUCH_IDLE => Some(State::new(Band::Crouch, Mode::Idle)),
            CROUCH_WALK => Some(State::new(Band::Crouch, Mode::Move)),
            PRONE_IDLE => Some(State::new(Band::Prone, Mode::Idle)),
            CRAWL => Some(State::new(Band::Prone, Mode::Move)),
            TURN_LEFT => Some(State::new(Band::Stand, Mode::TurnLeft)),
            TURN_RIGHT => Some(State::new(Band::Stand, Mode::TurnRight)),
            JUMP => Some(State::AIR),
            LAND => Some(State::LAND),
            _ => None,
        }
    }

    /// Its id in the built-in graph; `None` for a state a pack adds ([`LocomotionClips::id_of`]).
    pub fn id(self) -> Option<&'static str> {
        match (self.band, self.mode) {
            (Band::Stand, Mode::Idle) => Some(IDLE),
            (Band::Stand, Mode::Move) => Some(WALK),
            (Band::Stand, Mode::Run) => Some(RUN),
            (Band::Stand, Mode::Sprint) => Some(SPRINT),
            (Band::Crouch, Mode::Idle) => Some(CROUCH_IDLE),
            (Band::Crouch, Mode::Move) => Some(CROUCH_WALK),
            (Band::Prone, Mode::Idle) => Some(PRONE_IDLE),
            (Band::Prone, Mode::Move) => Some(CRAWL),
            (Band::Stand, Mode::TurnLeft) => Some(TURN_LEFT),
            (Band::Stand, Mode::TurnRight) => Some(TURN_RIGHT),
            (_, Mode::Air) => Some(JUMP),
            (_, Mode::Land) => Some(LAND),
            _ => None,
        }
    }

    /// How it is said: `stand walk`, `prone crawl`, `jump`; a pack's state by its number.
    pub fn name(self) -> String {
        match self.id() {
            Some(_) if self == State::AIR || self == State::LAND => self.mode.name().to_string(),
            Some(_) if self == State::new(Band::Prone, Mode::Move) => {
                format!("{} {}", self.band.name(), CRAWL)
            }
            Some(_) => format!("{} {}", self.band.name(), self.mode.name()),
            None => match self.mode {
                Mode::Custom(k) => format!("state {k}"),
                _ => self.mode.name().to_string(),
            },
        }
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
    /// The posture the clip is authored for: that of the state that first took it.
    band: Band,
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

/// What a state of the machine plays: a clip family, or the stance pose when the file holds
/// none of its chain (or nothing, for a state the file cannot play at all).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Family(usize),
    Stance,
}

/// The locomotion clips of a character's file for a state machine, resolved once for the host
/// to keep per asset ([`LocomotionClips::from_clips`], [`LocomotionClips::from_clips_with`]).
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
    /// The machine the states belong to.
    machine: Arc<Machine>,
    /// Per state of the machine: what it plays.
    slots: Vec<Slot>,
    /// The stance pose the chains end in.
    stance: StanceClips,
    /// What fell back or is wrong with the file, one sentence each, for `asset.list`.
    sentences: Vec<String>,
}

/// The parameters the host feeds a locomotion graph from a motion: what the simulation says
/// of the body, by the names the built-in graph declares. A graph that declares a parameter
/// of another name gets its default.
pub fn locomotion_params(machine: &Machine, m: &Motion) -> Params {
    let mut p = Params::defaults(machine);
    p.set_number(machine, SPEED_MPS, f64::from(m.speed_mps));
    p.set_number(machine, MOVE_DIR_DEG, f64::from(m.move_dir_deg));
    p.set_number(machine, TURN_RATE_DEG, f64::from(m.turn_rate_deg));
    p.set_number(machine, UPRIGHT, f64::from(m.upright));
    p.set_number(machine, LEAN, f64::from(m.lean));
    p.set_flag(machine, GROUNDED, m.grounded);
    p.set_flag(machine, RUN_FLAG, m.run);
    p.set_flag(machine, AIMING, m.aiming);
    p
}

impl LocomotionClips {
    /// The locomotion of a character's file on the engine's own graph
    /// ([`gamecraft_project::builtin_locomotion`]): the clips of each state's chain are found
    /// by name (the first of a name), a moving one with the directional variants the file
    /// holds, and each state is given what it plays: the first clip of its chain, else the
    /// stance pose. `info` says of a clip, by name, its [`ClipInfo`] (what the file has in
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
        LocomotionClips::from_clips_with(
            skeleton,
            stance,
            clips,
            info,
            &gamecraft_project::builtin_locomotion(),
        )
    }

    /// The same on another machine: one a pack gives (`graphs/<id>.json`), which a character's
    /// model names in `extras.gamecraft.locomotion_graph`.
    pub fn from_clips_with(
        skeleton: &Skeleton,
        stance: &StanceClips,
        clips: &[Clip],
        info: &[(String, ClipInfo)],
        machine: &Machine,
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
        let any = machine.states.iter().any(|state| {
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
                machine: Arc::new(machine.clone()),
                slots: Vec::new(),
                stance: stance.clone(),
                sentences: Vec::new(),
            };
        }
        let mut families: Vec<Family> = Vec::new();
        let mut slots: Vec<Slot> = Vec::with_capacity(machine.states.len());
        let mut measured: Vec<(usize, Band)> = Vec::new();
        for state in &machine.states {
            let names = chain(state);
            let mut plays: Option<(usize, &str, usize)> = None;
            for (i, &name) in names.iter().enumerate() {
                if let Some(base) = reader.take(name) {
                    plays = Some((i, name, base));
                    break;
                }
            }
            let said = State::of_id(&state.id).map_or_else(|| state.id.clone(), State::name);
            let band = Band::from(state.band);
            let Some((i, name, base)) = plays else {
                if state.clip.is_some() && !state.optional {
                    reader.say_no_clip(&said, &names);
                }
                // The stance pose, still; or nothing to play: no transition to it is taken.
                slots.push(Slot::Stance);
                continue;
            };
            let mut directions = vec![(0.0, base)];
            for &(suffix, deg) in DIRECTIONS.iter().skip(1) {
                if let Some(clip) = reader.take(&format!("{name}{suffix}")) {
                    directions.push((deg.rem_euclid(360.0), clip));
                }
            }
            directions.sort_by(|a, b| a.0.total_cmp(&b.0));
            // The posture the clip is authored for: that of the state that first took it;
            // the head is measured where the state plays it, in the state's own band.
            let authored = families
                .iter()
                .find(|f| f.base == base)
                .map_or(band, |f| f.band);
            let family = families.len();
            families.push(Family {
                name: name.to_string(),
                base,
                directions,
                band: authored,
            });
            reader.say_fallback(&said, &names, i, authored, band);
            if state.play == Play::Loop && !measured.contains(&(family, band)) {
                measured.push((family, band));
                if let Some(played) = families.get(family) {
                    reader.say_head_miss(&said, band, played);
                }
            }
            slots.push(Slot::Family(family));
        }
        LocomotionClips {
            clips: reader.taken,
            speeds: reader.speeds,
            looped: reader.looped,
            families,
            machine: Arc::new(machine.clone()),
            slots,
            stance: stance.clone(),
            sentences: reader.sentences,
        }
    }

    /// The machine the states belong to.
    pub fn machine(&self) -> &Machine {
        &self.machine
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
            // The moments of a get-up are not the locomotion's: what the file said of them
            // stays with the rig (`crate::getup::GetUpClips`).
            get_up: Default::default(),
        })
    }

    /// The machine's state `state` is, by its place among the machine's states: a built-in
    /// state by its id, a pack's by its number.
    pub fn index_of(&self, state: State) -> Option<usize> {
        match state.mode {
            Mode::Custom(k) => {
                let k = usize::from(k);
                (k < self.machine.states.len()).then_some(k)
            }
            _ => state
                .id()
                .and_then(|id| self.machine.state(id))
                .map(|(k, _)| k),
        }
    }

    /// The state at `index` among the machine's states.
    pub fn state_at(&self, index: usize) -> State {
        let Some(def) = self.machine.states.get(index) else {
            return State::new(Band::Stand, Mode::Idle);
        };
        State::of_id(&def.id).unwrap_or_else(|| State::custom(index, Band::from(def.band)))
    }

    /// A state's id in its machine; `None` for a built-in state the machine does not have.
    pub fn id_of(&self, state: State) -> Option<&str> {
        self.index_of(state)
            .and_then(|k| self.machine.states.get(k))
            .map(|s| s.id.as_str())
    }

    /// Whether the file holds a clip for `state`: false for a turn, a jump or a landing it
    /// lacks, and for a state that fell all the way back to the stance pose.
    pub fn has(&self, state: State) -> bool {
        self.index_of(state)
            .is_some_and(|k| matches!(self.slots.get(k), Some(Slot::Family(_))))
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
        (0..self.machine.states.len())
            .filter(|k| matches!(self.slots.get(*k), Some(Slot::Family(_))))
            .map(|k| self.state_at(k))
    }

    /// What fell back or is wrong with the file, one sentence each.
    pub fn sentences(&self) -> &[String] {
        &self.sentences
    }

    /// The parameters the host feeds the machine for the motion `m`
    /// ([`locomotion_params`]).
    pub fn params_of(&self, m: &Motion) -> Params {
        locomotion_params(&self.machine, m)
    }

    fn slot(&self, state: State) -> Slot {
        self.index_of(state)
            .and_then(|k| self.slots.get(k))
            .copied()
            .unwrap_or(Slot::Stance)
    }

    /// What the state at `index` plays for the motion `m`: its sources and their shares, and
    /// how fast its clock runs. A moving state's clock runs at the simulation's speed over the
    /// speed its clips were captured at (their shares weighed), clamped; a clip that does not
    /// say plays at its own rate.
    fn blend_at(&self, index: usize, m: &Motion) -> Blend {
        let Slot::Family(f) = self.slots.get(index).copied().unwrap_or(Slot::Stance) else {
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
        let moving = self
            .machine
            .states
            .get(index)
            .is_some_and(|s| s.rate == Rate::SpeedOverDeclared);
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
        let rate = if moving && total > 0.0 {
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

    /// The pose of the state at `index` at its clock's `time_s` (seconds of the forward
    /// clip; a variant is taken at the same share of its own duration, so the directions keep
    /// step): its clips blended as [`Self::blend_at`] says, or the stance pose at the
    /// posture's upright share.
    fn pose_at(&self, rig: &Rig, index: usize, time_s: f64, blend: &Blend, m: &Motion) -> Pose {
        let period = f64::from(blend.period_s);
        let looped = self.loops_at(index);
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

    /// Whether the clip the state at `index` plays loops: what the file says of it, else the
    /// state's own rule.
    fn loops_at(&self, index: usize) -> bool {
        match self.slots.get(index) {
            Some(Slot::Family(f)) => self
                .families
                .get(*f)
                .and_then(|f| self.looped.get(f.base))
                .copied()
                .unwrap_or_else(|| {
                    self.machine
                        .states
                        .get(index)
                        .is_some_and(|s| s.play == Play::Loop)
                }),
            _ => true,
        }
    }
}

/// What the file plays for the machine's states: [`gamecraft_world::statemachine::Clips`]
/// over a [`LocomotionClips`] and the motion of the step.
struct Player<'a> {
    set: &'a LocomotionClips,
    motion: &'a Motion,
}

impl graph::Clips for Player<'_> {
    fn clip(&self, state: usize) -> Option<graph::ClipPlay> {
        let Some(Slot::Family(f)) = self.set.slots.get(state) else {
            return None;
        };
        let base = self.set.families.get(*f)?.base;
        let length_s = f64::from(self.set.clips.get(base)?.duration.max(0.0));
        Some(graph::ClipPlay {
            length_s,
            loops: self.set.loops_at(state),
        })
    }

    fn rate(&self, state: usize, _params: &Params) -> f64 {
        f64::from(self.set.blend_at(state, self.motion).rate)
    }
}

/// The clips a state's chain names, its own first: a state without a clip names none.
fn chain(state: &StateDef) -> Vec<&str> {
    state
        .clip
        .as_deref()
        .into_iter()
        .chain(state.fallback.iter().map(String::as_str))
        .collect()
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
    fn say_no_clip(&mut self, state: &str, names: &[&str]) {
        let Some(&own) = names.first() else {
            return;
        };
        self.sentences.push(format!(
            "the file has no clip `{own}` for {state}: the stance pose plays, still; author \
             `{own}`"
        ));
    }

    /// That `state` has no clip of its own: what plays instead, and what it means.
    fn say_fallback(&mut self, state: &str, names: &[&str], k: usize, band: Band, mine: Band) {
        let (Some(&own), Some(&plays)) = (names.first(), names.get(k)) else {
            return;
        };
        if plays == own {
            return;
        }
        let foreign = if band != mine {
            format!(
                ", a {} clip: the body {} while the simulation has it {}",
                band.name(),
                match band {
                    Band::Stand => "stands",
                    Band::Crouch => "crouches",
                    Band::Prone => "lies",
                },
                mine.name()
            )
        } else {
            String::new()
        };
        self.sentences.push(format!(
            "the file has no clip `{own}` for {state}: `{plays}` plays instead{foreign}; author \
             `{own}`"
        ));
    }

    /// That the clip a state plays puts the head far from where the simulation has it.
    fn say_head_miss(&mut self, state: &str, band: Band, family: &Family) {
        let Some(clip) = self.taken.get(family.base) else {
            return;
        };
        let upright = band.upright();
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
                 simulation has it while {state} plays (upright {upright:.2}): author it for \
                 that stance's height",
                family.name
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

/// What a character plays now: the host keeps one per character and steps it every frame
/// ([`LocomotionState::step`]). It holds the machine's instance (a few states and clocks) and
/// the machine it belongs to, nothing of the simulation. A new one is on the ground, so that
/// its first step is not a landing. Stepped with another machine than before, it starts anew.
#[derive(Clone, Debug, PartialEq)]
pub struct LocomotionState {
    /// The machine's own state: the layers and the parameters at the step before.
    instance: Instance,
    /// The machine the instance belongs to.
    machine: Option<Arc<Machine>>,
    /// The state now, as the last step left it.
    last: Option<State>,
    /// What the last step played: for `graph.state`.
    active: Option<Active>,
    /// The parameters of the last step: for `graph.state`.
    params: Option<Params>,
    /// The rate and the crossfade of the last step's pose: for `graph.state`.
    shown: Option<(f32, Option<f32>)>,
}

impl Default for LocomotionState {
    /// Nothing playing yet, on the ground: the first step enters a state without a fade and
    /// is no landing.
    fn default() -> Self {
        LocomotionState {
            instance: Instance::new(),
            machine: None,
            last: None,
            active: None,
            params: None,
            shown: None,
        }
    }
}

/// One state that plays after a step, for `graph.state` ([`LocomotionReport`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LocomotionLayer {
    /// Its id in its machine.
    pub id: String,
    /// How it is said: `stand walk`, `jump`, a pack's state by its id.
    pub name: String,
    /// The clip that plays for it, the forward one of its family; `None` for the stance pose.
    pub clip: Option<String>,
    /// Its share of the picture, 0 to 1; the shares of a step sum to one.
    pub share: f32,
    /// Its clock, seconds of its clip.
    pub time_s: f64,
    /// Seconds since it was entered.
    pub since_s: f64,
}

/// What the last step played, for `graph.state`: the machine, the states still playing (the
/// oldest first, the last the one now), the parameters it was fed, and what the step found
/// odd.
#[derive(Clone, Debug, PartialEq)]
pub struct LocomotionReport {
    /// The machine's id.
    pub machine: String,
    /// The states that still play.
    pub layers: Vec<LocomotionLayer>,
    /// The parameters of the last step, by name.
    pub parameters: Vec<(String, graph::Value)>,
    /// How fast the state now plays against its clip's own rate.
    pub rate: f32,
    /// How far the crossfade into the state has come, while more than one state still plays.
    pub fading: Option<f32>,
    /// What the step found odd; empty when nothing.
    pub problems: Vec<graph::Problem>,
}

impl LocomotionReport {
    /// The report as `graph.state` answers it (`docs/control-protocol.md`): the character, the
    /// machine, the layers, the parameters, the rate, the fading and the problems. One shape
    /// for every host: a picture (the command line) and a window's own frame answer from this.
    pub fn to_json(&self, entity: EntityId) -> serde_json::Value {
        let parameters: serde_json::Map<String, serde_json::Value> = self
            .parameters
            .iter()
            .map(|(name, value)| (name.clone(), value.to_json()))
            .collect();
        serde_json::json!({
            "entity": entity.0,
            "machine": self.machine,
            "layers": self
                .layers
                .iter()
                .map(|l| serde_json::json!({
                    "id": l.id,
                    "name": l.name,
                    "clip": l.clip,
                    "share": l.share,
                    "time_s": l.time_s,
                    "since_s": l.since_s,
                }))
                .collect::<Vec<_>>(),
            "parameters": parameters,
            "rate": self.rate,
            "fading": self.fading,
            "problems": self
                .problems
                .iter()
                .map(|p| p.text())
                .collect::<Vec<_>>(),
        })
    }
}

impl LocomotionState {
    /// The state now; `None` before anything was stepped.
    pub fn state(&self) -> Option<State> {
        self.last
    }

    /// Starts over in its machine, as a new one does ([`Self::default`]): nothing plays until
    /// the next step, which enters the state the motion asks for without a fade. For a
    /// character that gets up from lying (`crate::downpose`): what it blends to is what its
    /// locomotion draws, and the crossfade out of the prone state would only lag that. On the
    /// step a state is entered nothing of it plays yet, so a host that drew no frame between
    /// the down and a picture after the revive (a still, three quarters of a second on) would
    /// blend the body to the prone pose it is leaving (found on the full gate, 2026-12-09).
    pub fn restart(&mut self) {
        self.instance = Instance::new();
        self.last = None;
        self.active = None;
        self.params = None;
        self.shown = None;
    }

    /// The machine's instance: the states that still play, with their clocks.
    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    /// What the last step played (the layers and their shares); `None` before anything was
    /// stepped.
    pub fn active(&self) -> Option<&Active> {
        self.active.as_ref()
    }

    /// The id of the machine it runs, when it was stepped.
    pub fn machine_id(&self) -> Option<&str> {
        self.machine.as_ref().map(|m| m.id.as_str())
    }

    /// What the last step played, for `graph.state`; `None` before anything was stepped.
    pub fn report(&self, set: &LocomotionClips) -> Option<LocomotionReport> {
        let active = self.active.as_ref()?;
        let params = self.params.as_ref()?;
        let (rate, fading) = self.shown?;
        let layers = active
            .layers
            .iter()
            .map(|l| {
                let state = set.state_at(l.state);
                let id = set.id_of(state).unwrap_or_default().to_string();
                LocomotionLayer {
                    id: id.clone(),
                    // A pack's state is said by its id; a built-in one as it always was.
                    name: match state.mode {
                        Mode::Custom(_) => id,
                        _ => state.name(),
                    },
                    clip: set.plays(state).map(str::to_string),
                    share: l.share,
                    time_s: l.time_s,
                    since_s: l.since_s,
                }
            })
            .collect();
        Some(LocomotionReport {
            machine: self.machine_id().unwrap_or_default().to_string(),
            layers,
            parameters: params
                .entries(&set.machine)
                .into_iter()
                .map(|(name, v)| (name.to_string(), v))
                .collect(),
            rate,
            fading,
            problems: active.problems.clone(),
        })
    }

    /// One frame: the machine is run one step with the parameters of the `motion`
    /// ([`locomotion_params`]) and what the file plays; a new state fades in over its
    /// transition's fade ([`FADE_S`]), every state still playing runs its clock for `dt_s`
    /// seconds (a `dt_s` that is not a positive finite number is 0), and their clips are
    /// blended into the pose to draw, under the posture. The first step enters a state
    /// without a fade. Deterministic: the same motions and steps give the same bits.
    pub fn step(
        &mut self,
        set: &LocomotionClips,
        skeleton: &Skeleton,
        motion: &Motion,
        dt_s: f64,
    ) -> LocomotionPose {
        self.step_with(set, skeleton, motion, &[], dt_s)
    }

    /// One step of the machine alone, no pose taken: a tick that is not drawn
    /// ([`crate::gait`]).
    pub(crate) fn run(&mut self, set: &LocomotionClips, motion: &Motion, dt_s: f64) {
        self.advance(set, &motion.sane(), &[], dt_s);
    }

    /// Runs the machine for `dt_s` on a sane motion ([`Self::step_with`]): what plays now.
    fn advance(
        &mut self,
        set: &LocomotionClips,
        m: &Motion,
        extra: &[(&str, graph::Value)],
        dt_s: f64,
    ) -> Active {
        if !self
            .machine
            .as_ref()
            .is_some_and(|mine| Arc::ptr_eq(mine, &set.machine))
        {
            *self = LocomotionState {
                machine: Some(Arc::clone(&set.machine)),
                ..LocomotionState::default()
            };
        }
        let mut params = set.params_of(m);
        for (name, value) in extra {
            params.set(&set.machine, name, *value);
        }
        let player = Player { set, motion: m };
        let active = self.instance.step(&set.machine, &player, &params, dt_s);
        self.last = Some(set.state_at(active.current().unwrap_or(0)));
        self.params = Some(params);
        active
    }

    /// [`Self::step`] with values for parameters of a pack's graph the motion does not carry
    /// (`wounded`, say), set by name over what the motion gives; a name the machine does not
    /// declare changes nothing.
    pub fn step_with(
        &mut self,
        set: &LocomotionClips,
        skeleton: &Skeleton,
        motion: &Motion,
        extra: &[(&str, graph::Value)],
        dt_s: f64,
    ) -> LocomotionPose {
        let m = motion.sane();
        let active = self.advance(set, &m, extra, dt_s);
        let current = active.current().unwrap_or(0);

        // What each state that counts plays; the pose, blended oldest first.
        let mut weights: Vec<Weight> = Vec::new();
        let mut pose: Option<Pose> = None;
        let mut layers: Vec<Made> = Vec::with_capacity(active.layers.len());
        let mut mixed = 0.0f32;
        for layer in &active.layers {
            if layer.share <= 0.0 {
                continue;
            }
            let blend = set.blend_at(layer.state, &m);
            for src in &blend.sources {
                weights.push(Weight {
                    source: src.source,
                    weight: src.weight * layer.share,
                });
            }
            let next = set.pose_at(&skeleton.rig, layer.state, layer.time_s, &blend, &m);
            // The posture its clip was made for; the stance pose is made for this one.
            let band = match set.slots.get(layer.state) {
                Some(Slot::Family(f)) => set.families.get(*f).map(|f| f.band),
                _ => None,
            };
            let (upright, lies) = band.map_or_else(
                || (m.upright, lying_share(m.upright)),
                |band| (band.upright(), f32::from(band == Band::Prone)),
            );
            layers.push(Made {
                upright,
                lying: lies,
                share: layer.share,
                holds: Holds::of(skeleton, &next),
            });
            let total = mixed + layer.share;
            pose = Some(match pose {
                None => next,
                Some(acc) => {
                    let t = if total > 0.0 {
                        layer.share / total
                    } else {
                        0.0
                    };
                    acc.blend(&next, t)
                }
            });
            mixed = total;
        }
        let pose = pose.unwrap_or_else(|| Pose::rest(&skeleton.rig));
        // One pose alone is the blend.
        let blend = match layers.as_slice() {
            [one] => one.holds,
            _ => Holds::of(skeleton, &pose),
        };
        let made_for = MadeFor::of(&layers, blend);
        let drawn = skeleton.in_posture(&pose, &m);

        // What the state now plays.
        let fading = if active.layers.len() > 1 {
            active.layers.last().map(|l| l.share)
        } else {
            None
        };
        let time_s = active.layers.last().map_or(0.0, |l| l.time_s);
        // The rate of the state now, from the step it is entered on (its share may be 0 then).
        let rate = active
            .layers
            .last()
            .map_or(1.0, |l| set.blend_at(l.state, &m).rate);
        let state = set.state_at(current);
        self.active = Some(active);
        self.shown = Some((rate, fading));
        LocomotionPose {
            drawn,
            weights,
            made_for,
            state,
            rate,
            time_s,
            fading,
        }
    }
}

/// What a character's locomotion draws at a moment ([`LocomotionState::step`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LocomotionPose {
    /// What to draw: the blended clips under the posture, and the fit (the character's
    /// height, a lying body's eyes at the simulation's reach).
    pub drawn: StancePose,
    /// What was blended, over every clip that plays now ([`Source`]): sums to one.
    pub weights: Vec<Weight>,
    /// The posture the clips that play were made for, by their shares: what is drawn is this
    /// one, wherever the simulation's posture is on its way ([`Skeleton::follow_eye`]).
    pub made_for: MadeFor,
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

/// The posture a blend of clips was made for. A clip is made for one notch of the ladder, its
/// band's ([`Band::upright`]), and stands at that height whatever the simulation's posture is;
/// the stance pose is made for the posture itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MadeFor {
    /// The upright share.
    pub upright: f32,
    /// How far of the reach of a body that lies the poses do not have themselves, 0 to 1: a
    /// pose that lies has its eyes put at the reach by how far its pelvis lies
    /// ([`Skeleton::in_posture`]).
    pub short: f32,
    /// How far the pelvis of the blend is from lying: 1 upright, 0 flat on the ground.
    pub stands: f32,
    /// How far the eye of the blend is from the line between the eyes of the poses blended,
    /// the model's units: two stances blended joint by joint swing the head through an arc.
    /// Zero while everything that plays is made for one stance.
    pub off: Vec3,
}

/// One pose of a blend: the posture it was made for, how much it counts, and what it has.
struct Made {
    upright: f32,
    /// How far that posture lies, as the simulation counts it (`Posture::lying`).
    lying: f32,
    share: f32,
    holds: Holds,
}

/// How far a posture lies, 0 to 1, as the simulation counts it (`Posture::lying`).
fn lying_share(upright: f32) -> f32 {
    let posture = gamecraft_sim::stance::Posture {
        upright: f64::from(upright),
        ..Default::default()
    };
    posture.lying() as f32
}

/// Where a pose has its eye by itself, without the reach, and how far its pelvis is from
/// lying.
#[derive(Clone, Copy)]
struct Holds {
    eye: Vec3,
    stands: f32,
}

impl Holds {
    fn of(skeleton: &Skeleton, pose: &Pose) -> Holds {
        let globals = skeleton.rig.space(&pose.locals);
        let stands = 1.0 - lying(&globals, skeleton.node(skeleton.roles.hips));
        let at = skeleton
            .node(skeleton.roles.eye)
            .map_or(Vec3::ZERO, |eye| origin(&globals, eye));
        Holds {
            eye: Vec3::new(at.x, at.y, stands * at.z),
            stands,
        }
    }
}

impl MadeFor {
    /// What the poses of `layers` were made for, blended by their shares into one that has
    /// `blend`.
    fn of(layers: &[Made], blend: Holds) -> MadeFor {
        let total: f32 = layers.iter().map(|l| l.share).sum();
        let mut out = MadeFor {
            upright: 0.0,
            short: 0.0,
            stands: blend.stands,
            off: Vec3::ZERO,
        };
        let Some(first) = layers.first().filter(|_| total > 0.0) else {
            out.upright = POSE_STAND_UPRIGHT;
            return out;
        };
        let one_stance = layers.iter().all(|l| l.upright == first.upright);
        if one_stance {
            out.upright = first.upright;
            out.short = first.lying * blend.stands;
            return out;
        }
        out.off = -blend.eye;
        for l in layers {
            let share = l.share / total;
            out.upright += share * l.upright;
            out.short += share * l.lying * l.holds.stands;
            out.off += share * l.holds.eye;
        }
        out
    }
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

    /// The built-in graph is the old one and, since 2026-12-23, the sprint: every state's chain
    /// starts with its band's own clip, the optional ones (turns, jump, land, sprint) have a
    /// single clip, only the idles end in the stance pose, the twelve clips are distinct, and the thresholds are the constants
    /// above, to the bit.
    #[test]
    fn the_builtin_graph_is_the_old_one() {
        let machine = gamecraft_project::builtin_locomotion();
        let mut names: Vec<&str> = Vec::new();
        for state in &machine.states {
            let chain = chain(state);
            assert!(!chain.is_empty(), "{}", state.id);
            let own = State::of_id(&state.id).unwrap_or_else(|| panic!("{}", state.id));
            assert_eq!(Band::from(state.band), own.band, "{}", state.id);
            assert_eq!(own.id(), Some(chain[0]), "{}", state.id);
            let optional = matches!(
                own.mode,
                Mode::Air | Mode::Land | Mode::TurnLeft | Mode::TurnRight | Mode::Sprint
            );
            // Only the idles fall back to the stance pose: a gait, a turn, a jump or a
            // landing without a clip of its chain is never entered, as before.
            assert_eq!(
                state.last_resort,
                if own.mode == Mode::Idle {
                    graph::LastResort::Stance
                } else {
                    graph::LastResort::None
                },
                "{}",
                state.id
            );
            assert_eq!(state.optional, optional, "{}", state.id);
            if optional {
                assert_eq!(chain.len(), 1, "{}", state.id);
            }
            assert_eq!(
                state.play,
                if matches!(own.mode, Mode::Air | Mode::Land) {
                    Play::OnceHold
                } else {
                    Play::Loop
                },
                "{}",
                state.id
            );
            names.extend(chain);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 12, "twelve distinct clips");
        assert_eq!(machine.states.len(), 12);
        assert_eq!(State::LAND.name(), "land");
        assert_eq!(State::new(Band::Prone, Mode::Move).name(), "prone crawl");
        assert_eq!(State::new(Band::Crouch, Mode::Idle).name(), "crouch idle");
        assert_eq!(State::custom(3, Band::Stand).name(), "state 3");
        assert_eq!(listed(&["a".into()]), "a");
        assert_eq!(listed(&["a".into(), "b".into()]), "a and b");
        assert_eq!(listed(&["a".into(), "b".into(), "c".into()]), "a, b and c");
        assert_eq!(listed(&[]), "");
        // The thresholds are the constants', written exactly: the f32 values widened.
        let value = |to: &str, param: &str| -> f64 {
            machine
                .transitions
                .iter()
                .find(|t| t.to == to && t.from == graph::ANY && t.when.len() == 2)
                .and_then(|t| t.when.iter().find(|c| c.param == param))
                .and_then(|c| c.value.number())
                .unwrap_or_else(|| panic!("{to} {param}"))
        };
        assert_eq!(value(WALK, SPEED_MPS), f64::from(IDLE_SPEED_MPS));
        assert_eq!(value(CRAWL, UPRIGHT), f64::from(PRONE_BELOW));
        assert_eq!(value(CROUCH_WALK, UPRIGHT), f64::from(CROUCH_BELOW));
        let turn = |to: &str| {
            machine
                .transitions
                .iter()
                .find(|t| t.to == to && t.from == graph::ANY)
                .and_then(|t| t.when.iter().find(|c| c.param == TURN_RATE_DEG))
                .and_then(|c| c.value.number())
                .unwrap_or_else(|| panic!("{to}"))
        };
        assert_eq!(turn(TURN_LEFT), f64::from(TURN_RATE_DPS));
        assert_eq!(turn(TURN_RIGHT), -f64::from(TURN_RATE_DPS));
        let sprint = |from: &str| {
            machine
                .transitions
                .iter()
                .find(|t| t.to == SPRINT && t.from == from)
                .and_then(|t| t.when.iter().find(|c| c.param == SPEED_MPS))
                .and_then(|c| c.value.number())
        };
        assert_eq!(sprint(graph::ANY), Some(f64::from(SPRINT_MPS)));
        assert_eq!(sprint(SPRINT), Some(f64::from(SPRINT_STOP_MPS)));
        assert_eq!(machine.fade_s, FADE_S);
    }
}
