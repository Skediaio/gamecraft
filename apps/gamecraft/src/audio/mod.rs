//! What the window plays of what its listener hears (`docs/design/sound.md`, *Playback*).
//!
//! The simulation says what an ear hears and when ([`gamecraft_sim::sound`]: `heard` events
//! with the level, the arrival tick and offset, the direction, a blast's band and a crack's
//! miss distance); the window turns each into a cue: the sample a pack gives for it
//! ([`bank`]), at the level ([`gain_of`]), from the side it comes from, at the moment the
//! picture shows it reaching the ear ([`Audio::sync`]). The backend ([`backend`]) only plays:
//! the browser's Web Audio, a speaker behind `native-audio`, or nothing. None of it is part
//! of any state hash.
//!
//! # The mix
//!
//! The simulation's levels run from a night's threshold (40 dB) to a rifle's blast at 1 m
//! (160 dB), 120 decibels a speaker does not have. The window compresses them: a level's
//! distance from [`FULL_SCALE_DB`], times [`COMPRESS`], is the gain in decibels, so 40 dB is
//! -48 dB, a step of 60 dB -36 dB, an impact at arm's length (85 dB) -21 dB, and everything
//! from 120 dB up plays whole. A sound comes from its direction as a pan between left and
//! right by where the listener looks.

pub mod backend;
pub mod bank;
pub mod sample;
pub mod synth;

use gamecraft_math::wrap_deg_signed;
use gamecraft_project::Sounds;
use gamecraft_sim::{DT, DistanceBand, sound::calibre_mm};
use gamecraft_world::Entity;
use serde_json::Value;
use std::sync::Arc;

use backend::Backend;
pub use bank::Bank;
use sample::Sample;

pub use backend::NullBackend;

/// The level at the ear, decibels, from which a sample plays at its whole amplitude: louder
/// than a speaker goes.
pub const FULL_SCALE_DB: f64 = 120.0;
/// The share of a level's distance from [`FULL_SCALE_DB`], in decibels, that is the gain.
pub const COMPRESS: f64 = 0.6;

/// The gain, 0 to 1, of a sound of `level_db` at the ear (the module docs, *The mix*); a
/// level that is not a number is silence.
pub fn gain_of(level_db: f64) -> f32 {
    if !level_db.is_finite() {
        return 0.0;
    }
    let db = (level_db - FULL_SCALE_DB) * COMPRESS;
    10f32.powf(db as f32 / 20.0).clamp(0.0, 1.0)
}

/// Where a sound at `direction_deg` (a character's `rotation_y_deg`) comes from for a
/// listener looking `yaw_deg`: -1 at the left ear, 1 at the right, 0 ahead or behind.
pub fn pan_of(direction_deg: f64, yaw_deg: f64) -> f32 {
    let relative = wrap_deg_signed(direction_deg - yaw_deg);
    -relative.to_radians().sin() as f32
}

/// What decides a shot's samples: the weapon of the entity that fired and the calibre of its
/// round ([`bank::weapon_model`], [`calibre_mm`]), or nothing for a shooter that is gone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shooter {
    /// The weapon's model, as a pack's `sounds.blast` names it.
    pub weapon: Option<String>,
    /// The round's calibre, millimetres, as a pack's `sounds.crack` names it.
    pub calibre_mm: Option<f64>,
}

impl Shooter {
    /// Of the launcher's entity, from the running world.
    pub fn of(entity: &Entity) -> Shooter {
        Shooter {
            weapon: bank::weapon_model(entity).map(str::to_owned),
            calibre_mm: entity.launcher().map(calibre_mm),
        }
    }
}

/// Where the listener is and where it looks: the followed character's eye and the view's
/// facing, else the camera's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    /// The ear, world metres.
    pub position: [f64; 3],
    /// Where it looks, degrees counter-clockwise from north.
    pub yaw_deg: f64,
}

/// The window's sound: a bank of samples, an output, and what it played for whom.
pub struct Audio {
    bank: Bank,
    backend: Box<dyn Backend>,
    /// The simulation time the picture shows now, and the backend's clock at that moment.
    clock: Option<(f64, f64)>,
    listener: Listener,
    volume: f32,
    muted: bool,
}

impl Audio {
    /// Sound through `backend` with the samples of `bank`, at full volume.
    pub fn new(bank: Bank, backend: Box<dyn Backend>) -> Audio {
        Audio {
            bank,
            backend,
            clock: None,
            listener: Listener {
                position: [0.0; 3],
                yaw_deg: 0.0,
            },
            volume: 1.0,
            muted: false,
        }
    }

