//! Stance, adjustable stance height, leaning and free look (`docs/design/stance.md`).
//!
//! A character's **posture** ([`Posture`]) is state of the simulation, not of the document: how
//! upright its body is (`upright`, a share of its standing height), how far it leans (`lean`,
//! -1 left to 1 right) and where its head turns apart from its body (`head_yaw_deg`,
//! `head_pitch_deg`). An [`Input`](crate::Input) says where the posture should go; every tick
//! [`Posture::step`] moves it there at a limited rate, so a stance change, a lean or a turn of
//! the head can be seen and countered.
//!
//! # The ladder
//!
//! Nine notches, from flat on the ground to standing tall, each an upright share
//! ([`NOTCHES`]): prone has two (flat, up on the elbows), crouch three (low, middle, high) and
//! stand four (lowest to tallest). A stance asked for by name goes to standing tall, the
//! middle crouch and prone up on the elbows. `stance` names a band of the ladder, `stance_height`
//! says where the body is between that band's lowest notch (0) and its highest (1), clamped while
//! it is between two bands.
//!
//! # What follows from the posture
//!
//! | | standing | crouched | prone |
//! |---|---|---|---|
//! | upright share of `height_m` and `eye_height_m` | 0.80 to 1.00 | 0.45 to 0.65 | 0.10 to 0.20 |
//! |   asked for by name | 1.00 | 0.55 | 0.20 |
//! | the body | upright | upright | lying along the facing, its head end 1.2 m ahead |
//! | speed, a share of the walk | 0.90 to 1.00, running allowed | 0.55 to 0.65 | 0.15 to 0.25 |
//! |   asked for by name | 1.00 | 0.60 | 0.25 |
//! | jump | allowed | refused | refused |
//! | dispersion of a shot | x1 | x0.7 | x0.5 |
//! | the head turns | +-100 degrees | +-100 degrees | +-60 degrees |
//!
//! Everything between two notches is interpolated, so a character half way down is half way
//! slower and half way lower. A character that is not standing still shoots worse: walking
//! multiplies the dispersion by 1.5 and running by 2. A lean moves the eye, the shoulders and
//! the muzzle [`LEAN_SHIFT_M`] sideways; the feet stay. The weapon a body carries keeps its
//! place relative to the eyes, and a body that lies brings it level with its bore
//! ([`Posture::lying`], `parts::carried`); the first person's picture takes the same share
//! from [`Posture::lying`] (`docs/design/held-weapon.md`, *Lying*).

use gamecraft_math::{DVec3, Portable, yaw_forward};

/// How far the view of a body that falls rolls with it at the most, degrees, while the body
/// moves ([`Laid::eye_roll_deg`]): a quarter of the way to lying on a side, so that a host
/// keeps its feet under it; at rest the view is level and free.
pub const EYE_ROLL_HELD_DEG: f64 = 30.0;
use gamecraft_world::Character;
use serde::{Deserialize, Serialize};

use crate::seats::BodyPlace;
use crate::{Input, MAX_PITCH_DEG, perception::CHEST_SHARE};

/// The upright shares of the nine notches of the ladder, from flat on the ground (prone, the
/// lowest notch) to standing tall: prone 2, crouch 3, stand 4.
pub const NOTCHES: [f64; 9] = [
    0.10,
    0.20,
    0.45,
    0.55,
    0.65,
    0.80,
    0.80 + 0.2 / 3.0,
    0.80 + 0.4 / 3.0,
    1.0,
];

/// How fast the body rises or sinks while more upright than the highest crouch (between
/// standing and crouching), share per second.
pub const RISE_FAST_PER_S: f64 = 2.0;
/// How fast the body rises or sinks at or below the highest crouch (kneeling down to the
/// ground and getting up), share per second.
pub const RISE_SLOW_PER_S: f64 = 0.45;
/// How fast the lean changes, -1 to 1 per second (the whole range in 0.25 s).
pub const LEAN_RATE_PER_S: f64 = 8.0;
/// How fast the head turns, degrees per second.
pub const HEAD_RATE_DEG_PER_S: f64 = 400.0;
/// How far the eye, the shoulders and the muzzle move sideways at a full lean, metres.
pub const LEAN_SHIFT_M: f64 = 0.35;
/// How far the eye of a lying body stays over the ground under its head end, metres: on a
/// slope the feet come off their own ground by the rise under the body, less the eye's height
/// and this.
pub const LYING_CLEARANCE_M: f64 = 0.05;
/// How far the head may turn from the body's facing, standing or crouched, degrees.
pub const HEAD_YAW_LIMIT_DEG: f64 = 100.0;
/// How far the head may turn from the body's facing when prone, degrees.
pub const HEAD_YAW_LIMIT_PRONE_DEG: f64 = 60.0;
/// The walking speed multiplies a launcher's dispersion by this much; running (twice the
/// walk and beyond) by twice it.
pub const MOTION_SPREAD: f64 = 0.5;
/// How far the eye keeps from what is solid and from the ground, metres: a lean and a rise
/// stop where the head would come closer. At least the near plane of a picture through a
/// character's eyes (the renderer's 0.01 m, which a test of the window compares with this),
/// so the near plane never cuts into a wall.
pub const EYE_CLEARANCE_M: f64 = 0.12;

/// A point of a line: an upright share and the value there.
type Point = (f64, f64);

/// The speed, as a share of the walking speed, at the upright shares it is named for; standing
/// tall keeps the whole walking speed.
const SPEED_SHARE: [Point; 7] = [
    (0.10, 0.15),
    (0.20, 0.25),
    (0.45, 0.55),
    (0.55, 0.60),
    (0.65, 0.65),
    (0.80, 0.90),
    (1.0, 1.0),
];
/// The dispersion of a still character, as a multiple of its launcher's, at the upright shares
/// it is named for; standing (0.80 and up) is exactly the launcher's own.
const SPREAD_SHARE: [Point; 5] = [
    (0.10, 0.5),
    (0.20, 0.5),
    (0.55, 0.7),
    (0.80, 1.0),
    (1.0, 1.0),
];

