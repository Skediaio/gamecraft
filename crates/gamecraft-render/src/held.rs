//! The held weapon of a first-person view (`docs/design/held-weapon.md`): where a character's
//! weapon is drawn relative to the eye, how it moves between the hip and the sights, and the
//! small motions that make it feel carried.
//!
//! In a first-person view the character's own body is left out and what is mounted on its
//! model (a rifle, and what is mounted on the rifle) is drawn relative to the eye: it turns
//! with the look, sits at a hip offset by default, and is aimed when the player holds the aim
//! button, so that its sight line is the eye's line. Everything here is for the picture only:
//! the simulation never hears of it (a shot leaves along the look, wherever the weapon is
//! drawn), and nothing is in any state hash.
//!
//! **The frames.** The view's frame has the glTF axes at the eye: +X right, +Y up, -Z
//! forward, the same axes a weapon model has when nothing turns it. A model's hold
//! ([`gamecraft_world::Hold`], which its file declares) says where its origin sits at the hip
//! and how it is turned there. Aimed, the model is moved so that its sight point lies on the
//! view's axis, the eye relief in front of the eye: its forward (-Z) is then the look's, so
//! nothing turns. A body that lies rests the weapon at the height of its sight
//! ([`Held::lying`]), and what keeps it out of the solids in front of the eye and off the
//! ground draws it back and turns it up about its origin ([`crate::obstruct`],
//! [`Held::obstruct`]).
//!
//! **The motions**, all stated numbers: the aim moves over [`AIM_TIME_S`] and narrows the
//! field of view to [`AIM_FOV_SHARE`] of it; the aim button held past a click *focuses* the
//! view ([`Focusing`]): over [`FOCUS_EASE_S`] the field of view narrows to the `focus_zoom` of
//! what the character carries ([`gamecraft_world::held::Focus`]: the weapon's at the hip, the
//! optic's through it), and the weapon's sway is steadied by its `focus_steady`; the weapon's
//! look hangs a little behind a fast turn of the view ([`Sway`]) and comes back when the turn
//! stops; walking bobs it ([`bob_m`]), less while aimed; out of a wall it comes in
//! [`crate::obstruct`]'s time; a shot's kick is the renderer's own.

use crate::camera::FOV_MIN_DEG;
use crate::obstruct::Obstruct;
use gamecraft_math::{
    DMat4, DQuat, DVec3, deg_to_rad, rad_to_deg, wrap_deg, wrap_deg_signed, yaw_forward, yaw_of,
};
use gamecraft_world::ModelBounds;
use gamecraft_world::attachments::{self, Attachment};
use gamecraft_world::held::{Focus, HeldModel, Hold, Lens};
use gamecraft_world::{Entity, World};
use glam::EulerRot;

/// How long the weapon takes to move from the hip to the sights, or back, seconds.
pub const AIM_TIME_S: f64 = 0.25;
/// The share of the field of view that is left while aimed: a red dot magnifies nothing, so
/// the view narrows only a little (70 degrees become 61.6). Data per optic later.
pub const AIM_FOV_SHARE: f64 = 0.88;
/// A turn of the view hangs the weapon's look this many seconds behind it: at 100 degrees a
/// second the muzzle trails 5 degrees.
pub const SWAY_LAG_S: f64 = 0.05;
/// However fast the view turns, the weapon's look hangs no further behind than this, degrees.
pub const SWAY_MAX_DEG: f64 = 5.0;
/// The weapon's look comes back with this time constant, seconds.
pub const SWAY_SETTLE_S: f64 = 0.1;
/// A jump of the clock longer than this (a restart, a pause) swings nothing: seconds.
pub const SWAY_MAX_STEP_S: f64 = 0.25;
/// Aimed, the share of the weapon's sway the eye follows, 0 to 1: the camera turns by this much
/// of it (times the aim's amount) and the weapon by the whole, so a collimated dot drifts by the
/// rest across the view. An **estimate** (2026-12-02), to be tuned by play: a lag of 4 degrees
/// drifts the dot 1.6 degrees, clearly visible and small.
pub const AIM_EYE_FOLLOW: f64 = 0.6;
/// The walk the bob is sized for, metres a second.
pub const WALK_SPEED_MPS: f64 = 1.6;
/// How far walking lifts and swings the weapon at the hip, metres.
pub const BOB_M: f64 = 0.012;
/// The share of the bob that is left while aimed.
pub const BOB_AIM_SHARE: f64 = 0.3;
/// A step of walking, metres: the walk's steps follow at its speed over this.
pub const BOB_STRIDE_M: f64 = 0.75;
/// How much bigger than the walk's the bob gets, at the most: running (the default character
/// runs at 5 m/s, three times its walk) then reads as a fast walk with a firmer stride, not
/// as a double swing.
pub const BOB_RUN_SHARE: f64 = 1.25;
/// How much faster the steps follow with the speed: the cadence is the walk's times the
/// ratio of the speed to it, to this power (3 times the speed is 1.4 times the cadence, a
/// runner's against a walker's; the stride grows with what is left).
pub const BOB_CADENCE_POWER: f64 = 0.3;
/// How long the view takes to narrow into its focus, or back, seconds.
pub const FOCUS_EASE_S: f64 = 0.2;
/// How far the weapon drops out of the view while it is lowered (the character is on a
/// vault: both hands on the wall; a weapon slot changes), metres, once its muzzle has come
/// down.
pub const LOWER_M: f64 = 0.2;
/// How far the muzzle drops while the weapon is lowered, degrees.
pub const LOWER_DEG: f64 = 40.0;
/// The near plane of a view through the eyes ([`crate::camera::NEAR_EYE_M`]), metres.
pub const NEAR_EYE_M: f64 = crate::camera::NEAR_EYE_M;
/// Aimed through a sight without a lens (an aperture or a leaf), how far behind the sight
/// point the eye of a real weld is, metres, at the most: a hold that declares an eye relief
/// up to this is looked through as a weld is ([`sight_near_m`]); the default relief (0.2, at
/// arm's length) is drawn as it always was.
pub const IRON_WELD_MAX_M: f64 = 0.10;
/// Through a weld, how far beyond the sight point the near plane goes, metres: a rear
/// sight's block (an aperture, a leaf) is a couple of centimetres deep around its sight
/// point, so it is not drawn over the middle of the view; what stands past it (the front
/// post, the sight's ears, the receiver's top) is.
pub const IRON_NEAR_MARGIN_M: f64 = 0.02;
/// While the sight point of a telescopic lens is nearer than this to the view's axis,
/// metres, the eye looks through the eyepiece ([`eye_at_the_eyepiece`]): half the clear
/// radius of a 15 mm eyepiece. About 95 % of the way from the hip to the sights with the
/// default hip pose.
pub const LOOK_THROUGH_OFFSET_M: f64 = 0.0075;
/// The point the lowered weapon turns about, metres from its origin in the view's axes: the
/// end of a stock, up and behind the origin, which stays by the shoulder while the muzzle
/// goes down and out of the view (turned about its origin, the stock would swing up into
/// the eye).
pub const LOWER_PIVOT_M: [f64; 3] = [0.0, 0.12, 0.4];
/// The weapon lowered on a toggle through the eyes (`docs/design/held-weapon.md`, *Lowered
/// on a toggle*): where its origin sits, metres in the view's axes (+X right, +Y up, -Z
/// forward), and its turn `[pitch, yaw, roll]` degrees. Low, the weapon lies across the
/// lower view from the right, its muzzle down and towards the left; its stock, which rises
/// behind the origin as the muzzle drops, is turned out past the right edge of the view, so
/// the weapon does not fill the view from beside the eye. **Estimates**, to be matched by a
/// play test.
pub const DOWN_M: [f64; 3] = [0.14, -0.3, -0.3];
pub const DOWN_DEG: [f64; 3] = [-35.0, 30.0, 0.0];
/// The run's pose through the eyes (`docs/design/held-weapon.md`, *The run pose*): where its
/// origin sits and its turn, as the lowered pose's: lower, further ahead and turned further
/// across, the muzzle out of the view at the lower left. **Estimates**, to be matched by a
/// play test.
pub const RUN_M: [f64; 3] = [0.14, -0.32, -0.34];
pub const RUN_DEG: [f64; 3] = [-35.0, 40.0, 10.0];

/// How far something has moved between off (0) and on (1), over time, eased: what is asked
/// starts a move from wherever it is, and the rest of the way takes the whole time in
/// proportion.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ease {
    amount: f64,
    from: f64,
    to: f64,
    since_s: f64,
}

impl Ease {
    const OFF: Ease = Ease {
        amount: 0.0,
        from: 0.0,
        to: 0.0,
        since_s: 0.0,
    };

    /// Settled at `amount`, with no move under way.
    fn at(amount: f64) -> Ease {
        Ease {
            amount,
            from: amount,
            to: amount,
            since_s: 0.0,
        }
    }

    /// Brings the move to `now_s` (seconds, a clock that only goes forward).
    fn advance(&mut self, now_s: f64, time_s: f64) {
        if !now_s.is_finite() {
            return;
        }
        let distance = (self.to - self.from).abs();
        let t = if distance > 0.0 {
            ((now_s - self.since_s) / (time_s * distance)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        // Eased, so it arrives and leaves without a jerk.
        self.amount = self.from + (self.to - self.from) * (t * t * (3.0 - 2.0 * t));
    }
}

/// How far the weapon has moved from the hip to the sights, 0 to 1, over time: the aim button
/// held or let go starts a move from wherever it is, and the rest of the way takes
/// [`AIM_TIME_S`] in proportion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    ease: Ease,
}

impl Aim {
    /// At the hip, still.
    pub const HIP: Aim = Aim { ease: Ease::OFF };

    /// Where a picture takes it: fully at the hip, or fully aimed (`aiming`), with no move
    /// under way: a picture is settled.
    pub fn settled(aiming: bool) -> Aim {
        Aim {
            ease: Ease::at(f64::from(u8::from(aiming))),
        }
    }

    /// How far the weapon has moved, 0 (the hip) to 1 (the sights).
    pub fn amount(&self) -> f64 {
        self.ease.amount
    }

    /// Brings the aim to `now_s` (seconds, a clock that only goes forward).
    pub fn advance(&mut self, now_s: f64) {
        self.ease.advance(now_s, AIM_TIME_S);
    }

    /// The aim button went down (`aiming`) or up at `now_s`: from where the weapon is now,
    /// the rest of the way to the hip or to the sights.
    pub fn hold(&mut self, aiming: bool, now_s: f64) {
        self.ease.advance(now_s, AIM_TIME_S);
        if !now_s.is_finite() {
            return;
        }
        self.ease.from = self.ease.amount;
        self.ease.to = f64::from(u8::from(aiming));
        self.ease.since_s = now_s;
    }
}

/// How far the view has focused, 0 to 1, over time: the aim button held past a click starts
/// it, its release ends it, and either starts a move from wherever it is, the rest of the way
/// taking [`FOCUS_EASE_S`] in proportion. Deterministic from the timestamps it is given, like
/// [`Aim`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Focusing {
    ease: Ease,
}

impl Focusing {
    /// Unfocused, still.
    pub const NONE: Focusing = Focusing { ease: Ease::OFF };

    /// How far the view has focused, 0 to 1.
    pub fn amount(&self) -> f64 {
        self.ease.amount
    }

    /// Brings the focus to `now_s` (seconds, a clock that only goes forward).
    pub fn advance(&mut self, now_s: f64) {
        self.ease.advance(now_s, FOCUS_EASE_S);
    }

    /// The aim button is held past a click (`focusing`) or let go at `now_s`: from where the
    /// view is now, the rest of the way.
    pub fn hold(&mut self, focusing: bool, now_s: f64) {
        self.ease.advance(now_s, FOCUS_EASE_S);
        if !now_s.is_finite() {
            return;
        }
        self.ease.from = self.ease.amount;
        self.ease.to = f64::from(u8::from(focusing));
        self.ease.since_s = now_s;
    }
}

/// The weapon's look hanging a little behind the view's when it turns fast, and coming back
/// when it stops: how far, in degrees of yaw and of pitch, is added to where the weapon looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway {
    last: Option<(f64, f64, f64)>,
    yaw_deg: f64,
    pitch_deg: f64,
}

impl Sway {
    /// Nothing hanging.
    pub const STILL: Sway = Sway {
        last: None,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
    };

    /// A frame looking along `yaw_deg` and `pitch_deg` at `now_s`: how far the weapon's look
    /// hangs behind, `[pitch, yaw]` degrees (down and to the right when the view turns up and
    /// to the left). The first frame hangs nothing; a clock that jumps resets it.
    pub fn lag_deg(&mut self, yaw_deg: f64, pitch_deg: f64, now_s: f64) -> [f64; 2] {
        let clean = yaw_deg.is_finite() && pitch_deg.is_finite() && now_s.is_finite();
        let Some((last_yaw, last_pitch, last_s)) = self.last.filter(|_| clean) else {
            self.last = clean.then_some((yaw_deg, pitch_deg, now_s));
            self.settle();
            return [self.pitch_deg, self.yaw_deg];
        };
        self.last = Some((yaw_deg, pitch_deg, now_s));
        let dt = now_s - last_s;
        if dt <= 0.0 || dt > SWAY_MAX_STEP_S {
            self.settle();
            return [self.pitch_deg, self.yaw_deg];
        }
        // The view's turn, degrees a second: a flick counts as fast, but not faster than the
        // lag's cap makes it.
        let target =
            |turn_deg: f64| (-turn_deg / dt * SWAY_LAG_S).clamp(-SWAY_MAX_DEG, SWAY_MAX_DEG);
        let (target_yaw, target_pitch) = (
            target(wrap_deg_signed(yaw_deg - last_yaw)),
            target(pitch_deg - last_pitch),
        );
        let follow = 1.0 - (-dt / SWAY_SETTLE_S).exp();
        self.yaw_deg += (target_yaw - self.yaw_deg) * follow;
        self.pitch_deg += (target_pitch - self.pitch_deg) * follow;
        // Nothing left to feel is nothing.
        if self.yaw_deg.abs() < 1e-4 && target_yaw == 0.0 {
            self.yaw_deg = 0.0;
        }
        if self.pitch_deg.abs() < 1e-4 && target_pitch == 0.0 {
            self.pitch_deg = 0.0;
        }
        [self.pitch_deg, self.yaw_deg]
    }

    /// Back to nothing hanging (the view changed, the weapon is let go).
    pub fn reset(&mut self) {
        *self = Sway::STILL;
    }

    fn settle(&mut self) {
        self.yaw_deg = 0.0;
        self.pitch_deg = 0.0;
    }
}

/// What the first-person view's held weapon does this frame: everything the picture needs of
/// the player's input and motion, and nothing of the simulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    /// How far the weapon has moved from the hip to the sights, 0 to 1.
    pub aim: f64,
    /// How far the weapon's look hangs behind the view's, degrees: `[pitch, yaw]`.
    pub lag_deg: [f64; 2],
    /// The bob, metres in the view's axes: `[right, up]`.
    pub bob_m: [f64; 2],
    /// How far the body lies, 0 (standing) to 1 (prone): lying, the weapon rests at the
    /// height of its sight instead of 20 cm under the eye (below).
    pub lying: f64,
    /// What keeps the weapon out of the solids in front of the eye and off the ground under
    /// its muzzle ([`crate::obstruct`]): the window's, from its ray against the simulation's
    /// solids; a pose that does not carry it holds the weapon where it is.
    pub obstruct: Obstruct,
    /// How far the weapon is lowered out of the view, 0 to 1: the character's hands are
    /// busy (it is on a vault), so the weapon turns about the end of its stock
    /// ([`LOWER_PIVOT_M`]), its muzzle comes down [`LOWER_DEG`] and it drops [`LOWER_M`].
    /// Nothing of the simulation says it: the window lowers while the character's body is on
    /// a vault.
    pub lower: f64,
    /// How far the weapon in the hands is lowered over a switch of weapon slot, 0 to 1
    /// ([`Hands::lower`]): it drops [`LOWER_M`] about its own origin and its muzzle comes
    /// down [`LOWER_DEG`], as [`lowered`] lowers it in the third person; out of the view at
    /// the half of the switch, where the slot put away gives way to the slot drawn, and in
    /// the view until well on, where its `holster` and `draw` clips play. A switch is not a
    /// vault: the hands carry the weapon down, its stock does not stay by the shoulder.
    pub switching: f64,
    /// How far the weapon is lowered on a toggle, 0 to 1 (`docs/design/held-weapon.md`,
    /// *Lowered on a toggle*): its own low pose, [`DOWN_M`] and [`DOWN_DEG`], whatever the
    /// aim says. What the simulation says of it is handed over by the window
    /// ([`Held::down`]).
    pub down: f64,
    /// How far the weapon is in the run's pose, 0 to 1 (`docs/design/held-weapon.md`, *The
    /// run pose*): low and across the view, the muzzle down, as the third person's is. What
    /// the simulation says of it is handed over by the window ([`Held::running`]).
    pub run: f64,
    /// A reload under way (`docs/design/held-weapon.md`, *A visible reload*): how far it is,
    /// 0 to 1 over the reload's own time, as the simulation says
    /// (`gamecraft_sim::Sim::reload_of`); the weapon tilts as the third person's does
    /// ([`crate::reload::tilt_first_person`]), and its magazine and charging handle move
    /// with it ([`crate::WorldRenderer::set_reloads`]). `None` while nothing reloads.
    pub reload: Option<f64>,
}