    /// Sound that goes nowhere: the samples are chosen and cues timed, and nothing is
    /// played ([`NullBackend`]). For a window without an output, and for the tests.
    pub fn silent(bank: Bank) -> Audio {
        Audio::new(bank, Box::new(NullBackend::new()))
    }

    /// The output's name (`null`, `webaudio`, `cpal`).
    pub fn backend_name(&self) -> &'static str {
        self.backend.name()
    }

    /// Lets the output sound after the user's first press (a browser waits for one).
    pub fn resume(&mut self) {
        self.backend.resume();
    }

    /// The picture shows the simulation's time `picture_s` now: a sound that reaches the ear
    /// at `arrival_s` of the simulation plays when the picture shows that moment.
    pub fn sync(&mut self, picture_s: f64) {
        if picture_s.is_finite() {
            self.clock = Some((picture_s, self.backend.now_s()));
        }
    }

    /// Where the listener is and where it looks.
    pub fn set_listener(&mut self, listener: Listener) {
        if listener.position.iter().all(|c| c.is_finite()) && listener.yaw_deg.is_finite() {
            self.listener = listener;
        }
    }

    /// The listener.
    pub fn listener(&self) -> Listener {
        self.listener
    }

    /// The master volume, 0 to 1.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Sets the master volume, 0 to 1 (a number outside it is clamped; one that is not a
    /// number is 0).
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Whether nothing sounds.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Mutes or unmutes.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Mutes if it sounded, sounds if it was muted; whether it is muted now.
    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        self.muted
    }

    /// The gain a sound of `level_db` plays at: by the level and the volume; nothing while
    /// muted.
    fn gain(&self, level_db: f64) -> f32 {
        if self.muted {
            0.0
        } else {
            gain_of(level_db) * self.volume
        }
    }

    /// Plays what a `heard` event of a `sim.step` answer says reached the window's listener:
    /// the sample of its kind (by the launcher's weapon, the round's calibre, the band and
    /// the miss distance), at its level, from its direction, when the picture shows it
    /// arriving. An event without a kind (a world without `sound` settings) or with a kind
    /// the window does not know sounds nothing. `shooter` is what the event's target fires
    /// ([`Shooter::of`]), or `None`.
    pub fn hear(&mut self, event: &Value, shooter: Option<Shooter>) {
        let Some(kind) = event.get("kind").and_then(Value::as_str) else {
            return;
        };
        let Some(level_db) = event.get("level_db").and_then(Value::as_f64) else {
            return;
        };
        let (Some(arrive_tick), Some(arrive_offset_s)) = (
            event.get("arrive_tick").and_then(Value::as_u64),
            event.get("arrive_offset_s").and_then(Value::as_f64),
        ) else {
            return;
        };
        let sample: Arc<Sample> = match kind {
            "blast" => {
                let band = event
                    .get("distance_band")
                    .and_then(Value::as_str)
                    .and_then(|band| match band {
                        "near" => Some(DistanceBand::Near),
                        "middle" => Some(DistanceBand::Middle),
                        "far" => Some(DistanceBand::Far),
                        _ => None,
                    })
                    .unwrap_or(DistanceBand::Middle);
                self.bank
                    .blast(shooter.as_ref().and_then(|s| s.weapon.as_deref()), band)
            }
            "crack" => {
                let miss_m = event
                    .get("miss_m")
                    .and_then(Value::as_f64)
                    .filter(|m| m.is_finite() && *m > 0.0)
                    .unwrap_or(1.0);
                self.bank.crack(
                    shooter.as_ref().and_then(|s| s.calibre_mm).unwrap_or(5.56),
                    miss_m,
                )
            }
            "footstep" => self.bank.step(),
            "impact" => self.bank.impact(),
            _ => return,
        };
        let gain = self.gain(level_db);
        if gain <= 0.0 {
            return;
        }
        let pan = event
            .get("direction_deg")
            .and_then(Value::as_f64)
            .filter(|d| d.is_finite())
            .map_or(0.0, |direction| pan_of(direction, self.listener.yaw_deg));
        let arrival_s = arrive_tick.saturating_sub(1) as f64 * DT + arrive_offset_s;
        let when_s = self
            .clock
            .filter(|(picture_s, _)| picture_s.is_finite())
            .map_or(0.0, |(picture_s, at)| at + arrival_s - picture_s)
            .max(self.backend.now_s());
        self.backend.play(sample, when_s, gain, pan);
    }

    /// What the null output was asked to play, in order (nothing is kept by any other).
    pub fn played(&self) -> &[backend::Played] {
        self.backend.played()
    }

    /// What could not be read of a pack's samples, each once ([`Bank::with_pack`]).
    pub fn take_problems(&mut self) -> Vec<String> {
        self.bank.take_problems()
    }

    /// The samples, to choose one as a pack does.
    pub fn bank(&self) -> &Bank {
        &self.bank
    }
}