/// Below this upright share a body counts as prone, from [`CROUCH_BELOW`] as standing: the
/// middle between the neighbouring stances' nearest notches.
const PRONE_BELOW: f64 = 0.5 * (0.20 + 0.45);
const CROUCH_BELOW: f64 = 0.5 * (0.65 + 0.80);

/// One of the three stances of the ladder, by name as a command gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    /// Upright: the four highest notches.
    #[default]
    Stand,
    /// Knees bent: the three notches in the middle.
    Crouch,
    /// On the ground: the two lowest notches.
    Prone,
}

impl Stance {
    /// The three stances, from the ground up.
    pub const ALL: [Stance; 3] = [Stance::Prone, Stance::Crouch, Stance::Stand];

    /// The name, as a command gives and a JSON shows it.
    pub fn name(self) -> &'static str {
        match self {
            Stance::Stand => "stand",
            Stance::Crouch => "crouch",
            Stance::Prone => "prone",
        }
    }

    /// The stance of a name (`stand`, `crouch`, `prone`); `None` for any other.
    pub fn parse(name: &str) -> Option<Stance> {
        Stance::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The index of the stance's lowest notch in [`NOTCHES`], and how many it has.
    pub fn notches(self) -> (usize, usize) {
        match self {
            Stance::Prone => (0, 2),
            Stance::Crouch => (2, 3),
            Stance::Stand => (5, 4),
        }
    }

    /// The upright share of the stance's `k`-th notch (0 its lowest); `None` beyond its last.
    pub fn upright_of_notch(self, k: usize) -> Option<f64> {
        let (first, count) = self.notches();
        (k < count)
            .then(|| NOTCHES.get(first + k).copied())
            .flatten()
    }

    /// The upright shares of the stance's lowest and highest notch.
    fn ends(self) -> (f64, f64) {
        let count = self.notches().1;
        (
            self.upright_of_notch(0).unwrap_or(1.0),
            self.upright_of_notch(count - 1).unwrap_or(1.0),
        )
    }

    /// The index of the stance's lowest notch.
    pub fn first_notch(self) -> usize {
        self.notches().0
    }

    /// The notch a stance is asked for by name: standing tall, the middle crouch (knees bent,
    /// the usual crouch) and prone up on the elbows.
    pub fn default_notch(self) -> usize {
        match self {
            Stance::Stand => 8,
            Stance::Crouch => 3,
            Stance::Prone => 1,
        }
    }

    /// The height within the stance of its [`default notch`](Stance::default_notch).
    pub fn default_height(self) -> f64 {
        notch_height(self.default_notch())
    }

    /// The body asked for by name: the posture of the stance's default notch, upright in
    /// itself (no lean) and the head straight. What a place is judged as that asks for this
    /// stance ([`crate::cover`]).
    pub fn posture(self) -> Posture {
        Posture {
            upright: notch_upright(self.default_notch()),
            lean: 0.0,
            head_yaw_deg: 0.0,
            head_pitch_deg: 0.0,
            laid: None,
        }
    }

    /// The upright share of the body asked for by name ([`Stance::posture`]).
    pub fn upright(self) -> f64 {
        notch_upright(self.default_notch())
    }

    /// The upright share at `height` within the stance (0 its lowest notch, 1 its highest):
    /// linear in between, and exactly the notch's own share at 0 and 1.
    pub fn upright_at(self, height: f64) -> f64 {
        let (low, high) = self.ends();
        if height >= 1.0 {
            return high;
        }
        if height <= 0.0 {
            return low;
        }
        low + (high - low) * height
    }

    /// The stance whose band of the ladder `upright` is in: a body between two stances counts
    /// as the one it is nearer to.
    pub fn of_upright(upright: f64) -> Stance {
        if upright < PRONE_BELOW {
            Stance::Prone
        } else if upright < CROUCH_BELOW {
            Stance::Crouch
        } else {
            Stance::Stand
        }
    }
}

/// The height within its stance of the notch `notch` (0 the stance's lowest, 1 its highest):
/// what an input's `stance` and `stance_height` say for it; 1 for a notch that does not exist.
pub fn notch_height(notch: usize) -> f64 {
    for stance in Stance::ALL {
        let (first, count) = stance.notches();
        if notch >= first && notch < first + count {
            return if count > 1 {
                (notch - first) as f64 / (count - 1) as f64
            } else {
                1.0
            };
        }
    }
    1.0
}

/// The notch an input asks for: the one nearest to `height` within `stance`.
pub fn notch_of(stance: Stance, height: f64) -> usize {
    let (first, count) = stance.notches();
    if !height.is_finite() {
        return first + count - 1;
    }
    let k = (height.clamp(0.0, 1.0) * (count - 1) as f64).round();
    first + (k as usize).min(count - 1)
}

/// The upright share of the notch `notch`; standing tall for a notch that does not exist.
pub fn notch_upright(notch: usize) -> f64 {
    NOTCHES.get(notch).copied().unwrap_or(1.0)
}

/// The notch a character with a broken leg is kept at ([`NOTCHES`]): prone, up on the elbows,
/// the stance `prone` by name, so that it can still crawl and shoot. A leg that carries no
/// weight puts the body there at once ([`Posture::dropped`]) and the body rises no further
/// while the bone is broken ([`crate::zones::Limbs::rise_ceiling`]): an input that asks for
/// more is held there, not refused, so a script that keeps asking to stand loses nothing else.
pub const BROKEN_LEG_NOTCH: usize = 1;