impl Held {
    /// At the hip, still, held up.
    pub const HIP: Held = Held {
        aim: 0.0,
        lag_deg: [0.0; 2],
        bob_m: [0.0; 2],
        lying: 0.0,
        obstruct: Obstruct::NONE,
        lower: 0.0,
        switching: 0.0,
        down: 0.0,
        run: 0.0,
        reload: None,
    };

    /// Where a picture takes it: fully at the hip, or fully aimed (`aiming`), still.
    pub fn settled(aiming: bool) -> Held {
        Held {
            aim: Aim::settled(aiming).amount(),
            ..Held::HIP
        }
    }

    /// The weapon's frame from its state: the aim, the sway's lag and the bob of walking at
    /// `speed_mps` on the clock `time_s`. Standing, nothing in the way, held up.
    pub fn at(aim: f64, lag_deg: [f64; 2], speed_mps: f64, time_s: f64) -> Held {
        Held {
            aim,
            lag_deg,
            bob_m: bob_m(speed_mps, aim, time_s),
            ..Held::HIP
        }
    }

    /// The same, with the body lying by `share` (0 standing, 1 prone; clamped).
    pub fn lying(self, share: f64) -> Held {
        Held {
            lying: share,
            ..self
        }
    }

    /// The same, `switching` of the way the switch of slot lowers the weapon in the hands
    /// (0 to 1; [`Held::switching`]).
    pub fn switching(self, switching: f64) -> Held {
        Held { switching, ..self }
    }

    /// The same, while the weapon reloads: `done` (0 to 1) of the reload's own time, `None`
    /// when nothing does.
    pub fn reloading(self, done: Option<f64>) -> Held {
        Held {
            reload: done,
            ..self
        }
    }

    /// The same, `down` of the way into the lowered pose of a toggle (0 to 1).
    pub fn lowered_by(self, down: f64) -> Held {
        Held { down, ..self }
    }

    /// The same, `run` of the way into the run's pose (0 to 1).
    pub fn running(self, run: f64) -> Held {
        Held { run, ..self }
    }

    /// The same, as far down as [`hold::Down`] says: lowered on a toggle (its low pose) and
    /// in the run's pose; apart from [`Held::lower`], the drop of a vault, and
    /// [`Held::switching`], that of a switch.
    pub fn down(self, down: crate::hold::Down) -> Held {
        Held {
            down: f64::from(down.lowered),
            run: f64::from(down.run),
            ..self
        }
    }

    /// The same, kept out of what is in front of the eye by `obstruct` ([`crate::obstruct`]).
    pub fn clear_of(self, obstruct: Obstruct) -> Held {
        Held { obstruct, ..self }
    }
}

/// The vertical field of view while the weapon has moved `aim` of the way to the sights (0 to
/// 1): `base_deg` narrowed to [`AIM_FOV_SHARE`] of it when aimed.
pub fn fov_deg(base_deg: f64, aim: f64) -> f64 {
    if !(base_deg.is_finite() && aim.is_finite()) {
        return base_deg;
    }
    base_deg * (1.0 - (1.0 - AIM_FOV_SHARE) * aim.clamp(0.0, 1.0))
}

/// The share of the field of view the focus leaves while the weapon has moved `aim` of the way
/// to the sights (0 to 1): `hip.zoom` at the hip, `sight.zoom` on the sights, met along the
/// aim's way.
fn focus_zoom(aim: f64, hip: Focus, sight: Focus) -> f64 {
    hip.zoom + (sight.zoom - hip.zoom) * aim.clamp(0.0, 1.0)
}

/// The vertical field of view while the weapon has moved `aim` of the way to the sights and
/// the view has focused `focus` of the way (0 to 1 each): [`fov_deg`] narrowed once more, to
/// the `focus_zoom` of what the character carries ([`focus_zoom`]: `hip` at the hip, `sight`
/// on its sights) when focused. The base times the aim's share times the focus's.
pub fn fov_focused_deg(base_deg: f64, aim: f64, focus: f64, hip: Focus, sight: Focus) -> f64 {
    let aimed = fov_deg(base_deg, aim);
    if !(aimed.is_finite()
        && aim.is_finite()
        && focus.is_finite()
        && hip.is_valid()
        && sight.is_valid())
    {
        return aimed;
    }
    aimed * (1.0 - (1.0 - focus_zoom(aim, hip, sight)) * focus.clamp(0.0, 1.0))
}

/// The magnification of `lens` over the plain aimed view of a base field of `base_deg`:
/// what it declares, or what its true field of view comes to against the field the aim leaves
/// (`2 atan(tan(half) / m)`). `None` for a lens that magnifies nothing: no lens, a lens that
/// declares neither, or one whose true field is as wide as the plain aimed view or wider.
pub fn lens_magnification(lens: Option<&Lens>, base_deg: f64) -> Option<f64> {
    let lens = lens?;
    if !base_deg.is_finite() {
        return None;
    }
    let aimed = deg_to_rad(fov_deg(base_deg, 1.0) / 2.0).tan();
    let declared = match lens.field_of_view_deg {
        Some(field) => aimed / deg_to_rad(field / 2.0).tan(),
        None => lens.magnification,
    };
    (declared.is_finite() && declared > 1.0).then_some(declared)
}

/// Whether the view aimed through `lens` over a base field of `base_deg` is magnified: the
/// lens's magnification over the plain aimed view ([`lens_magnification`]) is above 1, by what
/// it declares: a `magnification` above 1, or a true `field_of_view_deg` narrower than the
/// aimed view. A red dot (nothing declared, or 1) magnifies nothing. What decides whether the
/// picture through a lens is the lens's alone, with the shooter's own weapon, hands and body
/// left out of it (`docs/design/held-weapon.md`, *Magnification*, 2026-12-08).
pub fn lens_magnifies(lens: Option<&Lens>, base_deg: f64) -> bool {
    lens_magnification(lens, base_deg).is_some_and(|m| m > 1.0)
}

/// The vertical field of view of the view aimed (fully) through `lens` over a base field of
/// `base_deg`, before the focus: the true field it declares, else the plain aimed field
/// through [`lens_magnification`] (`2 atan(tan(half) / m)`). The plain aimed field when the
/// lens magnifies nothing ([`lens_magnification`] is `None`).
pub fn lens_field_of_view_deg(lens: Option<&Lens>, base_deg: f64) -> f64 {
    match lens_magnification(lens, base_deg) {
        Some(m) => 2.0 * rad_to_deg((deg_to_rad(fov_deg(base_deg, 1.0) / 2.0).tan() / m).atan()),
        None => fov_deg(base_deg, 1.0),
    }
}

/// The vertical field of view while the weapon has moved `aim` of the way to the sights, the
/// view has focused `focus` of the way and the sight is `lens` (0 to 1 each): what
/// [`fov_focused_deg`] gives for a lens that magnifies nothing, exactly; else the lens
/// magnifies that picture, through the tangent: the tangent of half the aimed field is divided
/// by the lens's magnification ([`lens_magnification`]), met along the aim's way (`1 + (m - 1)
/// x aim`: nothing at the hip, the whole of it on the sights), and the focus's share narrows
/// what is left as it narrows the plain view. So a 4x lens shows an object four times as many
/// pixels as the same aimed view at 1x, and a lens that declares its true field shows exactly
/// that field on the sights (`docs/design/held-weapon.md`, *Magnification*).
pub fn fov_lens_deg(
    base_deg: f64,
    aim: f64,
    focus: f64,
    hip: Focus,
    sight: Focus,
    lens: Option<&Lens>,
) -> f64 {
    let plain = fov_focused_deg(base_deg, aim, focus, hip, sight);
    let Some(m) = lens_magnification(lens, base_deg) else {
        return plain;
    };
    if !(base_deg.is_finite()
        && aim.is_finite()
        && focus.is_finite()
        && hip.is_valid()
        && sight.is_valid())
    {
        return plain;
    }
    let aim = aim.clamp(0.0, 1.0);
    let magnified = 2.0
        * rad_to_deg(
            (deg_to_rad(fov_deg(base_deg, aim) / 2.0).tan() / (1.0 + (m - 1.0) * aim)).atan(),
        );
    magnified * (1.0 - (1.0 - focus_zoom(aim, hip, sight)) * focus.clamp(0.0, 1.0))
}

/// The vertical field of view of `field_deg`, what the aim, a lens and the focus left of the
/// base field, magnified by what is mounted on the weapon: the `aim_zoom` of the mounts of the
/// weapon's tree combined (`gamecraft_sim::Sim::aim_zoom`; `docs/design/attachments.md`, *What
/// an attachment changes about its weapon*). Through the tangent, as a lens's magnification is
/// ([`fov_lens_deg`]): the tangent of half the field is divided by the zoom, met along the
/// aim's way (`1 + (zoom - 1) x aim`: nothing at the hip, the whole of it on the sights), so a
/// 4x mount shows an object four times as many pixels. Never narrower than [`FOV_MIN_DEG`],
/// the narrowest field a camera has (50x of an aimed view would come under it). `field_deg`
/// itself for a zoom that is not a finite number above 1, an aim that is not a number, and a
/// field that is not a finite number inside (0, 180).
pub fn fov_zoomed_deg(field_deg: f64, aim: f64, zoom: f64) -> f64 {
    if !(field_deg.is_finite()
        && field_deg > 0.0
        && field_deg < 180.0
        && aim.is_finite()
        && zoom.is_finite()
        && zoom > 1.0)
    {
        return field_deg;
    }
    let met = 1.0 + (zoom - 1.0) * aim.clamp(0.0, 1.0);
    // At the hip the zoom is not met at all: the field as it stands, to the bit.
    if met <= 1.0 {
        return field_deg;
    }
    let narrowed = 2.0 * rad_to_deg((deg_to_rad(field_deg / 2.0).tan() / met).atan());
    if narrowed.is_finite() {
        narrowed.max(FOV_MIN_DEG)
    } else {
        field_deg
    }
}

/// How much of the way across the picture a turn of the view of `field_deg` is worth against
/// one of `of_deg`: the tangents of half of each. The view turned by this share of the degrees
/// moves the middle of its picture by the same share of the screen. 1 for a field that is not a
/// finite number inside (0, 180).
pub fn turn_share(field_deg: f64, of_deg: f64) -> f64 {
    let half = |deg: f64| {
        (deg.is_finite() && deg > 0.0 && deg < 180.0).then(|| deg_to_rad(deg / 2.0).tan())
    };
    match (half(field_deg), half(of_deg)) {
        (Some(field), Some(of)) if of > 0.0 && (field / of).is_finite() => field / of,
        _ => 1.0,
    }
}

/// The near plane of a view through the eyes aimed `aim` of the way (0 to 1) through the
/// sight of `carried`: [`NEAR_EYE_M`] as always, except through a sight without a lens (an
/// aperture or a leaf) whose hold declares a weld ([`IRON_WELD_MAX_M`] at the most): then the
/// plane goes to the eye relief plus [`IRON_NEAR_MARGIN_M`], met along the aim's way, so the
/// rear sight is not drawn over the middle of the view (`docs/design/held-weapon.md`, *An
/// aperture sight*). Through a lens nothing changes: the lens itself is at the relief.
pub fn sight_near_m(aim: f64, carried: Option<&Carried>) -> f64 {
    let Some(carried) = carried.filter(|c| !c.sight_is_lens) else {
        return NEAR_EYE_M;
    };
    if !(aim.is_finite() && carried.hold.eye_relief_m <= IRON_WELD_MAX_M) {
        return NEAR_EYE_M;
    }
    let far = carried.hold.eye_relief_m + IRON_NEAR_MARGIN_M;
    NEAR_EYE_M + (far - NEAR_EYE_M) * aim.clamp(0.0, 1.0)
}

/// Whether the eye looks through the eyepiece of the sight point `sight_m` of a weapon drawn
/// with `root` ([`root_frame`]), seen from `eye` along `forward`: the sight point is ahead
/// of the eye and nearer than [`LOOK_THROUGH_OFFSET_M`] to the view's axis (the eye is on the
/// sight line). Numbers that are not finite are not looking through.
pub fn eye_at_the_eyepiece(eye: DVec3, forward: DVec3, root: DMat4, sight_m: [f64; 3]) -> bool {
    let Some(axis) = forward.try_normalize() else {
        return false;
    };
    if !root
        .to_cols_array()
        .iter()
        .chain(&sight_m)
        .all(|v| v.is_finite())
        || !eye.is_finite()
    {
        return false;
    }
    let to_sight = root.transform_point3(DVec3::from_array(sight_m)) - eye;
    let ahead = to_sight.dot(axis);
    let aside = to_sight - axis * ahead;
    ahead > 0.0 && aside.length() < LOOK_THROUGH_OFFSET_M
}

/// The weapon's lag behind a fast turn ([`Sway`]), steadied while the view focuses: scaled
/// by `hip.steady` at the hip and `sight.steady` on the sights, met along the aim's way, by
/// `focus` of the way (0 to 1). Nothing focuses, or nothing is declared, and the lag is the
/// sway's own. A held breath is not a focus: the window scales the lag it gets here by the
/// simulation's own share of the dispersion (`gamecraft_sim::weapon::Breath::spread`), so the
/// picture follows where the shots go, steadier while the breath is held and worse once it is
/// spent.
pub fn steadied(lag_deg: [f64; 2], aim: f64, focus: f64, hip: Focus, sight: Focus) -> [f64; 2] {
    if !(focus.is_finite() && aim.is_finite() && hip.is_valid() && sight.is_valid()) {
        return lag_deg;
    }
    let aim = aim.clamp(0.0, 1.0);
    let steady = hip.steady + (sight.steady - hip.steady) * aim;
    let share = 1.0 - (1.0 - steady) * focus.clamp(0.0, 1.0);
    let [pitch, yaw] = lag_deg;
    [pitch * share, yaw * share]
}

/// The phase of the walk's steps at `speed_mps` on the clock `time_s`, radians: the walk's
/// cadence times the ratio of the speed to it, to the [`BOB_CADENCE_POWER`].
fn step_phase(speed_mps: f64, time_s: f64) -> f64 {
    let over_walk = speed_mps.abs() / WALK_SPEED_MPS;
    let cadence_hz = (WALK_SPEED_MPS / BOB_STRIDE_M) * over_walk.powf(BOB_CADENCE_POWER);
    time_s * cadence_hz * core::f64::consts::TAU
}

/// How far walking at `speed_mps` moves the weapon, metres `[right, up]` in the view's axes,
/// at `time_s`: a swing to each step and a lift on each footfall, sized by the speed and
/// lessened by `aim` (0 to 1). Up to the walk's speed the bob grows with it; faster, by no
/// more than [`BOB_RUN_SHARE`], while the steps follow at the walk's cadence times the ratio
/// of the speed to it, to the [`BOB_CADENCE_POWER`]. Still at rest, and for numbers that are
/// not finite.
pub fn bob_m(speed_mps: f64, aim: f64, time_s: f64) -> [f64; 2] {
    if !(speed_mps.is_finite() && time_s.is_finite() && aim.is_finite()) {
        return [0.0; 2];
    }
    let over_walk = speed_mps.abs() / WALK_SPEED_MPS;
    let amplitude =
        BOB_M * over_walk.min(BOB_RUN_SHARE) * (1.0 - (1.0 - BOB_AIM_SHARE) * aim.clamp(0.0, 1.0));
    let phase = step_phase(speed_mps, time_s);
    [
        amplitude * 0.8 * phase.sin(),
        -amplitude * (2.0 * phase).cos(),
    ]
}