/// A pack's samples for the window, as [`Bank::with_pack`] reads them.
pub fn bank_of(sounds: &Sounds, load: impl FnMut(&str) -> Result<Vec<u8>, String>) -> Bank {
    Bank::with_pack(sounds, load)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_project::Manifest;
    use serde_json::json;

    const PACK: &str = r#"{"id": "range", "worlds": ["range"], "sounds": {
      "blast": [
        {"model": "assets/models/rifle.glb", "near": "assets/s/rifle_near.wav",
         "middle": "assets/s/rifle_middle.wav", "far": "assets/s/rifle_far.wav"},
        {"near": "assets/s/any_near.wav", "middle": "assets/s/any_middle.wav",
         "far": "assets/s/any_far.wav"}],
      "crack": [
        {"diameter_mm": 5.56, "samples": [
          {"miss_m": 1, "file": "assets/s/crack_1.wav"}, {"miss_m": 5, "file": "assets/s/crack_5.wav"},
          {"miss_m": 20, "file": "assets/s/crack_20.wav"}, {"miss_m": 50, "file": "assets/s/crack_50.wav"}]},
        {"samples": [{"miss_m": 3, "file": "assets/s/crack_other.wav"}]}],
      "step": "assets/s/step.wav"}}"#;

    /// A bank of the pack above, every file a short tone.
    fn pack_bank() -> Bank {
        let sounds = Manifest::parse(PACK, "pack.json").unwrap().sounds;
        bank_of(&sounds, |_path| {
            Ok(sample::test_wav(8000, &[(0.5, 0.5), (0.25, 0.25)]))
        })
    }

    fn heard(kind: &str, arrive_tick: u64, offset_s: f64, level_db: f64, more: Value) -> Value {
        let mut event = json!({
            "tick": arrive_tick, "event": "heard", "who": 3, "target": 2,
            "point": [0.0, 1.5, 0.0], "kind": kind, "level_db": level_db,
            "arrive_tick": arrive_tick, "arrive_offset_s": offset_s,
        });
        if let Some(more) = more.as_object() {
            event
                .as_object_mut()
                .unwrap()
                .extend(more.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        event
    }

    #[test]
    fn a_blast_is_played_at_its_arrival_time_from_its_band_and_side() {
        let mut audio = Audio::silent(pack_bank());
        audio.set_listener(Listener {
            position: [0.0, 1.65, -686.0],
            yaw_deg: 0.0,
        });
        // The picture shows tick 10 while the output's clock is 0.
        audio.sync(10.0 * DT);
        // A blast 686 m away arrives at the end of tick 130: 2 s after the shot at tick 10.
        audio.hear(
            &heard(
                "blast",
                130,
                DT,
                97.4,
                json!({"distance_band": "far", "direction_deg": 180.0}),
            ),
            Some(Shooter {
                weapon: Some("assets/models/rifle.glb".to_owned()),
                calibre_mm: None,
            }),
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].sample, "assets/s/rifle_far.wav", "its weapon");
        assert!(
            (played[0].when_s - 2.0).abs() < 1e-9,
            "{}",
            played[0].when_s
        );
        assert!((f64::from(played[0].gain) - f64::from(gain_of(97.4))).abs() < 1e-6);
        assert!(
            played[0].pan.abs() < 1e-6,
            "from behind: both ears: {}",
            played[0].pan
        );
        // A launcher whose weapon has no entry takes the default one; and from the west while
        // looking north it is at the left ear.
        audio.hear(
            &heard(
                "blast",
                130,
                DT,
                97.4,
                json!({"distance_band": "near", "direction_deg": 90.0}),
            ),
            None,
        );
        assert_eq!(audio.backend_played()[1].sample, "assets/s/any_near.wav");
        assert_eq!(audio.backend_played()[1].pan, -1.0);
    }

    #[test]
    fn a_crack_is_played_before_the_blast_with_the_sample_of_its_miss() {
        let mut audio = Audio::silent(pack_bank());
        audio.sync(0.0);
        // The crack of a round passing 5 m away reaches the ear in tick 42; its blast, 600 m
        // off, in tick 106.
        audio.hear(
            &heard(
                "crack",
                42,
                0.0138,
                129.5,
                json!({"miss_m": 5.0, "direction_deg": 112.4}),
            ),
            Some(Shooter {
                weapon: None,
                calibre_mm: Some(5.56),
            }),
        );
        audio.hear(
            &heard("blast", 106, 0.016, 98.4, json!({"distance_band": "far"})),
            Some(Shooter::default()),
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 2);
        assert_eq!(played[0].sample, "assets/s/crack_5.wav");
        assert!(
            (played[0].when_s - 0.6971).abs() < 1e-3,
            "{}",
            played[0].when_s
        );
        assert!(played[0].when_s < played[1].when_s, "the crack first");
        assert!(
            (played[1].when_s - 1.766).abs() < 1e-3,
            "{}",
            played[1].when_s
        );
        // A miss of 12 m is nearer 20 than 5 (as a ratio); of 0.5 m, the 1 m sample.
        let bank = pack_bank();
        assert_eq!(bank.crack(5.56, 12.0).name, "assets/s/crack_20.wav");
        assert_eq!(bank.crack(5.56, 0.5).name, "assets/s/crack_1.wav");
        // Another calibre takes the entry for every round; a bank without one, the nearest
        // calibre's; a bank without any, the window's own.
        assert_eq!(bank.crack(7.62, 5.0).name, "assets/s/crack_other.wav");
        assert_eq!(
            bank.crack(5.6, 5.0).name,
            "assets/s/crack_5.wav",
            "5.6 is 5.56"
        );
        assert_eq!(Bank::own().crack(5.56, 5.0).name, "synth:crack");
    }

    #[test]
    fn a_sound_that_arrived_before_the_picture_shows_now_plays_now() {
        let mut audio = Audio::silent(Bank::own());
        audio.sync(50.0 * DT);
        audio.hear(&heard("footstep", 40, 0.0, 55.0, json!({})), None);
        let played = audio.backend_played();
        assert_eq!(played[0].when_s, 0.0, "not in the past");
        assert_eq!(played[0].sample, "synth:step");
    }

    #[test]
    fn volume_and_mute_and_events_the_window_does_not_know() {
        let mut audio = Audio::silent(Bank::own());
        audio.set_volume(0.5);
        audio.sync(0.0);
        audio.hear(&heard("impact", 10, 0.0, 85.0, json!({})), None);
        let gain = audio.backend_played()[0].gain;
        assert!((f64::from(gain) - f64::from(gain_of(85.0) * 0.5)).abs() < 1e-7);
        // A world without settings: no kind, nothing.
        audio.hear(
            &json!({"tick": 1, "event": "heard", "who": 3, "target": 2, "point": [0.0, 1.5, 0.0]}),
            None,
        );
        audio.hear(
            &json!({"kind": "thunder", "level_db": 100.0, "arrive_tick": 1, "arrive_offset_s": 0.0}),
            None,
        );
        audio.hear(&json!({"kind": "blast", "level_db": "loud"}), None);
        assert_eq!(audio.backend_played().len(), 1);
        // Muted: nothing is played; unmuted again.
        assert!(audio.toggle_mute());
        audio.hear(&heard("impact", 10, 0.0, 85.0, json!({})), None);
        assert_eq!(audio.backend_played().len(), 1);
        assert!(!audio.toggle_mute());
        audio.set_volume(2.0);
        assert_eq!(audio.volume(), 1.0);
        audio.set_volume(f32::NAN);
        assert_eq!(audio.volume(), 0.0);
    }

    #[test]
    fn the_mix_compresses_the_levels() {
        assert_eq!(gain_of(f64::NAN), 0.0);
        assert_eq!(gain_of(160.0), 1.0);
        assert!((f64::from(gain_of(120.0)) - 1.0).abs() < 1e-6);
        assert!((20.0 * (f64::from(gain_of(40.0))).log10() + 48.0).abs() < 1e-3);
        assert!((20.0 * (f64::from(gain_of(60.0))).log10() + 36.0).abs() < 1e-3);
        assert!((20.0 * (f64::from(gain_of(85.0))).log10() + 21.0).abs() < 1e-3);
        assert_eq!(pan_of(90.0, 0.0), -1.0, "west is left when looking north");
        assert_eq!(pan_of(270.0, 0.0), 1.0);
        assert_eq!(pan_of(0.0, 0.0), 0.0);
        assert_eq!(pan_of(45.0, 45.0), 0.0, "where the listener looks");
        assert!((pan_of(100.0, 10.0) + 1.0).abs() < 1e-6);
    }

    impl Audio {
        /// What the null backend was asked to play (the tests use no other).
        fn backend_played(&self) -> &[backend::Played] {
            self.backend.played()
        }
    }
}