/// The upright share of [`BROKEN_LEG_NOTCH`].
pub fn broken_leg_upright() -> f64 {
    notch_upright(BROKEN_LEG_NOTCH)
}

/// Where a character's body is: how upright, how far it leans, and where its head turns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posture {
    /// How upright the body is: a share of its standing `height_m`, 0.10 (flat on the
    /// ground) to 1.0 (standing tall).
    pub upright: f64,
    /// -1 (leaning left) to 1 (leaning right), 0 upright.
    pub lean: f64,
    /// Where the head looks apart from the body's facing: degrees counter-clockwise from it
    /// (negative turns the head to the right), within the limit of the stance.
    pub head_yaw_deg: f64,
    /// Where the head looks, degrees up from level, -89 to 89.
    pub head_pitch_deg: f64,
    /// Where its body lies while it has fallen (`crate::collapse`, `docs/design/death.md`):
    /// what is met of it then, in place of the body its posture gives. `None` for every
    /// character that is up, and for one whose `character` has no `collapse`.
    pub laid: Option<Laid>,
}

/// Where a fallen body is, from the character's `position`: the box of its fall, and what a
/// round, a query and an eye read of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    /// The middle of its sole, metres from the character's position.
    pub sole: [f64; 3],
    /// From the sole to the crown, a unit vector.
    pub up: [f64; 3],
    /// Out of its chest, a unit vector square to `up`.
    pub front: [f64; 3],
    /// Across the body, sole to crown, back to chest, metres.
    pub size: [f64; 3],
}

impl Laid {
    /// How far the view of the body rolls with it, degrees, for the eye of one that lies
    /// where the body does (`docs/design/death.md`, *The picture*): the lean of its shoulder
    /// line from the horizon, the box's tilt about its own length. Positive rolls the body's
    /// right ear down. Held to [`EYE_ROLL_HELD_DEG`] while the body moves; a body at rest
    /// (`resting`) holds nothing, and its view is level. Pure: it reads the box and nothing
    /// else.
    pub fn eye_roll_deg(&self, resting: bool) -> f64 {
        if resting {
            return 0.0;
        }
        let up = DVec3::from_array(self.up);
        let front = DVec3::from_array(self.front);
        let across = front.cross(up);
        if !(across.is_finite() && across.length_squared() > 1e-12) {
            return 0.0;
        }
        let lean = (-across.normalize().y).clamp(-1.0, 1.0);
        if !lean.is_finite() {
            return 0.0;
        }
        gamecraft_math::rad_to_deg(lean.pasin()).clamp(-EYE_ROLL_HELD_DEG, EYE_ROLL_HELD_DEG)
    }

    /// The point `along` metres from the sole to the crown, of a character at `position`.
    pub fn at(&self, position: [f64; 3], along: f64) -> [f64; 3] {
        let ([px, py, pz], [sx, sy, sz], [ux, uy, uz]) = (position, self.sole, self.up);
        [
            px + sx + ux * along,
            py + sy + uy * along,
            pz + sz + uz * along,
        ]
    }

    /// The capsule along the box: the centres of its end spheres and its radius, at most the
    /// character's own, from the sole to the crown.
    pub fn capsule(&self, position: [f64; 3], radius_m: f64) -> ([f64; 3], [f64; 3], f64) {
        let [_, length, _] = self.size;
        let radius = radius_m.min(0.5 * length);
        (
            self.at(position, radius),
            self.at(position, length - radius),
            radius,
        )
    }
}

impl Default for Posture {
    /// Standing tall, not leaning, the head straight: what every character starts as, and
    /// what no world says and no hash writes.
    fn default() -> Posture {
        Posture {
            upright: 1.0,
            lean: 0.0,
            head_yaw_deg: 0.0,
            head_pitch_deg: 0.0,
            laid: None,
        }
    }
}

/// Where a `point` of the body of a character that is down lies: the body as its posture has it,
/// with its feet at `position` and facing `yaw_deg`, turned a quarter about the way it faces on
/// to its left side, and lifted by the character's `radius_m` so that the side rests on the
/// ground. The picture draws the body by the same turn (`gamecraft-render`, `lying`), so a
/// round meets it where it is seen.
pub(crate) fn on_its_side(
    position: [f64; 3],
    yaw_deg: f64,
    radius_m: f64,
    point: [f64; 3],
) -> [f64; 3] {
    let [x, y, z] = position;
    let [dx, dy, dz] = turned_on_its_side(yaw_deg, [point[0] - x, point[1] - y, point[2] - z]);
    [x + dx, y + radius_m + dy, z + dz]
}

/// A `way` of a body that faces `yaw_deg` once the body lies on its left side
/// ([`on_its_side`]): what was up points to its left, its right side to the sky, and the way
/// it faced stays.
pub(crate) fn turned_on_its_side(yaw_deg: f64, way: [f64; 3]) -> [f64; 3] {
    let f = yaw_forward(yaw_deg);
    let (rx, rz) = (-f.z, f.x);
    let [x, up, z] = way;
    let right = x * rx + z * rz;
    [x - (right + up) * rx, right, z - (right + up) * rz]
}

impl Posture {
    /// Whether this is the default posture (standing tall, no lean, the head straight).
    pub fn is_default(&self) -> bool {
        *self == Posture::default()
    }

    /// This posture with a broken leg: the body lies at once where a leg that carries no
    /// weight puts it ([`broken_leg_upright`]: prone, up on the elbows), lower if it lay lower
    /// already; its lean and where it looks are kept.
    pub(crate) fn dropped(&self) -> Posture {
        Posture {
            upright: self.upright.min(broken_leg_upright()),
            ..*self
        }
    }