/// The weapon's sway `lag_deg` (`[pitch, yaw]`) shared between the eye and the weapon while
/// aimed: the camera's turn, `follow` (0 to 1, [`AIM_EYE_FOLLOW`]) of the sway times `aim`, and
/// the weapon's turn relative to the camera, the rest, so the two add up to the sway and the
/// sight's axis is off the view's middle by the rest. Numbers that are not finite leave the
/// eye where it is and the weapon with all of the sway.
pub fn eye_follow(lag_deg: [f64; 2], aim: f64, follow: f64) -> ([f64; 2], [f64; 2]) {
    if !(aim.is_finite() && follow.is_finite() && lag_deg.iter().all(|v| v.is_finite())) {
        return ([0.0; 2], lag_deg);
    }
    let share = follow.clamp(0.0, 1.0) * aim.clamp(0.0, 1.0);
    let eye = lag_deg.map(|v| v * share);
    (eye, [lag_deg[0] - eye[0], lag_deg[1] - eye[1]])
}

/// The view's frame at `eye` looking along `forward`, with the weapon's look hanging
/// `lag_deg` (`[pitch, yaw]`) behind: a model-to-world matrix for what the eye carries, the
/// glTF axes at the eye (+X right, +Y up, -Z forward). `None` for an eye or a forward that is
/// not finite, or a forward of no length.
pub fn view_frame(eye: DVec3, forward: DVec3, lag_deg: [f64; 2]) -> Option<DMat4> {
    let forward = forward.try_normalize()?;
    let pitch = rad_to_deg(forward.y.clamp(-1.0, 1.0).asin());
    // Straight up or down has no yaw of its own: the one it had just before is kept by the
    // pitch limit of every view; 0 does as well there.
    let yaw = yaw_of(forward.x, forward.z).unwrap_or(0.0);
    let yaw = wrap_deg(yaw + lag_deg.get(1).copied().unwrap_or(0.0));
    let pitch = (pitch + lag_deg.first().copied().unwrap_or(0.0)).clamp(-89.9, 89.9);
    let (sin_p, cos_p) = (deg_to_rad(pitch).sin(), deg_to_rad(pitch).cos());
    let ahead = yaw_forward(yaw) * cos_p + DVec3::Y * sin_p;
    let right = yaw_forward(yaw - 90.0);
    let up = right.cross(ahead);
    Some(DMat4::from_cols(
        right.extend(0.0),
        up.extend(0.0),
        (-ahead).extend(0.0),
        eye.extend(1.0),
    ))
}

/// Where a held model's origin is drawn, relative to `eye` looking along `forward`: the view's
/// frame, the bob, and the model between its hip offset and its aimed one by `held.aim`; a
/// body that lies rests it at the height of its sight (`held.lying`); what keeps it out of a
/// solid in front of the eye draws it back and turns it up about its origin, and lifts it off
/// the ground (`held.obstruct`, [`crate::obstruct`]); lowered while the character vaults it
/// turns about the end of its stock (`held.lower`), and over a switch of slot it drops about
/// its own origin (`held.switching`). `hold` is the model's hold. `None` for numbers that are
/// not finite ([`view_frame`] too).
pub fn root_frame(eye: DVec3, forward: DVec3, held: Held, hold: &Hold) -> Option<DMat4> {
    let [lag_pitch, lag_yaw] = held.lag_deg;
    let [bob_right, bob_up] = held.bob_m;
    let obstruct = held.obstruct;
    let numbers = [
        held.aim,
        held.lying,
        lag_pitch,
        lag_yaw,
        bob_right,
        bob_up,
        held.lower,
        held.switching,
        held.reload.unwrap_or(0.0),
        obstruct.back_m,
        obstruct.raise_deg,
        obstruct.lift_m,
        hold.eye_relief_m,
    ];
    let clean = eye.is_finite()
        && numbers.iter().all(|v| v.is_finite())
        && hold
            .hip_m
            .iter()
            .chain(&hold.hip_deg)
            .chain(&hold.sight_m)
            .all(|v| v.is_finite());
    if !clean {
        return None;
    }
    let view = view_frame(eye, forward, held.lag_deg)?;
    let [hip_pitch, hip_yaw, hip_roll] = hold.hip_deg;
    let turn = DQuat::from_euler(
        EulerRot::YXZ,
        deg_to_rad(hip_yaw),
        deg_to_rad(hip_pitch),
        deg_to_rad(hip_roll),
    );
    let [hip_x, hip_y, hip_z] = hold.hip_m;
    let [sx, sy, sz] = hold.sight_m;
    // Lying, the weapon rests with its sight line level with the eye: the hip pose's height
    // gives way to the sight's, by the share the body lies.
    let lying = held.lying.clamp(0.0, 1.0);
    let hip = DVec3::new(hip_x, hip_y + (-sy - hip_y) * lying, hip_z);
    let aimed = DVec3::new(-sx, -sy, -(hold.eye_relief_m + sz));
    let aim = held.aim.clamp(0.0, 1.0);
    let mut turn = turn.slerp(DQuat::IDENTITY, aim);
    let mut at = hip.lerp(aimed, aim);
    // A pose of its own from wherever the weapon is: to `at` and `turn` by the amount.
    let pose = |at: &mut DVec3, turn: &mut DQuat, share: f64, to: DVec3, to_turn: DQuat| {
        *at = at.lerp(to, share);
        *turn = turn.slerp(to_turn, share);
    };
    // Lowered on a toggle: low at the right, its muzzle down and a little across, whatever
    // the aim says. A body that lies is never drawn lowered, as the third person is not
    // (`hold::Skeleton::hold`): its weapon rests at the lying hip's.
    let down = if held.down.is_finite() {
        held.down.clamp(0.0, 1.0) * (1.0 - lying)
    } else {
        0.0
    };
    if down > 0.0 {
        pose(
            &mut at,
            &mut turn,
            down,
            DVec3::from(DOWN_M),
            DQuat::from_euler(
                EulerRot::YXZ,
                deg_to_rad(DOWN_DEG[1]),
                deg_to_rad(DOWN_DEG[0]),
                deg_to_rad(DOWN_DEG[2]),
            ),
        );
    }
    // The run's pose: low and across the view, the muzzle down and turned to the left; never
    // for a body that lies, which never runs.
    let run = if held.run.is_finite() {
        held.run.clamp(0.0, 1.0) * (1.0 - lying)
    } else {
        0.0
    };
    if run > 0.0 {
        pose(
            &mut at,
            &mut turn,
            run,
            DVec3::from(RUN_M),
            DQuat::from_euler(
                EulerRot::YXZ,
                deg_to_rad(RUN_DEG[1]),
                deg_to_rad(RUN_DEG[0]),
                deg_to_rad(RUN_DEG[2]),
            ),
        );
    }
    // Lowered over a switch of slot: the weapon drops about its own origin and its muzzle
    // comes down, as the third person's does ([`lowered`]); in the view until well on, so
    // its holster and draw clips are seen, and out of it at the half.
    let switching = held.switching.clamp(0.0, 1.0);
    if switching > 0.0 {
        turn *= DQuat::from_rotation_x(-deg_to_rad(LOWER_DEG) * switching);
        at -= DVec3::Y * (LOWER_M * switching);
    }
    // Lowered while the character vaults: turned about the end of its stock, so the stock
    // stays by the shoulder, and dropped out of the view.
    let lower = held.lower.clamp(0.0, 1.0);
    if lower > 0.0 {
        let turn_lower = DQuat::from_rotation_x(-deg_to_rad(LOWER_DEG) * lower);
        let stock = at + DVec3::from(LOWER_PIVOT_M);
        at = stock + turn_lower * (at - stock) - DVec3::Y * (LOWER_M * lower);
        turn *= turn_lower;
    }
    // A reload under way: the weapon tilts as the third person's does, about its origin
    // (where its grip is), and is brought to where the magazine is changed, by the tilt's
    // share.
    if let Some(done) = held.reload {
        let phase = crate::reload::pose_at(done as f32, false);
        let tilt = crate::reload::tilt_first_person(phase.tilt);
        let tilt = DQuat::from_xyzw(
            f64::from(tilt.x),
            f64::from(tilt.y),
            f64::from(tilt.z),
            f64::from(tilt.w),
        );
        let [px, py, pz] = crate::reload::PULL_FIRST_M;
        turn *= tilt;
        at += DVec3::new(f64::from(px), f64::from(py), f64::from(pz)) * f64::from(phase.tilt);
    }
    // The weapon's origin: at the hip or the sights, the bob aside, drawn back towards the
    // eye; about it the weapon is raised, and the whole of it is lifted off the ground.
    let origin = at + DVec3::new(bob_right, bob_up, obstruct.back_m);
    Some(
        DMat4::from_translation(DVec3::Y * obstruct.lift_m)
            * view
            * DMat4::from_translation(origin)
            * DMat4::from_rotation_x(deg_to_rad(obstruct.raise_deg))
            * DMat4::from_rotation_translation(turn, DVec3::ZERO),
    )
}

/// Where a shown model asset sits on an entity: the entity's own model, one of its
/// attachments, or the model of a slot of its `weapons` at a socket of its model
/// (`docs/design/held-weapon.md`, *Carried in slots*).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mount {
    /// The entity's own model.
    Own,
    /// An attachment ([`gamecraft_world::attachments`]): the chain of socket names from the
    /// entity's model, one per step of the mount.
    Attached(Vec<String>),
    /// The model of slot `index` of the entity's `weapons`
    /// ([`gamecraft_world::WeaponSlot::model`]), or the attachment at `path` below it (each
    /// name a socket of the model it is mounted on, as [`Mount::Attached`]'s are of the
    /// entity's model; [`gamecraft_world::WeaponSlot::attachments`]), at the socket of the
    /// entity's model the slot is at: its `held_socket` while the slot is the one in the hands,
    /// else its `stowed_socket`. Nowhere while that socket is not declared.
    Slot(usize, Vec<String>),
    /// Gear the entity wears: item `index` of its model's `wears` ([`gamecraft_world::gear`]),
    /// on the wearer's skeleton or at the socket of the wearer's model the item is mounted on.
    Worn(usize),
}

impl Mount {
    /// Whether this is the entity's own model.
    pub fn is_own(&self) -> bool {
        matches!(self, Mount::Own)
    }

    /// The attachment's chain of socket names from the entity's model; empty for the entity's
    /// own model, for gear, and for all a slot shows (a slot's chain is below its model, not
    /// the entity's: [`Mount::slot_below`]).
    pub fn path(&self) -> &[String] {
        match self {
            Mount::Own | Mount::Slot(..) | Mount::Worn(_) => &[],
            Mount::Attached(path) => path,
        }
    }

    /// What a slot shows below its model: the slot's index and the chain of socket names below
    /// that model (empty for the model itself). `None` for all that is not a slot's.
    pub fn slot_below(&self) -> Option<(usize, &[String])> {
        match self {
            Mount::Slot(index, path) => Some((*index, path)),
            Mount::Own | Mount::Attached(_) | Mount::Worn(_) => None,
        }
    }

    /// The item of the `wears` list this shows, if it is worn gear.
    pub fn worn(&self) -> Option<usize> {
        match self {
            Mount::Worn(index) => Some(*index),
            _ => None,
        }
    }

    /// The slot whose model this shows, itself or what is mounted on it, if it is a slot's.
    pub fn slot(&self) -> Option<usize> {
        match self {
            Mount::Slot(index, _) => Some(*index),
            _ => None,
        }
    }

    /// The mount of what the weapon is listed with below it (`carried_on`): a slot's model
    /// takes the attachment at `path` below it (a socket of the slot's model, then of what is
    /// mounted there), as the first person draws it ([`Mount::Slot`]); a model mounted on the
    /// entity's own takes the one at `path` from the entity's model.
    pub fn below(&self, path: &[String]) -> Mount {
        match self {
            Mount::Slot(index, _) => Mount::Slot(*index, path.to_vec()),
            Mount::Own | Mount::Attached(_) | Mount::Worn(_) => Mount::Attached(path.to_vec()),
        }
    }
}

/// The weapons a character has in its hands while the world plays, as the host hands them over
/// from the simulation (`gamecraft_sim::Carried`): the slot in its hands, and the switch under
/// way, if any. A character the host names none for is on its document's `active` slot,
/// switching nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hands {
    /// The slot in the hands: the document's `active` until a switch moves it.
    pub active: usize,
    /// The switch under way.
    pub switching: Option<Switch>,
}

/// A switch under way (the `switch_s` of the slot drawn): the slot put away, the slot drawn,
/// and how far it has gone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switch {
    /// The slot put away.
    pub from: usize,
    /// The slot drawn: the one in the hands from the simulation's first tick of the switch.
    pub to: usize,
    /// How far the switch has gone: 0 when it began, 1 when the slot drawn can fire.
    pub progress: f64,
}

impl Hands {
    /// No weapon in the hands: every slot is where it is stowed, and a weapon mounted on the
    /// body's own hand is not drawn. For a character whose hands are on something else (a
    /// seat's `hands`) or whose seat keeps its weapon quiet (`weapons: false`).
    pub const EMPTY: Hands = Hands {
        active: usize::MAX,
        switching: None,
    };

    /// Whether nothing is in the hands ([`Self::EMPTY`]).
    pub fn is_empty(&self) -> bool {
        *self == Self::EMPTY
    }

    /// On the document's word: slot `active` in the hands, switching nothing.
    pub const fn on_document(active: usize) -> Hands {
        Hands {
            active,
            switching: None,
        }
    }

    /// The slot the picture holds: over a switch, the slot put away while the weapon is
    /// lowered (the first half), then the slot drawn while it is raised; else the slot in the
    /// hands.
    pub fn held(&self) -> usize {
        self.switching.map_or(self.active, |switch| switch.held())
    }

    /// How far the weapon in the hands is lowered over the switch, 0 to 1: nothing without a
    /// switch ([`Switch::lowered`]).
    pub fn lower(&self) -> f64 {
        self.switching.map_or(0.0, |switch| switch.lowered())
    }
}

impl Switch {
    /// The slot the picture holds at this point of the switch: the slot put away until its
    /// half, the slot drawn from it.
    pub fn held(&self) -> usize {
        if self.progress < 0.5 {
            self.from
        } else {
            self.to
        }
    }

    /// How far the weapon in the hands is lowered: down over the first half of the switch (the
    /// slot put away leaves the view), up over the second (the slot drawn comes into it), as
    /// a vault lowers it ([`Held::lower`]). A progress that is not finite lowers nothing.
    pub fn lowered(&self) -> f64 {
        lower_over(self.progress)
    }
}

/// How far a weapon is lowered at `progress` (0 to 1) of a switch: 0 at both ends and 1 at the
/// half. A number that is not finite lowers nothing.
pub fn lower_over(progress: f64) -> f64 {
    if !progress.is_finite() {
        return 0.0;
    }
    1.0 - (2.0 * progress.clamp(0.0, 1.0) - 1.0).abs()
}

/// The frame a model is drawn on while a switch of slot lowers it `lower` (0 to 1) where it
/// would otherwise sit at `frame`, in a parent whose +Y is up (a character's model): dropped
/// [`LOWER_M`] down the parent's, and its muzzle turned [`LOWER_DEG`] down about its own
/// origin, whatever the frame's place in the parent, as [`root_frame`] lowers a held weapon
/// over a switch ([`Held::switching`]). A vault's lowering, which turns about the end of the
/// stock ([`LOWER_PIVOT_M`]), is the first person's alone: the third person's vault is the
/// body's pose.
pub fn lowered(frame: DMat4, lower: f64) -> DMat4 {
    if !(lower.is_finite() && lower > 0.0) {
        return frame;
    }
    let lower = lower.clamp(0.0, 1.0);
    DMat4::from_translation(DVec3::new(0.0, -LOWER_M * lower, 0.0))
        * frame
        * DMat4::from_rotation_x(-deg_to_rad(LOWER_DEG) * lower)
}

/// What a character carries, for the first person: its weapon, how the weapon is held, and the
/// point it is aimed on. For a character that carries `weapons` the weapon is the model of the
/// slot in its hands ([`carried`]); else the first model mounted on the character's own model,
/// in the order of the file, with all that is mounted on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Carried {
    /// Where the weapon sits: the slot in the hands, or the mount on the character's model
    /// (one socket name).
    pub weapon: Mount,
    /// How it is held: what its file declares, else the defaults.
    pub hold: Hold,
    /// The sight point, metres in the weapon's own axes: the centre of the lens of the first
    /// optic mounted on the weapon that has one (the host measured it from the optic's first
    /// reticle that can be drawn), else the weapon's declared sight node, else the default
    /// height over its origin.
    pub sight_m: [f64; 3],
    /// The muzzle, metres in the weapon's own axes: the `muzzle` socket of the weapon or of
    /// the last model mounted along its muzzles, else the front of its box; `None` when
    /// neither is known.
    pub muzzle_m: Option<[f64; 3]>,
    /// Whether the sight is an optic's lens.
    pub sight_is_lens: bool,
    /// How the view focuses with the weapon at the hip: its hold's `focus_zoom` and
    /// `focus_steady`, the defaults for what it declares.
    pub focus_hip: Focus,
    /// How the view focuses on its sight: the optic's, when the sight is its lens, else the
    /// weapon's own (its iron sights).
    pub focus_sight: Focus,
    /// What the lens aimed through declares of itself as a telescope
    /// ([`gamecraft_world::held::Lens`]: its magnification, its true field, its reticle image,
    /// its eyepiece): `None` through iron sights and through a lens that declares none of it.
    pub lens: Option<Lens>,
    /// Where the model that declares the lens is mounted, when the sight is a lens: it is
    /// left out of the first person while the eye looks through a telescopic one
    /// ([`crate::scope`]).
    pub lens_model: Option<Mount>,
}

