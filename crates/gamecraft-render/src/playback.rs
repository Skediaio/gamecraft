//! What plays on the renderer's models between frames, as plain data on the clock the
//! pictures are drawn with: clips started by an event (a shot, a reload, a trigger pulled on
//! an empty magazine), the recoil that follows a shot, and muzzle flashes. The host hands the
//! moments over ([`crate::WorldRenderer::shot`]); nothing here reads a clock, so a film made
//! of pictures at given times and a live frame at the same time show the same thing. All of it
//! is forgotten with the world it belonged to.
//!
//! The same rules as VisionCraft's playback (`visioncraft-core`, MIT): a play and a flash
//! start at a time given in `f64` seconds, a flash lives one or two frames whatever the frame
//! rate, and both are capped.

use gamecraft_world::EntityId;

/// Plays kept at once, over every entity and clip: a play past the cap is refused.
pub const MAX_PLAYS: usize = 256;
/// Flashes that show at once; one more is refused until the earliest ends.
pub const MAX_FLASHES: usize = 16;
/// Flashes kept with their start, over: the one that ends earliest goes first.
pub const MAX_STORED_FLASHES: usize = 256;
/// How long a flash shows: two frames at 60 a second, whatever the frame rate (a slower one
/// shows it in one frame, never none within that time).
pub const FLASH_LIFE_S: f64 = 2.0 / 60.0;

/// A clip playing on an entity's models from a moment on the clock: every model of the entity
/// (its own and its attachments) that has a clip of this name plays it, its other copies
/// elsewhere at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub entity: EntityId,
    /// The clip's name, as the file names it: `fire`, `reload` or `dry` for a weapon.
    pub clip: String,
    /// Seconds on the clock when the clip started.
    pub start_s: f64,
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
    /// The character whose held weapon fired it, when that weapon is drawn in the first
    /// person: the flash then shows at the weapon's muzzle, wherever it is held, and not at
    /// `position` (where the simulation's muzzle is), and its quad is small
    /// ([`Self::quad_m`]); with no muzzle known, only its light shows, at `position`. `None`
    /// for every other flash.
    pub held: Option<EntityId>,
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
        }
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
    /// 0.35 m) for every flash but the held weapon's own ([`Self::held`], `own`), which the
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

/// The colour, flux, reach and width of a muzzle flash.
pub const FLASH_COLOR: [f32; 3] = [1.0, 0.72, 0.36];
pub const FLASH_LUMENS: f32 = 6_000.0;
pub const FLASH_RANGE_M: f32 = 12.0;
pub const FLASH_SIZE_M: f32 = 0.35;
/// How far away the flash of the held weapon looks, metres: seen from behind, its quad spans
/// what [`FLASH_SIZE_M`] spans at this distance (5 degrees), so it is a small flash at the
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

/// What a launcher did when it fired, as the picture takes it: the name of the clip a weapon
/// plays for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shot {
    /// A projectile left the muzzle: the clip `fire`, a kick and a muzzle flash.
    Fire,
    /// The magazine ran empty and is refilled: the clip `reload`.
    Reload,
    /// The trigger was pulled on an empty magazine: the clip `dry`.
    Dry,
}

impl Shot {
    /// The clip a weapon plays for the shot, as a glTF file names its animation.
    pub fn clip(self) -> &'static str {
        match self {
            Self::Fire => "fire",
            Self::Reload => "reload",
            Self::Dry => "dry",
        }
    }
}

/// A shot's kick on an entity, from a moment on the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recoil {
    pub entity: EntityId,
    pub start_s: f64,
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

    /// Adds `flash`. `false` while [`MAX_FLASHES`] flash at the same time.
    pub fn flash(&mut self, flash: Flash) -> bool {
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

    /// A shot of `entity` at `start_s` kicks it.
    pub fn recoil(&mut self, entity: EntityId, start_s: f64) {
        self.recoils
            .retain(|r| !(r.entity == entity && r.start_s < start_s));
        self.recoils.push(Recoil { entity, start_s });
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

    /// The kicks, the latest shot of each entity.
    pub fn recoils(&self) -> &[Recoil] {
        &self.recoils
    }

    /// Forgets everything: a world closed or another opened starts with nothing playing.
    pub fn clear(&mut self) {
        self.plays.clear();
        self.flashes.clear();
        self.recoils.clear();
    }

    /// How many degrees up the kick of `entity`'s latest shot holds the camera at `t`.
    pub fn recoil_deg(&self, entity: EntityId, t: f64) -> f64 {
        self.recoil_of(entity, t).0
    }

    /// Where the shots of `entity` hold what fired them at `t`: the muzzle up by so many
    /// degrees and the weapon back by so many metres, in its own frame, every shot of it
    /// summed.
    pub fn recoil_of(&self, entity: EntityId, t: f64) -> (f64, f64) {
        self.recoils
            .iter()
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

    /// The quad of a flash is the engine's, 0.35 m, at any distance; the flash of the held
    /// weapon spans what that quad spans at `FLASH_HELD_DISTANCE_M`, however close its muzzle
    /// is: 54 mm at 0.62 m, twice as wide twice as far, never wider than the engine's. Without
    /// a distance (no muzzle known, or one that is not finite) there is no quad: the light
    /// stays.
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
            clip: "fire".into(),
            start_s: 1.0,
            looped: false
        }));
        assert!(p.play(Play {
            entity: E,
            clip: "fire".into(),
            start_s: 4.0,
            looped: false
        }));
        assert!(p.play(Play {
            entity: EntityId(8),
            clip: "dry".into(),
            start_s: 2.0,
            looped: true
        }));
        assert_eq!(p.plays().len(), 2);
        assert_eq!(p.plays().first().expect("one").start_s, 4.0);
        p.recoil(E, 3.0);
        p.recoil(E, 4.0);
        p.flash(Flash::muzzle(4.09, [0.0; 3]));
        // At 4.1 s the dry clip that ended at 4.05 goes, the flash and the kick stay.
        assert_eq!(
            p.forget(4.1, |play| play.clip == "dry" && play.start_s < 4.05),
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
}