    /// The stance the body is in ([`Stance::of_upright`]).
    pub fn stance(&self) -> Stance {
        Stance::of_upright(self.upright)
    }

    /// Where the body is between its stance's lowest notch (0) and its highest (1); clamped
    /// while it is between two stances.
    pub fn stance_height(&self) -> f64 {
        let stance = self.stance();
        let count = stance.notches().1;
        // On a notch: exactly its height (what an input asks for with it).
        for k in 0..count {
            if stance.upright_of_notch(k) == Some(self.upright) {
                return (k as f64 / (count - 1) as f64).clamp(0.0, 1.0);
            }
        }
        let (low, high) = stance.ends();
        if high > low {
            ((self.upright - low) / (high - low)).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// The height of the body's collider, metres: the upright share of the standing height.
    pub fn collider_height(&self, character: &Character) -> f64 {
        self.upright * character.height_m
    }

    /// How high the eye is over the feet, metres: the upright share of `eye_height_m`.
    pub fn eye_height(&self, character: &Character) -> f64 {
        self.upright * character.eye_height_m
    }

    /// How far the body lies, for what it carries and where its eyes are: 1 from prone's
    /// highest notch down (up on the elbows, and flat), 0 from the crouch's lowest notch up,
    /// and by share in between as the body goes down and comes up. Worked out here only:
    /// the reach of the eyes ahead of the feet ([`Posture::reach`]), the frame of the weapon
    /// the body carries ([`crate::parts::carried`]) and the first person's picture, which
    /// rests a lying body's weapon at the height of its sight (`docs/design/held-weapon.md`,
    /// *Lying*), all take it from here, so the simulation and the picture cannot disagree.
    /// 0 for an upright share that is not a number.
    pub fn lying(&self) -> f64 {
        let (_, prone_high) = Stance::Prone.ends();
        let (crouch_low, _) = Stance::Crouch.ends();
        if !(prone_high < crouch_low && self.upright.is_finite()) {
            return 0.0;
        }
        ((crouch_low - self.upright) / (crouch_low - prone_high)).clamp(0.0, 1.0)
    }

    /// How far the body lies along the ground ahead of its feet, metres: 0 upright, and
    /// `height - 2 * radius` once it is prone up on the elbows (the body's length without its
    /// head and feet). It grows between the lowest crouch and prone, by [`Posture::lying`].
    pub fn reach(&self, character: &Character) -> f64 {
        self.lying() * (character.height_m - 2.0 * character.radius_m).max(0.0)
    }

    /// Where the eye is: above the feet by the upright share of `eye_height_m`, ahead by
    /// [`Posture::reach`] when lying, and [`LEAN_SHIFT_M`] to the right (or left) at a full
    /// lean. The muzzle is the same point.
    pub fn eye(&self, position: [f64; 3], yaw_deg: f64, character: &Character) -> [f64; 3] {
        if let Some(laid) = &self.laid {
            let share = (character.eye_height_m / character.height_m).clamp(0.0, 1.0);
            return laid.at(position, laid.size[1] * share);
        }
        let [x, y, z] = position;
        let up = self.eye_height(character);
        let reach = self.reach(character);
        if self.lean == 0.0 && reach == 0.0 {
            return [x, y + up, z];
        }
        let f = yaw_forward(yaw_deg);
        let (rx, rz) = (-f.z, f.x);
        let side = self.lean * LEAN_SHIFT_M;
        [
            x + rx * side + f.x * reach,
            y + up,
            z + rz * side + f.z * reach,
        ]
    }

    /// The chest: the eye's height at 65 % of the collider, shifted sideways with the lean
    /// and ahead when lying, as the body is; of a body that fell, on its box at
    /// [`CHEST_SHARE`] of its length ([`Posture::eye`]).
    pub fn chest(&self, position: [f64; 3], yaw_deg: f64, character: &Character) -> [f64; 3] {
        if let Some(laid) = &self.laid {
            return laid.at(position, laid.size[1] * CHEST_SHARE);
        }
        let [x, y, z] = position;
        let up = self.upright * character.height_m * CHEST_SHARE;
        let reach = self.reach(character);
        if self.lean == 0.0 && reach == 0.0 {
            return [x, y + up, z];
        }
        let f = yaw_forward(yaw_deg);
        let (rx, rz) = (-f.z, f.x);
        let side = self.lean * LEAN_SHIFT_M;
        // The chest is above the hips: most of the lean, most of the way to the head end.
        [
            x + rx * side * 0.8 + f.x * reach * 0.8,
            y + up,
            z + rz * side * 0.8 + f.z * reach * 0.8,
        ]
    }

    /// The capsule a shot meets: the centres of its end spheres and its radius. Upright it is
    /// the capsule every world had (the feet to `height_m`, `radius_m` wide); lying it runs
    /// from the feet to the head end, as thin as half the body's height.
    pub fn capsule(
        &self,
        position: [f64; 3],
        yaw_deg: f64,
        character: &Character,
    ) -> ([f64; 3], [f64; 3], f64) {
        let [x, y, z] = position;
        let height = self.collider_height(character);
        let radius = if self.reach(character) > 0.0 {
            character.radius_m.min(0.5 * height)
        } else {
            character.radius_m
        };
        let top = y + (height - radius).max(radius);
        let reach = self.reach(character);
        if self.lean == 0.0 && reach == 0.0 {
            return ([x, y + radius, z], [x, top, z], radius);
        }
        let f = yaw_forward(yaw_deg);
        let (rx, rz) = (-f.z, f.x);
        let side = self.lean * LEAN_SHIFT_M;
        (
            [x, y + radius, z],
            [
                x + rx * side + f.x * reach,
                top,
                z + rz * side + f.z * reach,
            ],
            radius,
        )
    }

    /// The capsule of the body as it is in the world: [`Posture::capsule`], and of a character
    /// that is `down` that capsule where it lies on its side ([`on_its_side`]); of one in a
    /// seat the seated capsule, up or down ([`SeatedPlace::capsule`]). `place` says which
    /// ([`crate::seats::place_of`], the one place that knows a seat). What a round, the
    /// queries and the physics meet of a character.
    pub fn body_capsule(
        &self,
        position: [f64; 3],
        yaw_deg: f64,
        character: &Character,
        place: BodyPlace,
    ) -> ([f64; 3], [f64; 3], f64) {
        match place {
            BodyPlace::Seated(seat) => seat.capsule(character),
            BodyPlace::OnFoot { down } => {
                let (a, b, radius) = self.capsule(position, yaw_deg, character);
                if !down {
                    return (a, b, radius);
                }
                if let Some(laid) = &self.laid {
                    return laid.capsule(position, character.radius_m);
                }
                let lay = |point| on_its_side(position, yaw_deg, character.radius_m, point);
                (lay(a), lay(b), radius)
            }
        }
    }

    /// The eye of the body as it is in the world ([`Posture::body_capsule`]): where its
    /// posture puts it ([`Posture::eye`]), and of a character that is `down` without a box
    /// that same point turned on to its side, as the capsule is turned. What sees, hears
    /// and is seen of a character: the eye of its capsule. Of one in a seat, the seated eye,
    /// lower while it slumps ([`SeatedPlace::eye`]).
    pub fn body_eye(
        &self,
        position: [f64; 3],
        yaw_deg: f64,
        character: &Character,
        place: BodyPlace,
    ) -> [f64; 3] {
        match place {
            BodyPlace::Seated(seat) => seat.eye(),
            BodyPlace::OnFoot { down } => {
                let eye = self.eye(position, yaw_deg, character);
                if down && self.laid.is_none() {
                    on_its_side(position, yaw_deg, character.radius_m, eye)
                } else {
                    eye
                }
            }
        }
    }

    /// The chest of the body as it is in the world: as [`Posture::body_eye`] is of
    /// [`Posture::eye`]; of one in a seat, the seated chest, lower while it slumps
    /// ([`SeatedPlace::chest`]).
    pub fn body_chest(
        &self,
        position: [f64; 3],
        yaw_deg: f64,
        character: &Character,
        place: BodyPlace,
    ) -> [f64; 3] {
        match place {
            BodyPlace::Seated(seat) => seat.chest(),
            BodyPlace::OnFoot { down } => {
                let chest = self.chest(position, yaw_deg, character);
                if down && self.laid.is_none() {
                    on_its_side(position, yaw_deg, character.radius_m, chest)
                } else {
                    chest
                }
            }
        }
    }

    /// The eye as what always took it over the feet has it: over the feet at the height of
    /// the posture ([`Posture::eye_height`]), as every reader had it before a body could lie;
    /// of a body that lies ([`Posture::reach`]) where it is, ahead of the feet, since a head
    /// a metre ahead hears and is seen there. A leaning body keeps its eye over its feet: a
    /// world where nobody lies reads as it did.
    pub fn eye_unless_lying(
        &self,
        position: [f64; 3],
        yaw_deg: f64,
        character: &Character,
    ) -> [f64; 3] {
        let eye = self.eye(position, yaw_deg, character);
        if self.reach(character) > 0.0 {
            eye
        } else {
            [position[0], eye[1], position[2]]
        }
    }

    /// The share of its walking speed the character keeps at this posture (1 standing tall).
    pub fn speed_share(&self) -> f64 {
        piecewise(&SPEED_SHARE, self.upright)
    }

    /// The multiple of its launcher's dispersion a still character shoots with at this
    /// posture (exactly 1 from the lowest standing notch up).
    pub fn spread_share(&self) -> f64 {
        piecewise(&SPREAD_SHARE, self.upright)
    }

    /// How badly the character shoots: its posture's share, times more when it moves: by
    /// `1 + MOTION_SPREAD` at its walking speed and by `1 + 2 * MOTION_SPREAD` from twice it.
    pub fn spread(&self, horizontal_speed_mps: f64, walk_speed_mps: f64) -> f64 {
        let moving = if walk_speed_mps > 0.0 && horizontal_speed_mps.is_finite() {
            (horizontal_speed_mps / walk_speed_mps).clamp(0.0, 2.0)
        } else {
            0.0
        };
        self.spread_share() * (1.0 + MOTION_SPREAD * moving)
    }

    /// How far the head may turn from the body's facing at this posture, degrees: less prone.
    pub fn head_yaw_limit_deg(&self) -> f64 {
        if self.stance() == Stance::Prone {
            HEAD_YAW_LIMIT_PRONE_DEG
        } else {
            HEAD_YAW_LIMIT_DEG
        }
    }

    /// Whether the character may run (and jump): only standing.
    pub fn may_run(&self) -> bool {
        self.stance() == Stance::Stand
    }

    /// The lean `input` asks for: its `lean`, leaned on by `lean_adjust` towards -1 or 1,
    /// clamped. What [`Posture::step`] moves the lean towards.
    pub(crate) fn lean_target(input: &Input) -> f64 {
        (input.lean + f64::from(input.lean_adjust)).clamp(-1.0, 1.0)
    }

    /// Moves the posture one step of `dt` seconds towards what `input` asks for: the notch it
    /// names (as far up as `room`, the upright share a ceiling above the character allows, or
    /// the most a broken leg lets it rise), the lean it keeps or leans on to, and where the
    /// head looks. The input itself is left as it is.
    pub(crate) fn step(&mut self, input: &Input, room: Option<f64>, dt: f64) {
        let mut wanted = input.stance.upright_at(input.stance_height);
        // A ceiling stops the rise where the head would hit it; it never pushes the body down.
        if let Some(room) = room
            && room < wanted
        {
            wanted = room.max(self.upright);
        }
        let (_, crouch_high) = Stance::Crouch.ends();
        let rate = if self.upright > crouch_high {
            RISE_FAST_PER_S
        } else {
            RISE_SLOW_PER_S
        };
        self.upright = move_towards(self.upright, wanted, rate * dt);
        self.lean = move_towards(self.lean, Self::lean_target(input), LEAN_RATE_PER_S * dt);
        let limit = self.head_yaw_limit_deg();
        let yaw = input.head_yaw_deg.clamp(-limit, limit);
        self.head_yaw_deg = move_towards(self.head_yaw_deg, yaw, HEAD_RATE_DEG_PER_S * dt);
        let pitch = input.head_pitch_deg.clamp(-MAX_PITCH_DEG, MAX_PITCH_DEG);
        self.head_pitch_deg = move_towards(self.head_pitch_deg, pitch, HEAD_RATE_DEG_PER_S * dt);
    }
}

impl Posture {
    /// The posture `share` of the way from `from` to `to` (0 `from`, 1 `to`): the stance, the
    /// lean and the head each on their own line.
    pub fn between(from: &Posture, to: &Posture, share: f64) -> Posture {
        let lerp = |a: f64, b: f64| a + (b - a) * share;
        Posture {
            upright: lerp(from.upright, to.upright),
            lean: lerp(from.lean, to.lean),
            head_yaw_deg: lerp(from.head_yaw_deg, to.head_yaw_deg),
            head_pitch_deg: lerp(from.head_pitch_deg, to.head_pitch_deg),
            laid: to.laid,
        }
    }
}

/// `from` moved towards `to` by at most `step`, and never past it.
pub(crate) fn move_towards(from: f64, to: f64, step: f64) -> f64 {
    let delta = to - from;
    if delta.abs() <= step {
        to
    } else if delta > 0.0 {
        from + step
    } else {
        from - step
    }
}

/// The value at `u` of the line through the `points` (upright share, value), clamped to the
/// first and the last of them.
fn piecewise(points: &[Point], u: f64) -> f64 {
    let Some(&(first_u, first_v)) = points.first() else {
        return 1.0;
    };
    if !u.is_finite() || u <= first_u {
        return first_v;
    }
    let (mut u0, mut v0) = (first_u, first_v);
    for &(u1, v1) in points.iter().skip(1) {
        if u < u1 {
            return v0 + (v1 - v0) * ((u - u0) / (u1 - u0));
        }
        (u0, v0) = (u1, v1);
    }
    v0
}

/// Where a character looks: the sine and cosine of its look yaw, with the head's turn added
/// to the body's facing. In one place so perception and `gm.sight` agree.
pub fn look_yaw_deg(rotation_y_deg: f64, posture: &Posture) -> f64 {
    if posture.head_yaw_deg == 0.0 {
        rotation_y_deg
    } else {
        rotation_y_deg + posture.head_yaw_deg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c() -> Character {
        Character::default()
    }

    /// The view's roll of a body that lies (`docs/design/death.md`, *The picture*): level on
    /// its back and on its front, a quarter on a side and held to thirty degrees while the body
    /// moves, with the sign of the ear that is down; nothing at rest.
    #[test]
    fn the_roll_of_a_lying_body_s_view_follows_its_shoulder_line_and_is_held() {
        let laid = |up: [f64; 3], front: [f64; 3]| Laid {
            sole: [0.0; 3],
            up,
            front,
            size: [0.6, 1.8, 0.25],
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        // On its back, the crown towards +X, the chest to the sky.
        let back = laid([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(near(back.eye_roll_deg(false), 0.0), "on its back: level");
        assert!(
            near(back.eye_roll_deg(true), 0.0),
            "at rest: level and free"
        );
        // On its right side: the chest towards -Z (its left is up).
        let right = laid([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
        let left = laid([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let (r, l) = (right.eye_roll_deg(false), left.eye_roll_deg(false));
        assert!(
            near(r.abs(), EYE_ROLL_HELD_DEG) && near(l.abs(), EYE_ROLL_HELD_DEG) && r == -l,
            "a quarter on a side is held to thirty, each side its own way: {r}, {l}"
        );
        assert_eq!(right.eye_roll_deg(true), 0.0, "at rest the view is free");
        // Leaning forty-five degrees is past the hold.
        let half = laid([1.0, 0.0, 0.0], [0.0, 1.0, -1.0]);
        assert!(
            near(half.eye_roll_deg(false).abs(), EYE_ROLL_HELD_DEG),
            "leaning 45 degrees is held: {}",
            half.eye_roll_deg(false)
        );
        // A lean inside the hold is the body's own, to the degree.
        let lean = gamecraft_math::deg_to_rad(20.0);
        let little = laid([1.0, 0.0, 0.0], [0.0, lean.pcos(), -lean.psin()]);
        assert!(
            (little.eye_roll_deg(false).abs() - 20.0).abs() < 1e-9,
            "a lean of 20 rolls by 20: {}",
            little.eye_roll_deg(false)
        );
    }

    #[test]
    fn the_notches_are_their_stances_at_0_and_1() {
        for stance in Stance::ALL {
            let (first, count) = stance.notches();
            assert_eq!(stance.upright_at(0.0), NOTCHES[first]);
            assert_eq!(stance.upright_at(1.0), NOTCHES[first + count - 1]);
            for k in 0..count {
                let height = k as f64 / (count - 1) as f64;
                assert_eq!(notch_of(stance, height), first + k);
                assert_eq!(notch_height(first + k), height);
                assert!((stance.upright_at(height) - NOTCHES[first + k]).abs() < 1e-12);
            }
        }
        assert_eq!(Stance::default(), Stance::Stand);
        assert_eq!(Stance::of_upright(1.0), Stance::Stand);
        assert_eq!(Stance::of_upright(NOTCHES[2]), Stance::Crouch);
        assert_eq!(Stance::of_upright(NOTCHES[1]), Stance::Prone);
        assert_eq!(notch_of(Stance::Stand, 7.0), 8);
        assert_eq!(notch_of(Stance::Prone, -1.0), 0);
    }

    #[test]
    fn the_default_posture_is_what_every_world_had() {
        let p = Posture::default();
        assert!(p.is_default());
        assert_eq!(p.eye([1.0, 2.0, 3.0], 45.0, &c()), [1.0, 3.65, 3.0]);
        assert_eq!(p.chest([1.0, 2.0, 3.0], 45.0, &c()), [1.0, 3.17, 3.0]);
        assert_eq!(
            p.capsule([1.0, 2.0, 3.0], 45.0, &c()),
            ([1.0, 2.3, 3.0], [1.0, 3.5, 3.0], 0.3)
        );
        assert_eq!(p.speed_share(), 1.0);
        assert_eq!(p.spread(0.0, 1.6), 1.0);
        assert_eq!(p.reach(&c()), 0.0);
        assert_eq!(p.lying(), 0.0);
    }

    /// How far the body lies is 1 from prone's highest notch down and 0 from the crouch's
    /// lowest notch up, the share in between, and never a number that is not one: the one
    /// share the eye's reach, the carried weapon's frame and the first person's picture take.
    #[test]
    fn lying_is_one_on_prone_zero_from_the_lowest_crouch_and_by_share_between() {
        for (notch, want) in [(0, 1.0), (1, 1.0), (2, 0.0), (3, 0.0), (8, 0.0)] {
            let p = Posture {
                upright: NOTCHES[notch],
                ..Posture::default()
            };
            assert_eq!(p.lying(), want, "notch {notch}");
        }
        // Half way between prone, up and the lowest crouch: half lying, and the reach grows
        // with it.
        let half = Posture {
            upright: 0.5 * (NOTCHES[1] + NOTCHES[2]),
            ..Posture::default()
        };
        assert_eq!(half.lying(), 0.5);
        assert!(
            (half.reach(&c()) - 0.6).abs() < 1e-12,
            "{}",
            half.reach(&c())
        );
        // The head and the lean do not make a body lie; an upright share that is not a
        // number gives none, never a number that is not one.
        let turned = Posture {
            lean: 1.0,
            head_yaw_deg: 40.0,
            ..Posture::default()
        };
        assert_eq!(turned.lying(), 0.0);
        let nonsense = Posture {
            upright: f64::NAN,
            ..Posture::default()
        };
        assert_eq!(nonsense.lying(), 0.0);
        assert_eq!(nonsense.reach(&c()), 0.0);
    }

    #[test]
    fn piecewise_lines_are_exact_at_their_points() {
        for &(u, v) in &SPEED_SHARE {
            assert_eq!(piecewise(&SPEED_SHARE, u), v);
        }
        assert_eq!(piecewise(&SPEED_SHARE, 0.0), SPEED_SHARE[0].1);
        assert_eq!(
            piecewise(&SPEED_SHARE, 7.0),
            1.0,
            "clamped to standing tall"
        );
        assert!((piecewise(&SPEED_SHARE, 0.7) - 0.7333333333333333).abs() < 1e-12);
        assert_eq!(piecewise(&SPEED_SHARE, f64::NAN), SPEED_SHARE[0].1);
        assert_eq!(piecewise(&[], 0.5), 1.0);
        assert!((piecewise(&SPEED_SHARE, 0.5) - 0.575).abs() < 1e-12);
    }

    #[test]
    fn moving_never_passes_the_target() {
        assert_eq!(move_towards(0.0, 1.0, 0.4), 0.4);
        assert_eq!(move_towards(0.8, 1.0, 0.4), 1.0);
        assert_eq!(move_towards(1.0, 0.2, 0.4), 0.6);
        assert_eq!(move_towards(0.3, 0.2, 0.4), 0.2);
    }

    #[test]
    fn a_broken_leg_lies_at_the_prone_notch_whatever_the_posture_was() {
        assert_eq!(broken_leg_upright(), NOTCHES[BROKEN_LEG_NOTCH]);
        assert_eq!(Stance::of_upright(broken_leg_upright()), Stance::Prone);
        assert_eq!(Stance::Prone.default_notch(), BROKEN_LEG_NOTCH);
        let tall = Posture {
            lean: 0.5,
            head_yaw_deg: 30.0,
            ..Posture::default()
        };
        let down = tall.dropped();
        assert_eq!(down.upright, 0.2);
        assert_eq!((down.lean, down.head_yaw_deg), (0.5, 30.0));
        assert_eq!(down.stance(), Stance::Prone);
        assert!(!down.may_run());
        // Lower stays lower; on the notch nothing moves.
        let flat = Posture {
            upright: NOTCHES[0],
            ..Posture::default()
        };
        assert_eq!(flat.dropped(), flat);
        assert_eq!(down.dropped(), down);
    }

    #[test]
    fn a_leaning_eye_goes_right_for_a_positive_lean() {
        let p = Posture {
            lean: 1.0,
            ..Posture::default()
        };
        assert_eq!(p.eye([0.0; 3], 0.0, &c()), [LEAN_SHIFT_M, 1.65, 0.0]);
        let (feet, head, r) = p.capsule([0.0; 3], 0.0, &c());
        assert_eq!((feet, r), ([0.0, 0.3, 0.0], 0.3));
        assert_eq!(head, [LEAN_SHIFT_M, 1.5, 0.0]);
        assert_eq!(p.head_yaw_limit_deg(), HEAD_YAW_LIMIT_DEG);
        assert!(
            p.may_run(),
            "a lean does not stop a run: only the stance does"
        );
    }

    /// The eye and the chest of a body that is down are its posture's turned on to its side,
    /// as its capsule is (`body_capsule`); a body that is up keeps them; a body with a box has
    /// them on the box, the chest at the standing body's share of its length.
    #[test]
    fn the_eye_and_chest_of_a_body_that_is_down_are_where_it_lies() {
        let p = Posture::default();
        let at = [1.0, 2.0, 3.0];
        let (yaw, ch) = (45.0, &c());
        let eye = p.eye(at, yaw, ch);
        let chest = p.chest(at, yaw, ch);
        let up = BodyPlace::on_foot(false);
        let down = BodyPlace::on_foot(true);
        assert_eq!(p.body_eye(at, yaw, ch, up), eye);
        assert_eq!(p.body_chest(at, yaw, ch, up), chest);
        assert_eq!(
            p.body_eye(at, yaw, ch, down),
            on_its_side(at, yaw, 0.3, eye)
        );
        assert_eq!(
            p.body_chest(at, yaw, ch, down),
            on_its_side(at, yaw, 0.3, chest)
        );
        // On its side the eye is 1.65 m from the feet along the body, 0.3 m up: facing north
        // at the origin it lies to the west.
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9);
        assert!(near(p.body_eye([0.0; 3], 0.0, ch, down), [-1.65, 0.3, 0.0]));
        assert!(near(
            p.body_chest([0.0; 3], 0.0, ch, down),
            [-1.17, 0.3, 0.0]
        ));
        // A box: sole to crown 1.8 m towards +x, the chest to the sky; eye and chest on it.
        let laid = Posture {
            laid: Some(Laid {
                sole: [0.0, 0.125, 0.0],
                up: [1.0, 0.0, 0.0],
                front: [0.0, 1.0, 0.0],
                size: [0.6, 1.8, 0.25],
            }),
            ..Posture::default()
        };
        let share = 1.65 / 1.8;
        assert_eq!(laid.eye([0.0; 3], 0.0, ch), [1.8 * share, 0.125, 0.0]);
        assert_eq!(
            laid.chest([0.0; 3], 0.0, ch),
            [1.8 * CHEST_SHARE, 0.125, 0.0]
        );
        assert_eq!(
            laid.body_eye([0.0; 3], 0.0, ch, down),
            laid.eye([0.0; 3], 0.0, ch)
        );
        assert_eq!(
            laid.body_chest([0.0; 3], 0.0, ch, down),
            laid.chest([0.0; 3], 0.0, ch)
        );
        // In a seat, up or down, the capsule is the seated one whatever the posture says, and
        // the head of one that slumps is lower: the posture (a box, a stance) is nothing to it.
        let seat = |down: bool| {
            BodyPlace::Seated(crate::seats::SeatedPlace {
                base: [0.0, 0.6, 0.0],
                up: [0.0, 1.0, 0.0],
                eye: [0.0, 0.6 + 1.164, 0.0],
                chest: [0.0, 0.6 + 1.164 - 0.48, 0.0],
                reach: 1.164 + crate::seats::SEATED_CAPSULE_OVER_EYE_M,
                down,
            })
        };
        for (place, drop) in [
            (seat(false), 0.0),
            (seat(true), crate::seats::SLUMPED_HEAD_DROP_M),
        ] {
            let (a, b, radius) = p.body_capsule([9.0; 3], 30.0, ch, place);
            let near = |x: [f64; 3], y: [f64; 3]| (0..3).all(|i| (x[i] - y[i]).abs() < 1e-9);
            assert!(
                near(a, [0.0, 0.6 + 0.3, 0.0]),
                "from the base, a radius up: {a:?}"
            );
            assert!(
                near(b, [0.0, 0.6 + 1.364 - 0.3, 0.0]),
                "to a little over the eyes: {b:?}"
            );
            assert_eq!(radius, 0.3);
            assert_eq!(
                p.body_eye([9.0; 3], 30.0, ch, place),
                [0.0, 0.6 + 1.164 - drop, 0.0]
            );
            assert_eq!(
                p.body_chest([9.0; 3], 30.0, ch, place),
                [
                    0.0,
                    0.6 + 1.164 - 0.48 - crate::seats::SLUMPED_CHEST_SHARE * drop,
                    0.0
                ]
            );
            // And the same of a posture that lies: a seat keeps its body.
            assert_eq!(
                laid.body_eye([9.0; 3], 30.0, ch, place),
                p.body_eye([9.0; 3], 30.0, ch, place)
            );
        }
    }

    /// An eye taken over the feet stays there for a body that stands, however it leans, and is
    /// where the body lies for one that lies.
    #[test]
    fn an_eye_taken_over_the_feet_moves_only_when_the_body_lies() {
        let ch = c();
        let at = [1.0, 2.0, 3.0];
        let leaning = Posture {
            lean: 1.0,
            ..Posture::default()
        };
        assert_eq!(leaning.eye_unless_lying(at, 0.0, &ch), [1.0, 3.65, 3.0]);
        assert_eq!(
            Posture::default().eye_unless_lying(at, 0.0, &ch),
            [1.0, 3.65, 3.0]
        );
        let prone = Stance::Prone.posture();
        assert_eq!(
            prone.eye_unless_lying(at, 0.0, &ch),
            prone.eye(at, 0.0, &ch),
            "ahead of the feet where it lies"
        );
        assert!(prone.reach(&ch) > 0.0);
    }
}