/// What `entity` carries if it has a weapon with a model ([`Carried`]); `None` otherwise, and
/// for a chain whose sockets were not measured (nothing of it is drawn then).
///
/// A character that carries `weapons` holds the model of the slot in its hands (`slot`: its
/// index; `None`, the document's `active`), with what is mounted on it: nothing else mounted
/// on the character's model is held then, and a slot without a model holds what the
/// character's model mounts at the held socket (`carried_in`). Any other entity holds the
/// first model mounted on its own model, in the order of the file, with all that is mounted
/// on it.
pub fn carried(world: &World, entity: &Entity) -> Option<Carried> {
    carried_in(world, entity, None)
}

/// What `entity` carries in `slot`, or in its document's active slot when `slot` is absent.
/// A character with weapon slots carries the item in the slot it holds, mounted on its hand
/// ([`crate::held_item::in_hands`]). A character with `weapons` carries the model of the slot,
/// with what is mounted on it ([`gamecraft_world::WeaponSlot::attachments`]); a slot without a
/// model holds what the character's own model mounts at the held socket (the slot's
/// `held_socket`, else [`crate::held_item::HELD_SOCKET`]), as a `launcher` character's weapon is
/// held, and nothing when nothing is mounted there. The slot of empty hands
/// ([`Hands::EMPTY`]) is nothing whatever the character carries.
pub fn carried_in(world: &World, entity: &Entity, slot: Option<usize>) -> Option<Carried> {
    if slot == Some(Hands::EMPTY.active) {
        return None;
    }
    let shown = crate::held_item::in_hands(world, entity);
    let entity = &*shown;
    let model = entity.model()?;
    if let Some(weapons) = entity.weapons() {
        let index = slot.unwrap_or(weapons.active);
        let slot = weapons.slots.get(index)?;
        if let Some(asset) = &slot.model {
            // The slot's model with what is mounted on it, in the model's own axes.
            let sockets = world.all_model_sockets();
            let mounts = &slot.attachments;
            return carried_on(
                world,
                Mount::Slot(index, Vec::new()),
                asset,
                &attachments::shown_in(mounts),
                &mut |path| attachments::frame_below(asset, mounts, sockets, path),
                muzzle_below(world, asset, mounts),
            );
        }
        // A slot without a model: what the character's own model mounts at the held socket.
        let socket = held_socket_of(slot);
        if !model.attachments.iter().any(|a| a.socket == socket) {
            return None;
        }
        let root = [socket.to_string()];
        return carried_attached(world, entity, model, &root);
    }
    let shown = attachments::shown(model);
    let first = shown.first()?;
    carried_attached(world, entity, model, &first.path)
}

/// The socket of a character's model a slot's weapon is held at: the slot's `held_socket`,
/// else the hand ([`crate::held_item::HELD_SOCKET`]).
pub(crate) fn held_socket_of(slot: &gamecraft_world::WeaponSlot) -> &str {
    slot.held_socket
        .as_deref()
        .unwrap_or(crate::held_item::HELD_SOCKET)
}

/// Whether `mount` shows the weapon `entity` holds mounted on its own model, or what is mounted
/// on that weapon: what is on its hand ([`crate::held_item::HELD_SOCKET`], where an item it holds
/// is mounted too), at the held socket of a slot without a model, or, for a character with a
/// plain `launcher`, its first attachment ([`carried_in`]).
pub(crate) fn is_mounted_weapon(entity: &Entity, mount: &Mount) -> bool {
    let Some(socket) = mount.path().first() else {
        return false;
    };
    if socket == crate::held_item::HELD_SOCKET {
        return true;
    }
    if let Some(weapons) = entity.weapons() {
        return weapons
            .slots
            .iter()
            .any(|slot| slot.model.is_none() && held_socket_of(slot) == socket);
    }
    entity.launcher().is_some()
        && entity
            .model()
            .and_then(|model| model.attachments.first())
            .is_some_and(|first| first.socket == *socket)
}

/// The weapon at `root` (a socket of the entity's model, with what is mounted below it): the
/// first model mounted there, in the order of the file, and all that is mounted on it.
fn carried_attached(
    world: &World,
    entity: &Entity,
    model: &gamecraft_world::Model,
    root: &[String],
) -> Option<Carried> {
    let shown = attachments::shown(model);
    let weapon = shown.iter().find(|s| s.path == root)?;
    let weapon_root = crate::attachments::relative(world, entity, model, &weapon.path)?;
    carried_on(
        world,
        Mount::Attached(weapon.path.clone()),
        &weapon.asset,
        &shown,
        &mut |path| {
            Some(weapon_root.inverse() * crate::attachments::relative(world, entity, model, path)?)
        },
        muzzle_below(world, &weapon.asset, below_of(model, root)),
    )
}

/// What is mounted on the attachment at `path` below `model` (the model's own list for an
/// empty `path`).
fn below_of<'a>(model: &'a gamecraft_world::Model, path: &[String]) -> &'a [Attachment] {
    attachments::walk(model, path)
        .and_then(|chain| chain.last().map(|a| a.attachments.as_slice()))
        .unwrap_or(&model.attachments)
}

/// The weapon of asset `asset` shown as `weapon`, with what is mounted below it (`listed`: the
/// mounts below it, depth first; those under the weapon's own root are looked through for an
/// optic): `frame_of` gives the frame of a mount below the weapon, in the weapon's own axes
/// (the weapon itself is the identity); `muzzle` is its muzzle, in its own axes.
fn carried_on(
    world: &World,
    weapon: Mount,
    asset: &str,
    listed: &[attachments::Shown],
    frame_of: &mut dyn FnMut(&[String]) -> Option<DMat4>,
    muzzle: Option<[f64; 3]>,
) -> Option<Carried> {
    let measured = world.model_held(asset);
    let mut hold = measured.map_or_else(Hold::default, HeldModel::hold);
    let centre = measured.and_then(|m| m.lens_m);
    // The weapon itself, when its file declares a lens, is the sight; else an optic anywhere
    // below it that declares one: the first in the file's order.
    let mut sight_m = centre.unwrap_or(hold.sight_m);
    let mut sight_is_lens = centre.is_some();
    // An optic that is the weapon itself (a lens its own model declares) may say how far
    // the eye is behind it.
    if let Some(relief) = measured
        .and_then(|m| m.lens.as_ref())
        .and_then(|lens| lens.eye_relief_m)
    {
        hold.eye_relief_m = relief;
    }
    // What the lens aimed through declares of itself as a telescope, and the model that
    // declares it.
    let mut lens = centre.and_then(|_| measured.and_then(|m| m.lens.clone()));
    let mut lens_model = centre.map(|_| weapon.clone());
    // Through its own iron sights the weapon's focus is the hold's; through an optic it is
    // the optic's (the weapon's own lens too, when it is the sight), and the optic's lens
    // says what it is as a telescope.
    let mut focus_sight = centre
        .and_then(|_| measured.and_then(|m| m.lens_focus))
        .unwrap_or(hold.focus);
    let root = weapon.path();
    for below in listed {
        if below.path.len() <= root.len() || !below.path.starts_with(root) {
            continue;
        }
        let Some(measured) = world.model_held(&below.asset) else {
            continue;
        };
        let Some(centre) = measured.lens_m else {
            continue;
        };
        let Some(below_root) = frame_of(&below.path) else {
            continue;
        };
        sight_m = below_root
            .transform_point3(DVec3::from_array(centre))
            .to_array();
        focus_sight = measured.lens_focus.unwrap_or_default();
        sight_is_lens = true;
        lens = measured.lens.clone();
        lens_model = Some(weapon.below(&below.path));
        break;
    }
    // An optic with an eye relief of its own is aimed from that one, in both persons.
    if let Some(relief) = lens.as_ref().and_then(|lens| lens.eye_relief_m) {
        hold.eye_relief_m = relief;
    }
    Some(Carried {
        weapon,
        hold,
        sight_m,
        muzzle_m: muzzle,
        sight_is_lens,
        focus_hip: hold.focus,
        focus_sight,
        lens,
        lens_model,
    })
}

/// The socket's frame as a matrix: its rotation, then its position, as
/// [`gamecraft_world::attachments::place`] composes a mount's.
pub(crate) fn socket_frame(socket: &gamecraft_world::Socket) -> DMat4 {
    DMat4::from_rotation_translation(
        DQuat::from_array(socket.rotation),
        DVec3::from_array(socket.position),
    )
}

/// The muzzle of the weapon of asset `asset` with `below` mounted on it, in the weapon's own
/// axes: along the `muzzle` sockets from the weapon down through what is mounted on them; the
/// front of the last model's box when it has no such socket. `None` when neither is known.
fn muzzle_below(world: &World, asset: &str, below: &[Attachment]) -> Option<[f64; 3]> {
    let mut frame = DMat4::IDENTITY;
    let mut current: Option<&Attachment> = below.iter().find(|m| m.socket == "muzzle");
    let mut asset = asset.to_string();
    let mut depth = 0usize;
    loop {
        depth += 1;
        let Some(sockets) = world.model_sockets(&asset) else {
            break;
        };
        let Some(muzzle) = sockets.get("muzzle") else {
            break;
        };
        frame *= socket_frame(muzzle);
        let Some(next) = current else {
            return Some(frame.w_axis.truncate().to_array());
        };
        if depth >= gamecraft_world::MAX_ATTACHMENT_DEPTH {
            break;
        }
        frame *= DMat4::from_scale(DVec3::splat(next.scale));
        asset.clone_from(&next.asset);
        current = Some(next);
    }
    world.model_bounds(asset.as_str()).and_then(front_of_box)
}

/// The middle of the front face (the -Z end) of a model's box.
fn front_of_box(bounds: &ModelBounds) -> Option<[f64; 3]> {
    let [x0, y0, front] = bounds.min;
    let [x1, y1, _] = bounds.max;
    Some([(x0 + x1) * 0.5, (y0 + y1) * 0.5, front])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Camera;
    use gamecraft_math::deg_to_rad;
    use gamecraft_world::held::{FOCUS_STEADY_MAX, FOCUS_ZOOM_DEFAULT, FOCUS_ZOOM_MAX};

    const EYE: DVec3 = DVec3::new(3.0, 1.65, -2.0);

    /// A look of `yaw_deg` and `pitch_deg`.
    fn look(yaw_deg: f64, pitch_deg: f64) -> DVec3 {
        let p = deg_to_rad(pitch_deg);
        yaw_forward(yaw_deg) * p.cos() + DVec3::Y * p.sin()
    }

    /// The tangent of half a 70 degree view.
    fn edge() -> f64 {
        35.0_f64.to_radians().tan()
    }

    /// Whether a point of a 70 degree view, 16 to 9, seen from the eye, is in the picture.
    fn in_view(p: DVec3) -> bool {
        let half = edge();
        p.z < 0.0 && p.y.abs() < p.z.abs() * half && p.x.abs() < p.z.abs() * half * 16.0 / 9.0
    }

    /// The corners of the example weapon's stock at `z` behind its origin, in its own axes:
    /// the box from 10 to 40 cm behind its origin and 10 to 14 cm over it.
    fn stock(z: f64) -> Vec<DVec3> {
        [-0.015, 0.015]
            .iter()
            .flat_map(|x| [0.1, 0.14].iter().map(move |y| DVec3::new(*x, *y, z)))
            .collect()
    }

    /// Whether the stock of a weapon on `frame` stays where it should in a 70 degree view:
    /// its end (40 cm behind the origin) out of the view, its middle (25 cm) no further in
    /// than the right third of the view's width. What is said of each point with `said`.
    fn stock_stays_out(frame: DMat4, said: &str) {
        for stock in stock(0.4) {
            let p = frame.transform_point3(stock) - EYE;
            assert!(!in_view(p), "{said}: the end of the stock out: {p}");
        }
        for stock in stock(0.25) {
            let p = frame.transform_point3(stock) - EYE;
            assert!(
                !in_view(p) || p.x > 0.7 * p.z.abs() * edge() * 16.0 / 9.0,
                "{said}: the stock along the right edge: {p}"
            );
        }
    }

    /// The direction a frame's -Z points, as (yaw, pitch) degrees.
    fn pointing(frame: DMat4) -> (f64, f64) {
        let ahead = -frame.z_axis.truncate();
        let pitch = rad_to_deg(ahead.y.asin());
        (yaw_of(ahead.x, ahead.z).unwrap_or(0.0), pitch)
    }

    #[test]
    fn a_lowered_weapon_drops_and_its_muzzle_comes_down() {
        let level = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        let up = root_frame(EYE, look(0.0, 0.0), Held::HIP, &level).unwrap();
        let lowered =
            |lower: f64| root_frame(EYE, look(0.0, 0.0), Held { lower, ..Held::HIP }, &level);
        let down = lowered(1.0).unwrap();
        let (_, up_pitch) = pointing(up);
        let (_, down_pitch) = pointing(down);
        assert!(
            (up_pitch - down_pitch - LOWER_DEG).abs() < 1e-9,
            "its muzzle comes down {LOWER_DEG} degrees: {down_pitch}"
        );
        // Turned about the end of its stock: that stays where it was, less the drop, and the
        // origin goes down by more than the drop.
        let stock = |f: DMat4| f.transform_point3(DVec3::from(LOWER_PIVOT_M));
        let stock_up = stock(up);
        let stock_down = stock(down);
        assert!(
            ((stock_up - stock_down) - DVec3::Y * LOWER_M).length() < 1e-9,
            "the stock's end drops {} m and stays: {} against {}",
            LOWER_M,
            stock_up,
            stock_down
        );
        assert!(
            up.w_axis.y - down.w_axis.y > LOWER_M,
            "the origin goes down by more than the drop: {} against {}",
            up.w_axis.y,
            down.w_axis.y
        );
        // The muzzle, a metre ahead of the origin, is out of the view: below the bottom edge
        // of a 70 degree view where it is ahead.
        let muzzle = |f: DMat4| f.transform_point3(DVec3::new(0.0, 0.0, -0.75));
        let m = muzzle(down) - EYE;
        assert!(
            m.y < m.z.abs() * (35.0_f64.to_radians().tan()),
            "out of view: {m}"
        );
        // Half way the muzzle is half way down and the stock's end half its drop; beyond the
        // whole is no further; not a number draws nothing.
        let half = lowered(0.5).unwrap();
        let (_, half_pitch) = pointing(half);
        assert!((up_pitch - half_pitch - 0.5 * LOWER_DEG).abs() < 1e-9);
        assert!(((stock_up - stock(half)) - DVec3::Y * (0.5 * LOWER_M)).length() < 1e-9);
        let over = lowered(7.0).unwrap();
        assert!((up.w_axis.y - over.w_axis.y - (up.w_axis.y - down.w_axis.y)).abs() < 1e-9);
        assert!(lowered(f64::NAN).is_none());
        assert_eq!(Held::at(0.0, [0.0; 2], 0.0, 0.0).lower, 0.0);
    }

    /// The top of the test rifle's barrel at its muzzle: 5 cm over its origin, 50 cm ahead.
    fn muzzle_top(frame: DMat4) -> DVec3 {
        frame.transform_point3(DVec3::new(0.0, 0.052, -0.5)) - EYE
    }

    /// A switch of slot lowers the weapon in the hands about its own origin
    /// ([`Held::switching`]): at the half of the lowering the origin has dropped half of
    /// [`LOWER_M`] and its muzzle has come down half of [`LOWER_DEG`], the stock's end with it
    /// (a switch is not a vault, whose lowering turns about the stock's end: that one has taken
    /// the weapon out of the view by then); the top of the barrel at the muzzle is still in a
    /// 70 degree view, lower than at rest and at the right, where its holster and draw clips
    /// are seen; at the whole of the lowering it is out of the view.
    #[test]
    fn a_switch_lowers_the_weapon_about_its_own_origin_and_keeps_it_in_view_until_well_on() {
        let level = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        let up = root_frame(EYE, look(0.0, 0.0), Held::HIP, &level).unwrap();
        let switching = |switching: f64| {
            root_frame(
                EYE,
                look(0.0, 0.0),
                Held {
                    switching,
                    ..Held::HIP
                },
                &level,
            )
        };
        let half = switching(0.5).unwrap();
        // The origin drops half the drop, and moves no other way.
        assert!(
            (up.w_axis.y - half.w_axis.y - 0.5 * LOWER_M).abs() < 1e-9
                && (up.w_axis.x - half.w_axis.x).abs() < 1e-9
                && (up.w_axis.z - half.w_axis.z).abs() < 1e-9,
            "the origin at the half: {} against {}",
            up.w_axis,
            half.w_axis
        );
        let (_, up_pitch) = pointing(up);
        let (_, half_pitch) = pointing(half);
        assert!(
            (up_pitch - half_pitch - 0.5 * LOWER_DEG).abs() < 1e-9,
            "its muzzle comes down half way: {half_pitch}"
        );
        // The stock's end moves with the weapon: it is not what the weapon turns about.
        let stock = |f: DMat4| f.transform_point3(DVec3::from(LOWER_PIVOT_M));
        assert!(
            (stock(up) - stock(half)).length() > 0.05,
            "the stock's end goes down with the weapon: {} against {}",
            stock(up),
            stock(half)
        );
        // The top of the barrel at the muzzle: in the view at the half, lower than at rest and
        // at the right; out of it at the whole.
        let (rest, now) = (muzzle_top(up), muzzle_top(half));
        assert!(in_view(now), "at the half of the switch: {now}");
        assert!(
            now.y < rest.y && now.x > 0.0,
            "lower than at rest, at the right: {now} against {rest}"
        );
        assert!(
            !in_view(muzzle_top(switching(1.0).unwrap())),
            "at the whole of the switch the muzzle is out of the view"
        );
        // A vault's lowering by the same amount: turned about the stock's end, the muzzle is
        // out of the view already.
        let vault = root_frame(
            EYE,
            look(0.0, 0.0),
            Held {
                lower: 0.5,
                ..Held::HIP
            },
            &level,
        )
        .unwrap();
        assert!(
            !in_view(muzzle_top(vault)),
            "a vault: {}",
            muzzle_top(vault)
        );
        assert_eq!(Held::HIP.switching, 0.0);
        assert_eq!(Held::HIP.switching(0.25).switching, 0.25);
        // Both at once: the switch's drop, then the vault's turn about the stock's end of
        // what is left.
        let both = root_frame(
            EYE,
            look(0.0, 0.0),
            Held {
                lower: 0.5,
                switching: 0.5,
                ..Held::HIP
            },
            &level,
        )
        .unwrap();
        assert!(!in_view(muzzle_top(both)));
        assert!(
            root_frame(
                EYE,
                look(0.0, 0.0),
                Held {
                    switching: f64::NAN,
                    ..Held::HIP
                },
                &level
            )
            .is_none()
        );
    }

    /// The third person's lowering over a switch ([`lowered`]) drops the weapon about its own
    /// origin wherever it is mounted: a model at a socket 1.7 m up (a head) has dropped 10 cm
    /// at half the lowering, its muzzle 20 degrees down, and has moved no other way (turned
    /// about a stock's end fixed in the parent's axes, a weapon up there would swing away by
    /// more than a metre); the whole of it drops the whole, beyond it no further, nothing and
    /// a number that is not finite lower nothing.
    #[test]
    fn the_third_person_lowers_a_switching_weapon_about_its_own_origin_wherever_it_is_mounted() {
        let frame = DMat4::from_translation(DVec3::new(0.2, 1.7, -0.05));
        let half = lowered(frame, 0.5);
        assert!(
            (half.w_axis.truncate() - DVec3::new(0.2, 1.6, -0.05)).length() < 1e-9,
            "the origin at the half: {}",
            half.w_axis
        );
        let bore = half.transform_vector3(DVec3::NEG_Z);
        assert!(
            (bore.y + 20.0_f64.to_radians().sin()).abs() < 1e-9
                && (bore.z + 20.0_f64.to_radians().cos()).abs() < 1e-9,
            "its muzzle comes down 20 degrees: {bore}"
        );
        // A mount of its own turn (a socket on the back, the muzzle up) is dropped the same in
        // its parent: down, and turned 20 degrees further about its own origin.
        let back = frame * DMat4::from_rotation_x(deg_to_rad(90.0));
        let back_half = lowered(back, 0.5);
        assert!(
            (back_half.w_axis.truncate() - DVec3::new(0.2, 1.6, -0.05)).length() < 1e-9,
            "{}",
            back_half.w_axis
        );
        let bore = back_half.transform_vector3(DVec3::NEG_Z);
        assert!(
            (bore.x).abs() < 1e-9 && (bore.z + 20.0_f64.to_radians().sin()).abs() < 1e-9,
            "{bore}"
        );
        let whole = lowered(frame, 1.0);
        assert!((whole.w_axis.truncate() - DVec3::new(0.2, 1.7 - LOWER_M, -0.05)).length() < 1e-9);
        assert_eq!(lowered(frame, 7.0), whole);
        assert_eq!(lowered(frame, 0.0), frame);
        assert_eq!(lowered(frame, -1.0), frame);
        assert_eq!(lowered(frame, f64::NAN), frame);
    }

    #[test]
    fn a_weapon_lowered_on_a_toggle_has_its_own_low_pose_whatever_the_aim() {
        let level = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        let up = root_frame(EYE, look(0.0, 0.0), Held::HIP, &level).unwrap();
        let down = |down: f64, aim: f64| {
            root_frame(
                EYE,
                look(0.0, 0.0),
                Held::at(aim, [0.0; 2], 0.0, 0.0).lowered_by(down),
                &level,
            )
        };
        // The same low pose from the hip and from the sights.
        for aim in [0.0, 1.0] {
            let low = down(1.0, aim).unwrap();
            assert!(
                ((low.w_axis.truncate() - EYE) - DVec3::from(DOWN_M)).length() < 1e-9,
                "aim {aim}: the origin at DOWN_M: {} against {}",
                low.w_axis.truncate() - EYE,
                DVec3::from(DOWN_M)
            );
            let (yaw, pitch) = pointing(low);
            assert!(
                (pitch - DOWN_DEG[0]).abs() < 1e-9 && (yaw - DOWN_DEG[1]).abs() < 1e-9,
                "aim {aim}: its turn: {yaw} {pitch}"
            );
            // The top of its rear sight shows low in the view and the muzzle lower still,
            // towards the left; the stock (a box from 10 to 40 cm behind the origin, 10 to 14
            // cm over it) stays out of the view, past its right edge.
            let top = low.transform_point3(DVec3::new(0.0, 0.18, 0.05)) - EYE;
            assert!(
                in_view(top) && top.y < 0.0,
                "aim {aim}: the top of the sight in the view, low: {top}"
            );
            let muzzle = low.transform_point3(DVec3::new(0.0, 0.13, -0.75)) - EYE;
            assert!(
                in_view(muzzle) && muzzle.x < 0.0 && muzzle.y < 0.75 * muzzle.z.abs() * edge(),
                "aim {aim}: the muzzle low in the view, to the left: {muzzle}"
            );
            stock_stays_out(low, &format!("aim {aim}"));
        }
        // Half way is half way between the hip and the pose.
        let half = down(0.5, 0.0).unwrap();
        let mid = (up.w_axis.truncate() + DVec3::from(DOWN_M) + EYE) * 0.5;
        assert!((half.w_axis.truncate() - mid).length() < 1e-9);
        assert_eq!(Held::HIP.down, 0.0);
    }

    /// A body that lies is never drawn lowered, as the third person is not (`hold::Down`):
    /// lowered on a toggle and in the run's pose, its weapon rests at the lying hip's pose
    /// all the same; half lying, the poses count half. In the first person the body follows
    /// the weapon, and would reach after one drawn 30 cm under a lying eye.
    #[test]
    fn a_lying_body_s_weapon_is_never_drawn_lowered() {
        use crate::hold::Down;
        let level = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        let frame = |held: Held| root_frame(EYE, look(0.0, 0.0), held, &level).unwrap();
        let lowered = Down {
            lowered: 1.0,
            run: 0.0,
        };
        let running = Down {
            lowered: 0.0,
            run: 1.0,
        };
        for aim in [0.0, 1.0] {
            let rest = frame(Held {
                lying: 1.0,
                ..Held::at(aim, [0.0; 2], 0.0, 0.0)
            });
            for (said, down) in [("lowered", lowered), ("running", running)] {
                let drawn = frame(
                    Held {
                        lying: 1.0,
                        ..Held::at(aim, [0.0; 2], 0.0, 0.0)
                    }
                    .down(down),
                );
                let far = drawn
                    .to_cols_array()
                    .iter()
                    .zip(rest.to_cols_array())
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f64::max);
                assert!(
                    far < 1e-12,
                    "lying, aim {aim}, {said}: the weapon moved by {far}"
                );
            }
        }
        // Half lying: the lowered pose counts half, from the hip's.
        let hip = frame(Held {
            lying: 0.5,
            ..Held::HIP
        });
        let half = frame(
            Held {
                lying: 0.5,
                ..Held::HIP
            }
            .down(lowered),
        );
        let mid = hip.w_axis.truncate().lerp(EYE + DVec3::from(DOWN_M), 0.5);
        assert!(
            (half.w_axis.truncate() - mid).length() < 1e-9,
            "{} against {mid}",
            half.w_axis.truncate()
        );
    }

    #[test]
    fn a_run_pose_drops_the_weapon_and_turns_it_across() {
        let level = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        let up = root_frame(EYE, look(0.0, 0.0), Held::HIP, &level).unwrap();
        let running = |run: f64| root_frame(EYE, look(0.0, 0.0), Held::HIP.running(run), &level);
        let run = running(1.0).unwrap();
        assert!(
            ((run.w_axis.truncate() - EYE) - DVec3::from(RUN_M)).length() < 1e-9,
            "the origin at RUN_M: {} against {}",
            run.w_axis.truncate() - EYE,
            DVec3::from(RUN_M)
        );
        let (run_yaw, run_pitch) = pointing(run);
        assert!(
            (run_yaw - RUN_DEG[1]).abs() < 1e-9,
            "its muzzle turns {} degrees to the left: {run_yaw}",
            RUN_DEG[1]
        );
        assert!(
            (run_pitch - RUN_DEG[0]).abs() < 1e-9,
            "and comes down {} degrees: {run_pitch}",
            RUN_DEG[0]
        );
        // The top of its rear sight shows low in the view; its muzzle is out of it at the
        // lower left, and its stock past its right edge.
        let top = run.transform_point3(DVec3::new(0.0, 0.18, 0.05)) - EYE;
        assert!(
            in_view(top) && top.y < 0.0,
            "the top of the sight in the view, low: {top}"
        );
        let muzzle = run.transform_point3(DVec3::new(0.0, 0.13, -0.75)) - EYE;
        assert!(
            !in_view(muzzle) && muzzle.x < 0.0 && muzzle.y < 0.0,
            "the muzzle out of the view, to the lower left: {muzzle}"
        );
        stock_stays_out(run, "the run's pose");
        // Half way is half of it, a number that is not finite runs nothing.
        let half = running(0.5).unwrap();
        let mid = (up.w_axis.truncate() + DVec3::from(RUN_M) + EYE) * 0.5;
        assert!((half.w_axis.truncate() - mid).length() < 1e-9);
        let over = running(9.0).unwrap();
        assert!((over.w_axis.truncate() - run.w_axis.truncate()).length() < 1e-9);
        assert!(running(f64::NAN).is_some());
        let nan = running(f64::NAN).unwrap();
        assert!((nan.w_axis.truncate() - up.w_axis.truncate()).length() < 1e-9);
    }

    #[test]
    fn a_switch_selects_the_visible_slot_and_lowers_only_between_ends() {
        let mut switch = Switch {
            from: 0,
            to: 1,
            progress: 0.0,
        };
        assert_eq!((switch.held(), switch.lowered()), (0, 0.0));
        switch.progress = 0.25;
        assert_eq!((switch.held(), switch.lowered()), (0, 0.5));
        switch.progress = 0.5;
        assert_eq!((switch.held(), switch.lowered()), (1, 1.0));
        switch.progress = 1.0;
        assert_eq!((switch.held(), switch.lowered()), (1, 0.0));
        switch.progress = f64::NAN;
        assert_eq!(switch.lowered(), 0.0);
    }

    #[test]
    fn the_weapon_follows_the_look_and_the_body_does_not() {
        // A hold that turns nothing: the weapon's forward is the look's, whatever the look.
        let level = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        for (yaw, pitch) in [(0.0, 20.0), (120.0, -35.0), (271.0, 0.0), (359.5, 60.0)] {
            let root = root_frame(EYE, look(yaw, pitch), Held::HIP, &level).unwrap();
            let (weapon_yaw, weapon_pitch) = pointing(root);
            assert!(
                (weapon_pitch - pitch).abs() < 1e-6,
                "{weapon_pitch} against {pitch}"
            );
            assert!(
                (wrap_deg_signed(weapon_yaw - yaw)).abs() < 1e-6,
                "{weapon_yaw} against {yaw}"
            );
            // Its origin sits at the hip offset from the eye, whichever way the eye looks.
            let view = view_frame(EYE, look(yaw, pitch), [0.0; 2]).unwrap();
            let want = view.transform_point3(DVec3::from_array(level.hip_m));
            assert!(
                (root.w_axis.truncate() - want).length() < 1e-9,
                "{} against {want}",
                root.w_axis.truncate()
            );
        }
        // The default hip pose (2 degrees of yaw, 4 of roll): pitched 20 up, the weapon is
        // too, within a tenth of a degree, and turned 2 degrees aside: a little.
        let root = root_frame(EYE, look(0.0, 20.0), Held::HIP, &Hold::default()).unwrap();
        let (weapon_yaw, weapon_pitch) = pointing(root);
        assert!((weapon_pitch - 20.0).abs() < 0.1, "{weapon_pitch}");
        assert!((weapon_yaw - 2.0).abs() < 0.2, "{weapon_yaw}");
        // A lag turns the weapon with the look it hangs behind, not with another one: 4
        // degrees below and 3 to the right of a look 20 up.
        let root = root_frame(
            EYE,
            look(0.0, 20.0),
            Held {
                lag_deg: [-4.0, 3.0],
                ..Held::HIP
            },
            &level,
        )
        .unwrap();
        let (weapon_yaw, weapon_pitch) = pointing(root);
        assert!((weapon_pitch - 16.0).abs() < 0.1, "{weapon_pitch}");
        assert!(
            (wrap_deg_signed(weapon_yaw - 3.0)).abs() < 0.1,
            "{weapon_yaw}"
        );
    }

    #[test]
    fn at_the_hip_the_middle_of_the_view_is_free() {
        // A rifle the size of a carbine: 0.07 wide, 0.23 tall, 0.88 long, its muzzle 0.62 m
        // ahead of its origin.
        let (lo, hi) = (
            DVec3::new(-0.04, -0.10, -0.62),
            DVec3::new(0.03, 0.13, 0.26),
        );
        let hold = Hold::default();
        let camera = Camera {
            position: EYE.to_array(),
            target: (EYE + look(30.0, 10.0)).to_array(),
            fov_y_deg: 70.0,
        };
        let forward = DVec3::from_array(camera.target) - EYE;
        let root = root_frame(EYE, forward, Held::HIP, &hold).unwrap();
        // The ray of the middle of the view, in the weapon's own axes: it misses the box.
        let inverse = root.inverse();
        let ray_origin = inverse.transform_point3(EYE);
        let ray_dir = (inverse.transform_vector3(forward)).normalize();
        assert!(!hits_box(ray_origin, ray_dir, lo, hi));
        // And no corner of the box is near the middle of a 1920 x 1080 picture.
        for corner in corners(lo, hi) {
            let at = root.transform_point3(corner);
            // A corner behind the eye (the stock) is not in the picture at all.
            if let Some([x, y]) = camera.project(at.to_array(), 1920.0 / 1080.0) {
                assert!(
                    x.abs() > 0.05 || y.abs() > 0.05,
                    "a corner at {x}, {y} of the view"
                );
            }
        }
        // A weapon declared further aside is still free; one declared over the eye is not
        // (the data is the pack's to get right, and this is what it sees).
        let over = Hold {
            hip_m: [0.0, -0.02, -0.3],
            ..Hold::default()
        };
        let root = root_frame(EYE, forward, Held::HIP, &over).unwrap();
        let inverse = root.inverse();
        assert!(hits_box(
            inverse.transform_point3(EYE),
            inverse.transform_vector3(forward).normalize(),
            lo,
            hi
        ));
    }

    #[test]
    fn aimed_the_sight_point_is_the_middle_of_the_view() {
        let camera = Camera {
            position: EYE.to_array(),
            target: (EYE + look(-140.0, 25.0)).to_array(),
            fov_y_deg: fov_deg(70.0, 1.0),
        };
        let forward = DVec3::from_array(camera.target) - EYE;
        for (hold, name) in [
            (Hold::default(), "the default sight line"),
            (
                Hold {
                    eye_relief_m: 0.14,
                    sight_m: [0.0, 0.117, -0.081],
                    ..Hold::default()
                },
                "a declared sight node and eye relief",
            ),
            (
                Hold {
                    hip_m: [0.2, -0.25, -0.1],
                    hip_deg: [10.0, -20.0, 30.0],
                    ..Hold::default()
                },
                "a turned hip pose",
            ),
        ] {
            for bob in [[0.0; 2], [0.01, -0.008]] {
                let held = Held {
                    aim: 1.0,
                    bob_m: bob,
                    ..Held::HIP
                };
                let root = root_frame(EYE, forward, held, &hold).unwrap();
                let sight = root.transform_point3(DVec3::from_array(hold.sight_m));
                // The eye relief in front of the eye, on its line, and the bob aside.
                let ahead = forward.normalize();
                let view = view_frame(EYE, forward, [0.0; 2]).unwrap();
                let want = EYE
                    + ahead * hold.eye_relief_m
                    + view.transform_vector3(DVec3::new(bob[0], bob[1], 0.0));
                assert!(
                    (sight - want).length() < 1e-9,
                    "{name}: {sight} against {want}"
                );
                // Without the bob: the middle of the picture, within a pixel.
                let root = root_frame(EYE, forward, Held::settled(true), &hold).unwrap();
                let sight = root.transform_point3(DVec3::from_array(hold.sight_m));
                let [x, y] = camera.project(sight.to_array(), 1920.0 / 1080.0).unwrap();
                assert!(
                    x.abs() * 960.0 <= 1.0 && y.abs() * 540.0 <= 1.0,
                    "{name}: the sight at {x}, {y} of the view"
                );
                // The weapon's forward is the look's.
                let (yaw, pitch) = pointing(root);
                let (look_yaw, look_pitch) = {
                    let ahead = forward.normalize();
                    (
                        yaw_of(ahead.x, ahead.z).unwrap_or(0.0),
                        rad_to_deg(ahead.y.asin()),
                    )
                };
                assert!((pitch - look_pitch).abs() < 1e-6, "{name}: {pitch}");
                assert!(
                    (wrap_deg_signed(yaw - look_yaw)).abs() < 1e-6,
                    "{name}: {yaw}"
                );
            }
        }
    }

    #[test]
    fn the_aim_takes_its_stated_time_and_the_field_of_view_returns() {
        let mut aim = Aim::HIP;
        assert_eq!(aim.amount(), 0.0);
        aim.hold(true, 10.0);
        assert_eq!(
            aim.amount(),
            0.0,
            "nothing moves at the instant of the press"
        );
        aim.advance(10.0 + AIM_TIME_S / 2.0);
        assert!((aim.amount() - 0.5).abs() < 1e-9, "{}", aim.amount());
        assert!((fov_deg(70.0, aim.amount()) - 70.0 * (1.0 - 0.12 * 0.5)).abs() < 1e-9);
        aim.advance(10.0 + AIM_TIME_S);
        assert_eq!(aim.amount(), 1.0);
        assert!((fov_deg(70.0, 1.0) - 70.0 * AIM_FOV_SHARE).abs() < 1e-9);
        aim.advance(20.0);
        assert_eq!(aim.amount(), 1.0, "it stays aimed while held");
        // Let go half way through a new press: the rest of the way takes half the time.
        aim.hold(false, 30.0);
        aim.hold(true, 30.0 + AIM_TIME_S * 0.5);
        assert!((aim.amount() - 0.5).abs() < 1e-9, "{}", aim.amount());
        aim.advance(30.0 + AIM_TIME_S * 0.5 + AIM_TIME_S * 0.5 + 1e-9);
        assert_eq!(aim.amount(), 1.0);
        // Released: back to the hip, and the field of view with it.
        aim.hold(false, 60.0);
        assert!((fov_deg(70.0, aim.amount()) - 70.0 * AIM_FOV_SHARE).abs() < 1e-9);
        aim.advance(60.0 + AIM_TIME_S);
        assert_eq!(aim.amount(), 0.0);
        assert_eq!(fov_deg(70.0, aim.amount()), 70.0);
        assert_eq!(Aim::settled(true).amount(), 1.0);
        assert_eq!(Aim::settled(false).amount(), 0.0);
        assert_eq!(Held::settled(true).aim, 1.0);
    }

    #[test]
    fn the_focus_eases_over_its_time_and_narrows_the_view_by_what_is_carried() {
        // What a sight declares when it declares nothing (the hip, iron sights), and a red
        // dot the game decides should not zoom.
        let plain = Focus::default();
        let dot = Focus {
            zoom: 1.0,
            steady: FOCUS_STEADY_MAX,
        };
        assert_eq!(plain.zoom, FOCUS_ZOOM_DEFAULT);
        assert_eq!(plain.steady, 1.0);
        const BASE: f64 = 70.0;
        // Nothing is focused: the view is what the aim makes of it.
        let mut focus = Focusing::NONE;
        assert_eq!(focus.amount(), 0.0);
        assert_eq!(
            fov_focused_deg(BASE, 0.0, focus.amount(), plain, plain),
            BASE
        );
        assert_eq!(
            fov_focused_deg(BASE, 1.0, focus.amount(), plain, plain),
            fov_deg(BASE, 1.0)
        );
        // The aim button is held past a click: nothing moves at that instant, half the way
        // at half the ease, the whole at its end.
        focus.hold(true, 10.0);
        assert_eq!(focus.amount(), 0.0);
        focus.advance(10.0 + FOCUS_EASE_S / 2.0);
        assert!((focus.amount() - 0.5).abs() < 1e-9, "{}", focus.amount());
        let half_hip = fov_focused_deg(BASE, 0.0, focus.amount(), plain, plain);
        assert!(
            (half_hip - BASE * (1.0 - (1.0 - FOCUS_ZOOM_DEFAULT) * 0.5)).abs() < 1e-9,
            "{half_hip}"
        );
        focus.advance(10.0 + FOCUS_EASE_S);
        assert_eq!(focus.amount(), 1.0);
        focus.advance(50.0);
        assert_eq!(focus.amount(), 1.0, "held on, it stays");
        // From the hip: the plain view, narrowed to the default share.
        let hip = fov_focused_deg(BASE, 0.0, 1.0, plain, plain);
        assert!((hip - BASE * FOCUS_ZOOM_DEFAULT).abs() < 1e-9, "{hip}");
        // Aiming with iron sights (the default): the aim's share and the focus's: 70 x 0.88 x
        // 0.67, 41.272 degrees.
        let iron = fov_focused_deg(BASE, 1.0, 1.0, plain, plain);
        assert!(
            (iron - BASE * AIM_FOV_SHARE * FOCUS_ZOOM_DEFAULT).abs() < 1e-9,
            "{iron}"
        );
        assert!((iron - 41.272).abs() < 1e-9, "{iron}");
        // A sight with `focus_zoom` 1.0: the aim's share alone, however long it is held.
        let reddot = fov_focused_deg(BASE, 1.0, 1.0, plain, dot);
        assert!((reddot - BASE * AIM_FOV_SHARE).abs() < 1e-9, "{reddot}");
        assert_eq!(dot.zoom, FOCUS_ZOOM_MAX);
        // On the way to the sights the factor is met along the aim's way: a weapon zooming to
        // 0.5 at the hip and a sight that zooms not, half way: 70 x 0.94 x 0.75.
        let zoomed = Focus {
            zoom: 0.5,
            steady: FOCUS_STEADY_MAX,
        };
        let half_way = fov_focused_deg(BASE, 0.5, 1.0, zoomed, dot);
        assert!(
            (half_way - BASE * (1.0 - (1.0 - AIM_FOV_SHARE) * 0.5) * 0.75).abs() < 1e-9,
            "{half_way}"
        );
        // Released: back over the same time, from wherever it is.
        focus.hold(false, 60.0);
        assert!((fov_focused_deg(BASE, 0.0, focus.amount(), plain, plain) - hip).abs() < 1e-9);
        focus.advance(60.0 + FOCUS_EASE_S / 2.0);
        assert!((focus.amount() - 0.5).abs() < 1e-9, "{}", focus.amount());
        focus.advance(60.0 + FOCUS_EASE_S);
        assert_eq!(focus.amount(), 0.0);
        assert_eq!(fov_focused_deg(BASE, 0.0, 0.0, plain, plain), BASE);
        // Interrupted, the rest of the way takes that in proportion.
        focus.hold(true, 70.0);
        focus.advance(70.0 + FOCUS_EASE_S * 0.5);
        assert!((focus.amount() - 0.5).abs() < 1e-9);
        focus.hold(false, 70.0 + FOCUS_EASE_S * 0.5);
        focus.advance(70.0 + FOCUS_EASE_S + 1e-9);
        assert_eq!(focus.amount(), 0.0, "half the way back in half the time");
        // Numbers that are not finite, and a factor out of range, narrow nothing more.
        assert_eq!(fov_focused_deg(BASE, 0.0, f64::NAN, plain, plain), BASE);
        assert_eq!(fov_focused_deg(BASE, f64::NAN, 1.0, plain, plain), BASE);
        assert!(fov_focused_deg(f64::NAN, 0.0, 1.0, plain, plain).is_nan());
        let broken = Focus {
            zoom: 0.1,
            steady: FOCUS_STEADY_MAX,
        };
        assert!(!broken.is_valid());
        assert_eq!(fov_focused_deg(BASE, 0.0, 1.0, broken, plain), BASE);
        assert_eq!(
            fov_focused_deg(BASE, 1.0, 1.0, plain, broken),
            fov_deg(BASE, 1.0)
        );
        assert_eq!(
            fov_focused_deg(BASE, 7.0, 7.0, plain, plain),
            BASE * AIM_FOV_SHARE * FOCUS_ZOOM_DEFAULT,
            "beyond the whole is no further"
        );
    }

    #[test]
    fn a_focus_steadies_the_sway_by_what_is_declared() {
        // The lag of a fast turn, as the sway test measures it: 120 degrees a second to the
        // left and 40 up, for a fifth of a second.
        let mut sway = Sway::STILL;
        let mut t = 0.0;
        let mut lag = [0.0; 2];
        for _ in 0..12 {
            t += 1.0 / 60.0;
            lag = sway.lag_deg(120.0 * t, 40.0 * t, t);
        }
        let [pitch, yaw] = lag;
        assert!(yaw < -3.0 && pitch < -1.0, "{lag:?}");
        // `focus_steady` 0.5 halves the lag while focusing; nothing declared changes nothing.
        let half = Focus {
            zoom: FOCUS_ZOOM_DEFAULT,
            steady: 0.5,
        };
        let plain = Focus::default();
        let steadied_lag = steadied(lag, 0.0, 1.0, half, plain);
        assert!(
            (steadied_lag[0] - pitch * 0.5).abs() < 1e-9
                && (steadied_lag[1] - yaw * 0.5).abs() < 1e-9,
            "{lag:?} -> {steadied_lag:?}"
        );
        assert_eq!(
            steadied(lag, 0.0, 1.0, plain, plain),
            lag,
            "the default: no change"
        );
        assert_eq!(
            steadied(lag, 0.0, 0.0, half, plain),
            lag,
            "not focusing: the sway's own"
        );
        // Half focused: a quarter off.
        let quarter = steadied(lag, 0.0, 0.5, half, plain);
        assert!((quarter[1] - yaw * 0.75).abs() < 1e-9, "{quarter:?}");
        // A sight's steadiness is the sight's own, met along the aim's way: a sight that
        // steadies all leaves no lag at all on the sights.
        let still = Focus {
            zoom: 0.5,
            steady: 0.0,
        };
        assert_eq!(steadied(lag, 1.0, 1.0, half, still), [0.0, 0.0]);
        let midway = steadied(lag, 0.5, 1.0, half, still);
        assert!((midway[1] - yaw * 0.25).abs() < 1e-9, "{midway:?}");
        assert_eq!(steadied(lag, 1.0, 0.0, half, still), lag);
        // Numbers that are not finite, or out of range, change nothing.
        assert_eq!(steadied(lag, 0.0, f64::NAN, half, plain), lag);
        assert_eq!(
            steadied(
                lag,
                0.0,
                1.0,
                Focus {
                    steady: 2.0,
                    ..plain
                },
                plain
            ),
            lag
        );
    }

    #[test]
    fn a_fast_turn_hangs_the_weapon_back_and_it_settles() {
        let mut sway = Sway::STILL;
        assert_eq!(sway.lag_deg(0.0, 0.0, 0.0), [0.0, 0.0]);
        // 120 degrees a second to the left (the yaw grows) and 40 up.
        let mut t = 0.0;
        let mut lag = [0.0; 2];
        for _ in 0..12 {
            t += 1.0 / 60.0;
            lag = sway.lag_deg(120.0 * t, 40.0 * t, t);
        }
        let [pitch, yaw] = lag;
        assert!(yaw < -3.0, "hangs to the right: {lag:?}");
        assert!(yaw >= -SWAY_MAX_DEG, "no further than the cap: {lag:?}");
        assert!(pitch < -1.0, "hangs below: {lag:?}");
        assert!(pitch >= -SWAY_MAX_DEG, "no further than the cap: {lag:?}");
        // The turn stops: the lag goes.
        let (rest_yaw, rest_pitch) = (120.0 * t, 40.0 * t);
        for _ in 0..120 {
            t += 1.0 / 60.0;
            lag = sway.lag_deg(rest_yaw, rest_pitch, t);
        }
        assert_eq!(lag, [0.0, 0.0], "settled: {lag:?}");
        // A jump of the clock (a restart) swings nothing.
        sway.lag_deg(10.0, 0.0, 100.0);
        assert_eq!(sway.lag_deg(250.0, 30.0, 100.5), [0.0, 0.0]);
        sway.reset();
        assert_eq!(sway, Sway::STILL);
    }

    /// The bob over a minute of `speed_mps` at `aim`: the widest swing to the side, the
    /// highest lift, and how many steps a second (a step: the swing back through the middle
    /// to the right).
    fn bob_numbers(speed_mps: f64, aim: f64) -> (f64, f64, f64) {
        let (mut swing, mut lift, mut steps) = (0.0_f64, 0.0_f64, 0_u32);
        let (dt, span) = (0.0005, 60.0);
        let mut last = 0.0;
        for n in 0..(span / dt) as usize {
            let [x, y] = bob_m(speed_mps, aim, n as f64 * dt);
            swing = swing.max(x.abs());
            lift = lift.max(y.abs());
            if last <= 0.0 && x > 0.0 {
                steps += 1;
            }
            last = x;
        }
        (swing, lift, f64::from(steps) / span)
    }

    /// Within a fiftieth.
    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 0.02 * b.abs().max(1e-9)
    }

    /// Nothing at rest, and for numbers that are not finite. Walking at 1.6 m/s: a swing of
    /// 9.6 mm, a lift of 12 mm and 2.13 steps a second (a stride of 0.75 m). Running at 5 m/s
    /// (the default character's run, three times its walk) is a fast walk with a firmer
    /// stride, not a double swing: a quarter more bob (12 and 15 mm) at 1.4 times the
    /// cadence (3 steps a second), and no more however fast. A third of it while aimed.
    #[test]
    fn the_bob_is_small_less_when_aimed_and_nothing_at_rest() {
        assert_eq!(bob_m(0.0, 0.0, 1.0), [0.0; 2]);
        assert_eq!(bob_m(f64::NAN, 0.0, 1.0), [0.0; 2]);
        assert_eq!(bob_m(1.6, f64::NAN, 1.0), [0.0; 2]);
        assert_eq!(bob_m(1.6, 0.0, f64::NAN), [0.0; 2]);
        let (walk_swing, walk_lift, walk_steps) = bob_numbers(WALK_SPEED_MPS, 0.0);
        assert!(
            near(walk_swing, 0.8 * BOB_M) && near(walk_lift, BOB_M),
            "walking: {walk_swing} {walk_lift}"
        );
        assert!(
            near(walk_steps, WALK_SPEED_MPS / BOB_STRIDE_M),
            "the walk's cadence: {walk_steps}"
        );
        let (run_swing, run_lift, run_steps) = bob_numbers(5.0, 0.0);
        assert!(
            near(run_swing, 0.8 * BOB_M * BOB_RUN_SHARE) && near(run_lift, BOB_M * BOB_RUN_SHARE),
            "running: {run_swing} {run_lift}"
        );
        assert!(
            near(run_steps / walk_steps, 1.4),
            "a runner's cadence: {} times the walk's",
            run_steps / walk_steps
        );
        // No more however fast.
        let (faster_swing, faster_lift, _) = bob_numbers(9.0, 0.0);
        assert!(
            near(faster_swing, run_swing) && near(faster_lift, run_lift),
            "past the cap: {faster_swing} {faster_lift}"
        );
        // The same cadence aimed, the stated share of the bob.
        let (aimed_swing, aimed_lift, aimed_steps) = bob_numbers(5.0, 1.0);
        assert!(
            near(aimed_swing, run_swing * BOB_AIM_SHARE)
                && near(aimed_lift, run_lift * BOB_AIM_SHARE)
                && near(aimed_steps, run_steps),
            "aimed: {aimed_swing} {aimed_lift} {aimed_steps}"
        );
        let hip = bob_m(1.6, 0.0, 0.3);
        let held = Held::at(0.0, [0.0; 2], 1.6, 0.3);
        assert_eq!(held.bob_m, hip);
    }

    #[test]
    fn numbers_that_are_not_finite_place_nothing() {
        let hold = Hold::default();
        assert!(root_frame(DVec3::NAN, look(0.0, 0.0), Held::HIP, &hold).is_none());
        assert!(root_frame(EYE, DVec3::ZERO, Held::HIP, &hold).is_none());
        assert!(
            root_frame(
                EYE,
                look(0.0, 0.0),
                Held {
                    aim: f64::NAN,
                    ..Held::HIP
                },
                &hold
            )
            .is_none()
        );
        assert_eq!(fov_deg(70.0, f64::NAN), 70.0);
    }

    fn hits_box(origin: DVec3, dir: DVec3, lo: DVec3, hi: DVec3) -> bool {
        let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
        for a in 0..3 {
            let (o, d, l, h) = (origin[a], dir[a], lo[a], hi[a]);
            if d.abs() < 1e-12 {
                if o < l || o > h {
                    return false;
                }
            } else {
                let (t1, t2) = ((l - o) / d, (h - o) / d);
                near = near.max(t1.min(t2));
                far = far.min(t1.max(t2));
            }
        }
        far >= near && far >= 0.0
    }

    fn corners(lo: DVec3, hi: DVec3) -> Vec<DVec3> {
        (0..8)
            .map(|k| {
                DVec3::new(
                    if k & 1 == 0 { lo.x } else { hi.x },
                    if k & 2 == 0 { lo.y } else { hi.y },
                    if k & 4 == 0 { lo.z } else { hi.z },
                )
            })
            .collect()
    }

    /// The aimed view with the sway of `lag_deg` shared as the window does it: the eye turned
    /// by what it follows, the weapon by the rest; the angle between the sight's axis and the
    /// view's axis, `[pitch, yaw]` degrees (what the collimated dot is off the view's centre,
    /// the eye staying where the weapon's sight is), and the camera's own turn.
    fn drift(lag_deg: [f64; 2], follow: f64) -> ([f64; 2], [f64; 2]) {
        let level = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        let (eye_turn, rest) = eye_follow(lag_deg, 1.0, follow);
        let camera = look(eye_turn[1], eye_turn[0]);
        let held = Held {
            lag_deg: rest,
            ..Held::settled(true)
        };
        let root = root_frame(EYE, camera, held, &level).unwrap();
        let (yaw, pitch) = pointing(root);
        // The sight's axis from the world's own look (0, 0): the full sway.
        assert!(
            (wrap_deg_signed(yaw) - lag_deg[1]).abs() < 1e-9 && (pitch - lag_deg[0]).abs() < 1e-9,
            "the sight's axis turns by the whole sway: ({yaw}, {pitch}) against {lag_deg:?}"
        );
        (
            [pitch - eye_turn[0], wrap_deg_signed(yaw - eye_turn[1])],
            eye_turn,
        )
    }

    #[test]
    fn aimed_the_eye_follows_a_share_of_the_sway_and_the_dot_drifts_by_the_rest() {
        for follow in [0.0, 0.25, AIM_EYE_FOLLOW, 1.0] {
            let (off, eye) = drift([-2.0, 3.0], follow);
            assert!((eye[1] - follow * 3.0).abs() < 1e-9, "{eye:?}");
            assert!((eye[0] - follow * -2.0).abs() < 1e-9, "{eye:?}");
            assert!((off[1] - (1.0 - follow) * 3.0).abs() < 1e-9, "{off:?}");
            assert!((off[0] - (1.0 - follow) * -2.0).abs() < 1e-9, "{off:?}");
        }
        // The eye follows no more than the sway there is, and the dot rests where it is.
        let (off, eye) = drift([0.0; 2], AIM_EYE_FOLLOW);
        assert_eq!((off, eye), ([0.0; 2], [0.0; 2]));
        // At the hip nothing of it: the eye stays on the look, the weapon has the whole sway.
        assert_eq!(
            eye_follow([-2.0, 3.0], 0.0, AIM_EYE_FOLLOW),
            ([0.0; 2], [-2.0, 3.0])
        );
        // Half way to the sights, half the share; numbers that are not any leave all of it.
        let (eye, rest) = eye_follow([0.0, 4.0], 0.5, 0.6);
        assert!((eye[1] - 1.2).abs() < 1e-9 && (rest[1] - 2.8).abs() < 1e-9);
        assert_eq!(
            eye_follow([0.0, 4.0], f64::NAN, 0.6),
            ([0.0; 2], [0.0, 4.0])
        );
        assert_eq!(
            eye_follow([0.0, 4.0], 1.0, f64::NAN),
            ([0.0; 2], [0.0, 4.0])
        );
        assert_eq!(eye_follow([0.0, 4.0], 1.0, 7.0).0, [0.0, 4.0]);
    }

    #[test]
    fn the_breath_scales_the_drift_of_the_dot() {
        let lag = [-1.0, 2.5];
        let (plain, _) = drift(lag, AIM_EYE_FOLLOW);
        for share in [0.4, 1.6] {
            let (scaled, _) = drift([lag[0] * share, lag[1] * share], AIM_EYE_FOLLOW);
            assert!(
                (scaled[1] - share * plain[1]).abs() < 1e-9
                    && (scaled[0] - share * plain[0]).abs() < 1e-9,
                "{share}: {scaled:?} against {plain:?}"
            );
        }
    }

    /// A 4x lens and what a true field of view comes to, over the default base field.
    fn four_times() -> Lens {
        Lens {
            magnification: 4.0,
            ..Lens::PLAIN
        }
    }

    /// What decides that the picture through a lens is the lens's alone (2026-12-08): its
    /// magnification over the aimed view, by what it declares. A lens that declares nothing,
    /// a red dot at 1x, and a true field as wide as the aimed view or wider magnify nothing;
    /// a magnification above 1 and a true field narrower than the aimed view do, whatever else
    /// the lens declares (a reticle image and an eyepiece make a telescope, not a magnified
    /// one). A base field that is not a number magnifies nothing.
    #[test]
    fn a_lens_magnifies_when_its_magnification_over_the_aimed_view_is_above_one() {
        const BASE: f64 = 70.0;
        assert!(lens_magnifies(Some(&four_times()), BASE));
        assert!(!lens_magnifies(Some(&Lens::PLAIN), BASE));
        assert!(!lens_magnifies(None, BASE));
        // A 1x telescope (a reticle image and an eyepiece, no magnification): not magnified.
        let telescope = Lens {
            reticle_image: Some("ui/reticles/crosshair.png".into()),
            eyepiece_diameter_m: Some(0.04),
            ..Lens::PLAIN
        };
        assert!(telescope.is_telescopic());
        assert!(!lens_magnifies(Some(&telescope), BASE));
        // A magnified lens that declares neither: magnified all the same.
        assert!(!four_times().is_telescopic());
        let scoped = Lens {
            reticle_image: Some("ui/reticles/crosshair.png".into()),
            eyepiece_diameter_m: Some(0.04),
            ..four_times()
        };
        assert!(lens_magnifies(Some(&scoped), BASE));
        // A true field narrower than the aimed view (61.6 degrees over the base 70): a hair
        // narrower magnifies, a hair wider does not.
        for field in [13.0, 30.0, 61.5] {
            let true_field = Lens {
                field_of_view_deg: Some(field),
                ..Lens::PLAIN
            };
            assert!(
                lens_magnifies(Some(&true_field), BASE),
                "{field} degrees is magnified"
            );
        }
        for field in [61.7, 62.0, 120.0] {
            let true_field = Lens {
                field_of_view_deg: Some(field),
                ..Lens::PLAIN
            };
            assert!(
                !lens_magnifies(Some(&true_field), BASE),
                "{field} degrees magnifies nothing"
            );
        }
        // Declared magnification of exactly 1, and numbers that are not finite.
        let one = Lens {
            magnification: 1.0,
            ..Lens::PLAIN
        };
        assert!(!lens_magnifies(Some(&one), BASE));
        let broken = Lens {
            magnification: f64::NAN,
            ..Lens::PLAIN
        };
        assert!(!lens_magnifies(Some(&broken), BASE));
        assert!(!lens_magnifies(Some(&four_times()), f64::NAN));
    }

    #[test]
    fn a_lens_magnifies_the_aimed_view_through_the_tangent_and_the_focus_still_narrows_it() {
        const BASE: f64 = 70.0;
        let plain = Focus::default();
        let four = four_times();
        assert_eq!(lens_magnification(Some(&four), BASE), Some(4.0));
        assert_eq!(lens_magnification(Some(&Lens::PLAIN), BASE), None);
        assert_eq!(lens_magnification(None, BASE), None);
        let tangent = |field: f64| deg_to_rad(field / 2.0).tan();
        let aimed_plain = fov_deg(BASE, 1.0);
        // On the sights, nothing focused: the tangent of half the aimed field over four, so
        // an object spans four times the pixels of the same aimed view at 1x.
        let aimed = fov_lens_deg(BASE, 1.0, 0.0, plain, plain, Some(&four));
        assert!(
            (tangent(aimed) - tangent(aimed_plain) / 4.0).abs() < 1e-12,
            "{aimed}"
        );
        let pixels = |field: f64, object_deg: f64| tangent(object_deg) / tangent(field);
        let at_one = pixels(fov_focused_deg(BASE, 1.0, 0.0, plain, plain), 0.5);
        let at_four = pixels(aimed, 0.5);
        assert!(
            (at_four / at_one - 4.0).abs() < 1e-9,
            "{}",
            at_four / at_one
        );
        // Focused on the sights: the lens first, then the focus's share of the field that is
        // left, as the focus narrows the plain view (a share of the field, not of its
        // tangent): 11.36 degrees.
        let both = fov_lens_deg(BASE, 1.0, 1.0, plain, plain, Some(&four));
        assert!(
            (both - aimed * FOCUS_ZOOM_DEFAULT).abs() < 1e-12,
            "{both} against {aimed}"
        );
        assert!((both - 11.36).abs() < 0.01, "{both}");
        // At the hip the lens does nothing, focused or not.
        assert!((fov_lens_deg(BASE, 0.0, 0.0, plain, plain, Some(&four)) - BASE).abs() < 1e-12);
        assert!(
            (fov_lens_deg(BASE, 0.0, 1.0, plain, plain, Some(&four))
                - fov_focused_deg(BASE, 0.0, 1.0, plain, plain))
            .abs()
                < 1e-12
        );
        // Half way to the sights the magnification is met along the way: 1 + 3 x 0.5.
        let half = fov_lens_deg(BASE, 0.5, 0.0, plain, plain, Some(&four));
        assert!(
            (tangent(half) - tangent(fov_deg(BASE, 0.5)) / 2.5).abs() < 1e-12,
            "{half}"
        );
        // A lens that magnifies nothing, or no lens: the focused field, exactly.
        for lens in [Some(&Lens::PLAIN), None] {
            assert_eq!(
                fov_lens_deg(BASE, 1.0, 1.0, plain, plain, lens),
                fov_focused_deg(BASE, 1.0, 1.0, plain, plain)
            );
        }
        // A lens that declares its true field shows exactly that on the sights, and its
        // magnification is what that field comes to against the aimed one.
        let true_field = Lens {
            field_of_view_deg: Some(13.0),
            ..Lens::PLAIN
        };
        assert!((lens_field_of_view_deg(Some(&true_field), BASE) - 13.0).abs() < 1e-9);
        let m = lens_magnification(Some(&true_field), BASE).unwrap();
        assert!(
            (tangent(aimed_plain) / m - tangent(13.0)).abs() < 1e-12,
            "{m}"
        );
        assert_eq!(lens_magnification(Some(&four), BASE), Some(4.0));
        assert!(
            (fov_lens_deg(BASE, 1.0, 0.0, plain, plain, Some(&true_field)) - 13.0).abs() < 1e-9
        );
        assert!((lens_field_of_view_deg(Some(&four), BASE) - aimed).abs() < 1e-12);
        // A true field as wide as the aimed view, or wider, magnifies nothing.
        let wide = Lens {
            field_of_view_deg: Some(aimed_plain),
            ..Lens::PLAIN
        };
        assert_eq!(lens_magnification(Some(&wide), BASE), None);
        // Numbers that are not finite: the plain view's own answer (never a field that is
        // not a number).
        assert_eq!(
            fov_lens_deg(BASE, f64::NAN, 0.0, plain, plain, Some(&four)),
            BASE
        );
        assert_eq!(
            lens_field_of_view_deg(
                Some(&Lens {
                    magnification: f64::NAN,
                    ..Lens::PLAIN
                }),
                BASE
            ),
            fov_deg(BASE, 1.0)
        );
        assert_eq!(
            lens_magnification(
                Some(&Lens {
                    magnification: f64::NAN,
                    ..Lens::PLAIN
                }),
                BASE
            ),
            None
        );
        assert_eq!(lens_magnification(Some(&four), f64::NAN), None);
    }

    #[test]
    fn a_mount_s_zoom_magnifies_the_field_through_the_tangent_met_along_the_aim_s_way() {
        const BASE: f64 = 70.0;
        let plain = Focus::default();
        let tangent = |field: f64| deg_to_rad(field / 2.0).tan();
        let aimed = fov_deg(BASE, 1.0);
        // On the sights through a 4x mount: a quarter of the tangent of half the aimed field,
        // 16.95 degrees (16.9528), where a quarter of the degrees would be 15.4.
        let four = fov_zoomed_deg(aimed, 1.0, 4.0);
        assert!(
            (tangent(four) - tangent(aimed) / 4.0).abs() < 1e-12,
            "{four}"
        );
        assert!((four - 16.9528).abs() < 1e-3, "{four}");
        assert!(four > aimed / 4.0, "four times the pixels, not more");
        // At the hip nothing; half way to the sights met along the way: 1 + 3 x 0.5.
        assert_eq!(fov_zoomed_deg(aimed, 0.0, 4.0), aimed);
        let half = fov_zoomed_deg(aimed, 0.5, 4.0);
        assert!(
            (tangent(half) - tangent(aimed) / 2.5).abs() < 1e-12,
            "{half}"
        );
        // Over a lens: 4x and then 2x is 8x, the tangent of half the aimed field over eight.
        let lens = fov_lens_deg(BASE, 1.0, 0.0, plain, plain, Some(&four_times()));
        let both = fov_zoomed_deg(lens, 1.0, 2.0);
        assert!(
            (tangent(both) - tangent(aimed) / 8.0).abs() < 1e-12,
            "{both}"
        );
        // Never narrower than the narrowest field a camera has: 50x of the aimed view would
        // be 1.37 degrees; 8x is 8.52, above it.
        assert_eq!(fov_zoomed_deg(aimed, 1.0, 50.0), FOV_MIN_DEG);
        assert!((fov_zoomed_deg(aimed, 1.0, 8.0) - 8.5230).abs() < 1e-3);
        // No zoom, a zoom of one or less, or numbers that are not finite: the field as it
        // stands, to the bit.
        for (aim, zoom) in [
            (1.0, 1.0),
            (1.0, 0.5),
            (1.0, f64::NAN),
            (1.0, f64::INFINITY),
            (f64::NAN, 4.0),
        ] {
            assert_eq!(fov_zoomed_deg(aimed, aim, zoom), aimed, "{aim} {zoom}");
        }
        for field in [0.0, 180.0, -5.0, f64::INFINITY] {
            assert_eq!(fov_zoomed_deg(field, 1.0, 4.0), field, "{field}");
        }
        assert!(fov_zoomed_deg(f64::NAN, 1.0, 4.0).is_nan());
    }

    #[test]
    fn an_aperture_sight_held_as_a_weld_moves_the_near_plane_past_the_rear_sight() {
        let iron = Carried {
            weapon: Mount::Slot(0, Vec::new()),
            hold: Hold {
                eye_relief_m: 0.07,
                ..Hold::default()
            },
            sight_m: Hold::default().sight_m,
            muzzle_m: None,
            sight_is_lens: false,
            focus_hip: Focus::default(),
            focus_sight: Focus::default(),
            lens: None,
            lens_model: None,
        };
        // On the sights: the relief and the margin; met along the aim's way; nothing at the
        // hip.
        assert_eq!(sight_near_m(1.0, Some(&iron)), 0.07 + IRON_NEAR_MARGIN_M);
        let half = NEAR_EYE_M + (0.07 + IRON_NEAR_MARGIN_M - NEAR_EYE_M) * 0.5;
        assert!((sight_near_m(0.5, Some(&iron)) - half).abs() < 1e-12);
        assert_eq!(sight_near_m(0.0, Some(&iron)), NEAR_EYE_M);
        // Not through a lens, not at arm's length (the default relief), not without a
        // weapon, not for a number that is not finite.
        let optic = Carried {
            sight_is_lens: true,
            ..iron.clone()
        };
        assert_eq!(sight_near_m(1.0, Some(&optic)), NEAR_EYE_M);
        let long = Carried {
            hold: Hold::default(),
            ..iron.clone()
        };
        assert_eq!(sight_near_m(1.0, Some(&long)), NEAR_EYE_M);
        assert_eq!(sight_near_m(1.0, None), NEAR_EYE_M);
        assert_eq!(sight_near_m(f64::NAN, Some(&iron)), NEAR_EYE_M);
        assert_eq!(sight_near_m(2.0, Some(&iron)), 0.07 + IRON_NEAR_MARGIN_M);
    }

    #[test]
    fn the_eye_is_at_the_eyepiece_when_the_sight_point_is_on_the_view_s_axis() {
        let hold = Hold::default();
        let forward = look(-140.0, 25.0);
        let root = root_frame(EYE, forward, Held::settled(true), &hold).unwrap();
        assert!(eye_at_the_eyepiece(EYE, forward, root, hold.sight_m));
        // From the hip the sight point is aside and below the axis: the optic is looked at.
        let hip = root_frame(EYE, forward, Held::HIP, &hold).unwrap();
        assert!(!eye_at_the_eyepiece(EYE, forward, hip, hold.sight_m));
        // Looking elsewhere than along the sight line: not.
        assert!(!eye_at_the_eyepiece(EYE, -forward, root, hold.sight_m));
        // A view of no direction or numbers that are not finite: not.
        assert!(!eye_at_the_eyepiece(EYE, DVec3::ZERO, root, hold.sight_m));
        assert!(!eye_at_the_eyepiece(EYE, forward, DMat4::NAN, hold.sight_m));
        assert!(!eye_at_the_eyepiece(
            DVec3::splat(f64::NAN),
            forward,
            root,
            hold.sight_m
        ));
    }

    /// A reload under way tilts the first person's weapon as the third person's is tilted,
    /// and brings it in towards the body, by the tilt's share: nothing of it at the start and
    /// the end, the whole of it at the tilt's height; a reload of a phase that is not a
    /// number places nothing, as any number that is not finite does.
    #[test]
    fn a_reload_tilts_the_held_weapon_by_its_phase() {
        let hold = Hold {
            eye_relief_m: 0.2,
            ..Hold::default()
        };
        let eye = DVec3::new(0.0, 1.65, 0.0);
        let forward = DVec3::NEG_Z;
        let frame = |held: Held| root_frame(eye, forward, held, &hold).expect("finite");
        let level = frame(Held::HIP);
        let bore = |f: DMat4| f.transform_vector3(DVec3::NEG_Z).normalize();
        let at = |f: DMat4| f.w_axis.truncate();
        for done in [0.0, 1.0] {
            let reloaded = frame(Held::HIP.reloading(Some(done)));
            assert!(
                (at(reloaded) - at(level)).abs().max_element() < 1e-9,
                "{done}"
            );
            assert!((bore(reloaded) - bore(level)).length() < 1e-9, "{done}");
        }
        let tilted = frame(Held::HIP.reloading(Some(0.5)));
        let angle = bore(tilted)
            .dot(bore(level))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        assert!(
            (15.0..35.0).contains(&angle),
            "the bore is off by {angle} degrees"
        );
        // Left, a little down and back, the pull's way.
        let moved = tilted.w_axis.truncate() - level.w_axis.truncate();
        assert!(moved.x < 0.0 && moved.y < 0.0 && moved.z > 0.0, "{moved}");
        assert!(root_frame(eye, forward, Held::HIP.reloading(Some(f64::NAN)), &hold).is_none());
    }

    use gamecraft_world::held::HeldModels;
    use gamecraft_world::{Component, EntityId, Launcher, WeaponSlot, Weapons};
    use std::collections::BTreeMap;

    /// The assets of the scope tests: the soldier's body, a rifle and the optic on its rail.
    const BODY: &str = "models/soldier.glb";
    const RIFLE: &str = "models/rifle.glb";
    const SCOPE: &str = "models/scope.glb";
    /// Where the optic's lens is in its own axes: 34 mm over its clamp.
    const LENS_M: [f64; 3] = [0.0, 0.034, -0.039];

    /// A socket at `position`, turned a quarter about the up axis (so that no frame here is
    /// the identity, and the chain is composed), under no joint.
    fn quarter_turn(position: [f64; 3]) -> gamecraft_world::Socket {
        gamecraft_world::Socket {
            position,
            rotation: DQuat::from_rotation_y(deg_to_rad(90.0)).to_array(),
            joint: None,
            local: Default::default(),
            hides: Vec::new(),
            covers: Vec::new(),
        }
    }

    /// What the host measured for the first person: the rifle is held at the default relief;
    /// the optic on its rail has its lens at [`LENS_M`], a focus of its own and a 4x telescope
    /// with an eyepiece 40 mm across, `relief` its eye relief when it declares one.
    fn measured(relief: Option<f64>) -> HeldModels {
        HeldModels::from([
            (
                RIFLE.into(),
                HeldModel {
                    hold: Some(Hold::default()),
                    lens_m: None,
                    lens_focus: None,
                    lens: None,
                    ..HeldModel::default()
                },
            ),
            (
                SCOPE.into(),
                HeldModel {
                    hold: None,
                    lens_m: Some(LENS_M),
                    lens_focus: Some(Focus {
                        zoom: 1.0,
                        steady: 0.25,
                    }),
                    lens: Some(Lens {
                        magnification: 4.0,
                        eyepiece_diameter_m: Some(0.04),
                        eye_relief_m: relief,
                        ..Lens::PLAIN
                    }),
                    ..HeldModel::default()
                },
            ),
        ])
    }

    /// A soldier at the origin with `model` and `more` beside its `character`, the sockets of
    /// the models measured: its hand a metre up, the rifle's `rail_top` 10 cm over the rifle's
    /// origin, each turned a quarter; `held` is what the host measured of the models.
    fn soldier(
        model: gamecraft_world::Model,
        more: Vec<Component>,
        held: HeldModels,
    ) -> (World, EntityId) {
        use gamecraft_world::EntityDraft;
        let mut world = World::new("scoped", 1);
        let rail = quarter_turn([0.0, 0.1, 0.0]);
        world.set_model_sockets(BTreeMap::from([
            (
                BODY.into(),
                BTreeMap::from([("hand_r".into(), quarter_turn([0.0, 1.0, 0.0]))]),
            ),
            (
                RIFLE.into(),
                BTreeMap::from([("rail_top".into(), rail.clone())]),
            ),
        ]));
        world.set_model_holds(held);
        let mut components = vec![
            Component::Character(Default::default()),
            Component::Model(model),
        ];
        components.extend(more);
        let id = world
            .add_entity(EntityDraft {
                name: "Soldier".into(),
                components,
                ..EntityDraft::default()
            })
            .unwrap();
        (world, id)
    }

    /// The rifle with the optic on its rail, in the slot `name` of a `weapons` component.
    fn slot_with_scope(name: &str) -> Component {
        Component::Weapons(Weapons {
            slots: vec![WeaponSlot {
                name: name.into(),
                launcher: Launcher::default(),
                model: Some(RIFLE.into()),
                held_socket: Some("hand_r".into()),
                stowed_socket: Some("back".into()),
                attachments: vec![Attachment::new("rail_top", SCOPE)],
                switch_s: WeaponSlot::DEFAULT_SWITCH_S,
            }],
            active: 0,
        })
    }

    /// Where the sight of the optic comes to, in the rifle's own axes: the rail's frame (its
    /// turn and its 10 cm) around the lens.
    fn sight_through_the_rail() -> [f64; 3] {
        socket_frame(&quarter_turn([0.0, 0.1, 0.0]))
            .transform_point3(DVec3::from_array(LENS_M))
            .to_array()
    }

    /// A telescopic optic mounted on a slot's model is looked through as it is on a character's
    /// own mounts (`docs/design/held-weapon.md`, *Magnification*): the sight is its lens, the
    /// view magnifies by what it declares, the eye relief is the optic's when it declares one
    /// and the weapon's when it does not, and the model left out of the first person is the
    /// optic, below the slot ([`Mount::below`]). A slot's model that is itself a lens gives
    /// its eye relief, as on a slot before mounts were drawn.
    #[test]
    fn a_scope_on_a_slot_s_model_is_looked_through_as_on_the_character_s_own_mounts() {
        use gamecraft_world::Model;
        use gamecraft_world::held::{DEFAULT_EYE_RELIEF_M, DEFAULT_SIGHT_M};
        let optic_focus = Focus {
            zoom: 1.0,
            steady: 0.25,
        };
        for relief in [Some(0.09), None] {
            // The rifle a slot's model, the optic through the slot's `attachments`; and the
            // same rifle mounted on a plain `launcher` character's own model.
            let (slot_world, slot) = soldier(
                Model::of(BODY),
                vec![slot_with_scope("rifle")],
                measured(relief),
            );
            let (mounted_world, mounted) = soldier(
                Model {
                    attachments: vec![Attachment {
                        attachments: vec![Attachment::new("rail_top", SCOPE)],
                        ..Attachment::new("hand_r", RIFLE)
                    }],
                    ..Model::of(BODY)
                },
                vec![Component::Launcher(Launcher::default())],
                measured(relief),
            );
            let through_slot = carried_in(&slot_world, slot_world.entity(slot).unwrap(), Some(0))
                .expect("the slot's rifle is carried");
            let through_mount = carried(&mounted_world, mounted_world.entity(mounted).unwrap())
                .expect("the mounted rifle is carried");
            assert!(
                through_slot.sight_is_lens && through_mount.sight_is_lens,
                "{relief:?}"
            );
            let lens = measured(relief)[SCOPE].lens.clone();
            assert_eq!(
                through_slot.lens, lens,
                "the slot looks through the telescope"
            );
            assert_eq!(through_mount.lens, lens);
            assert_eq!(through_slot.sight_m, sight_through_the_rail());
            // The mount's is the hand's frame undone around the rail's: equal up to round-off.
            let apart = through_slot
                .sight_m
                .iter()
                .zip(through_mount.sight_m)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(apart < 1e-9, "{apart}");
            // 10 cm up the rail and 34 mm to the lens: the quarter turn took the lens aside.
            assert!((through_slot.sight_m[1] - 0.134).abs() < 1e-12);
            assert!((through_slot.sight_m[0] + 0.039).abs() < 1e-12);
            assert_eq!(through_slot.focus_sight, optic_focus);
            assert_eq!(through_slot.focus_hip, Focus::default());
            // The optic's own eye relief when it declares one, else the hold's.
            assert_eq!(
                through_slot.hold.eye_relief_m,
                relief.unwrap_or(DEFAULT_EYE_RELIEF_M),
                "{relief:?}"
            );
            assert_eq!(
                through_slot.hold.eye_relief_m,
                through_mount.hold.eye_relief_m
            );
            // What is left out of the first person while the eye is at the eyepiece: the
            // optic, where it is mounted in each case.
            assert_eq!(
                through_slot.weapon,
                Mount::Slot(0, Vec::new()),
                "the slot's model is the weapon"
            );
            assert_eq!(
                through_slot.lens_model,
                Some(Mount::Slot(0, vec!["rail_top".into()])),
                "the optic below the slot"
            );
            assert_eq!(through_mount.weapon, Mount::Attached(vec!["hand_r".into()]));
            assert_eq!(
                through_mount.lens_model,
                Some(Mount::Attached(vec!["hand_r".into(), "rail_top".into()]))
            );
            assert_eq!(
                Mount::Slot(1, Vec::new()).below(&["rail_top".into(), "ring".into()]),
                Mount::Slot(1, vec!["rail_top".into(), "ring".into()])
            );
            assert_eq!(
                Mount::Attached(vec!["hand_r".into()]).below(&["rail_top".into()]),
                Mount::Attached(vec!["rail_top".into()])
            );
        }
        // A slot whose model is itself a telescope (a pair of binoculars held in a slot): the
        // lens is its own, in its own axes, and its eye relief is the one to aim from.
        let own = HeldModel {
            hold: None,
            lens_m: Some(LENS_M),
            lens_focus: Some(Focus {
                zoom: 1.0,
                steady: 0.25,
            }),
            lens: Some(Lens {
                magnification: 4.0,
                eye_relief_m: Some(0.06),
                ..Lens::PLAIN
            }),
            ..HeldModel::default()
        };
        let (world, id) = soldier(
            Model::of(BODY),
            vec![Component::Weapons(Weapons {
                slots: vec![WeaponSlot {
                    name: "binoculars".into(),
                    launcher: Launcher::default(),
                    model: Some(SCOPE.into()),
                    held_socket: Some("hand_r".into()),
                    stowed_socket: None,
                    attachments: Vec::new(),
                    switch_s: WeaponSlot::DEFAULT_SWITCH_S,
                }],
                active: 0,
            })],
            HeldModels::from([(SCOPE.into(), own)]),
        );
        let carried = carried_in(&world, world.entity(id).unwrap(), Some(0)).unwrap();
        assert!(carried.sight_is_lens);
        assert_eq!(carried.sight_m, LENS_M);
        assert_eq!(carried.hold.eye_relief_m, 0.06);
        assert_eq!(carried.lens.as_ref().map(|l| l.magnification), Some(4.0));
        assert_eq!(carried.lens_model, Some(Mount::Slot(0, Vec::new())));
        assert_eq!(
            carried.focus_sight,
            Focus {
                zoom: 1.0,
                steady: 0.25
            }
        );
        assert_eq!(carried.focus_hip, Focus::default());
        // A slot without a model and nothing mounted at the hand carries nothing; the default
        // sight line is a lens in no case.
        let (world, id) = soldier(
            Model::of(BODY),
            vec![Component::Weapons(Weapons {
                slots: vec![WeaponSlot {
                    name: "rifle".into(),
                    launcher: Launcher::default(),
                    model: Some(RIFLE.into()),
                    held_socket: Some("hand_r".into()),
                    stowed_socket: None,
                    attachments: Vec::new(),
                    switch_s: WeaponSlot::DEFAULT_SWITCH_S,
                }],
                active: 0,
            })],
            measured(None),
        );
        let plain = carried_in(&world, world.entity(id).unwrap(), Some(0)).unwrap();
        assert!(!plain.sight_is_lens && plain.lens.is_none() && plain.lens_model.is_none());
        assert_eq!(plain.sight_m, DEFAULT_SIGHT_M);
        assert_eq!(plain.focus_sight, Focus::default());
    }

    #[test]
    fn a_turn_s_share_is_one_over_the_magnification_and_never_a_bad_number() {
        let aimed = fov_deg(70.0, 1.0);
        for zoom in [1.5, 4.0, 10.0] {
            let share = turn_share(fov_zoomed_deg(aimed, 1.0, zoom), aimed);
            assert!((share * zoom - 1.0).abs() < 1e-6, "{zoom}: {share}");
        }
        assert_eq!(turn_share(aimed, aimed), 1.0);
        for bad in [0.0, -5.0, 180.0, f64::NAN, f64::INFINITY] {
            assert_eq!(turn_share(bad, 70.0), 1.0);
            assert_eq!(turn_share(70.0, bad), 1.0);
        }
    }
}
