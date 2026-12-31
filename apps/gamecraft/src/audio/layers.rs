//! The mix of a layered sound event (`docs/design/sound.md`, *The mix*): which layers of an
//! event play for one sound reaching one listener, how loud, from where, through how much
//! air, at what rate and from which file. Pure arithmetic on numbers: the window hands it
//! what the simulation said and what the zones and the pack know, and it hands back voices
//! ([`LayerVoice`]); nothing here touches a device or a clock.
//!
//! # The rules
//!
//! - **Who hears a layer**: `first_person` (`only` the listener that made the sound, `never`
//!   that one), its `environment` tags (the environment the event is heard in: the listener's
//!   zone, or beyond the event's `environment_from_shooter_beyond_m` the source's, and always
//!   the listener's for a crack), and its fade: `distance_m` against the listener's distance,
//!   `miss_m` against the miss distance.
//! - **Chance and variety**: per play, a seeded stream ([`Rng`]) draws whether a `chance`
//!   layer plays, which file (never the file of the layer's last play), a second file for a
//!   `stereo_spread` bed, the rate (`pitch_var`) and the level (`gain_var_db`). The seed comes
//!   from the sound itself ([`super::Audio`]), so a replay sounds the same.
//! - **The level** at the ear: the event's `loudness_db`, less its law
//!   ([`level_law_db`]: `20 * exponent` decibels per tenfold distance or miss distance), plus
//!   the layer's `balance_db`, the file's gain, the variance and what the simulation took off
//!   for solids; then the fade's weight.
//! - **The air**: a second-order low-pass at the frequency where ISO 9613-1 takes 3 dB over
//!   the metres beyond the layer's design distance ([`air_lowpass_hz`]).

use std::collections::HashMap;

use gamecraft_project::{FirstPerson, LevelFrom, LevelLaw, SoundEvent};
use gamecraft_sim::sound::CRACK_DB_PER_DECADE;

/// The kind of sound an event is played for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The muzzle report of a shot, heard by another.
    Blast,
    /// The crack of a round passing.
    Crack,
    /// A step.
    Step,
    /// An impact.
    Impact,
    /// The hiss of a round passing.
    Flyby,
    /// The listener's own shot.
    OwnShot,
    /// A sound a command started at a thing that is no weapon (`sound.emit`): a bell, a
    /// chime, a door. Its source's level is the command's, not the event's.
    Signal,
    /// What such a sound's echo gives back from a surface (`sound.emit` with echoes): heard
    /// at the level the simulation gives it, whatever the event's.
    Echo,
    /// Something met the surface of water: a round, or a body that fell in.
    Splash,
    /// Something went off (`docs/design/burst.md`): the event its burst names, at the level the
    /// simulation gives it.
    Burst,
}

/// The files of one layer as the bank resolved them: the sample, and the gain that undoes
/// its normalisation.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerFiles {
    /// Each file of the layer: its sample in the bank, and its gain in decibels. Empty when
    /// none could be read: the layer is silent.
    pub files: Vec<(usize, f64)>,
}

/// One sound reaching one listener, with everything its layers depend on.
#[derive(Debug)]
pub struct MixIn<'a> {
    /// The event's name, as the pack names it.
    pub name: &'a str,
    /// The event.
    pub event: &'a SoundEvent,
    /// The event's law, where the event says none: by the kind.
    pub kind: Kind,
    /// The listener's distance from where the sound started (0 for its own shot).
    pub distance_m: f64,
    /// The miss distance of a passing round.
    pub miss_m: Option<f64>,
    /// The listener caused the sound (the window follows the shooter).
    pub first_person: bool,
    /// The environment at the listener's ear and at the sound's point: `None` where the world
    /// names none (the default environment).
    pub listener_environment: Option<&'a str>,
    pub source_environment: Option<&'a str>,
    /// What the simulation took off the sound for the solids in its way, decibels (0 or less;
    /// 0 when it could not know).
    pub solids_db: f64,
    /// Where the sound comes from for the listener: -1 at the left ear, 1 at the right.
    pub pan: f32,
    /// The seed of this sound: the same sound again draws the same.
    pub seed: u64,
    /// The world's air against ISO 9613-1's spectrum (its `air_db_per_km` over 10): 0 is no
    /// air at all.
    pub air_scale: f64,
    /// The loudest frequency a file can keep, hertz (half the output's rate): a low-pass
    /// above it is no filter.
    pub nyquist_hz: f64,
    /// The file each layer played last, by `event/layer`: never the same twice in a row.
    pub last_file: &'a mut HashMap<String, usize>,
}

/// One voice of the mix: a file of a layer at its level at the ear.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerVoice {
    /// The layer's index in the event.
    pub layer: usize,
    /// The layer's name.
    pub name: String,
    /// The file's sample, as the bank resolved it.
    pub sample: usize,
    /// The level at the ear, decibels: the event's law, the balance, the file's gain and the
    /// variance, less the solids.
    pub level_db: f64,
    /// The fade's weight, 0 to 1 (linear): the gain is by it.
    pub weight: f64,
    /// -1 at the left ear, 1 at the right.
    pub pan: f32,
    /// The air's low-pass, hertz; `None` plays the file as it is.
    pub lowpass_hz: Option<f32>,
    /// The rate the file plays at.
    pub rate: f32,
    /// The bus the layer plays on (its `bus`, else `effects`): the window's mixer routes it.
    pub bus: String,
}

impl LayerVoice {
    /// The voice's level with its fade's weight: what the HDR window compares.
    pub fn faded_db(&self) -> f64 {
        if self.weight >= 1.0 {
            return self.level_db;
        }
        if self.weight <= 0.0 {
            return f64::NEG_INFINITY;
        }
        self.level_db + 20.0 * self.weight.log10()
    }
}

/// The event's law: the one it names, else by its kind (a crack's by the miss distance, the
/// shock wave's three-quarter power; everything else's by the distance, 1/r).
pub fn law_of(event: &SoundEvent, kind: Kind) -> LevelLaw {
    event.level_law.unwrap_or(match kind {
        Kind::Crack => LevelLaw {
            from: LevelFrom::Miss,
            exponent: None,
        },
        // A flyby's hiss spreads as the shock wave's energy does not: 10 dB per tenfold of
        // the miss distance, as the simulation hears it.
        Kind::Flyby => LevelLaw {
            from: LevelFrom::Miss,
            exponent: Some(gamecraft_sim::sound::FLYBY_DB_PER_DECADE / 20.0),
        },
        _ => LevelLaw {
            from: LevelFrom::Distance,
            exponent: None,
        },
    })
}

/// What an event's law takes off at `distance_m` (or `miss_m` for a law by the miss
/// distance): `20 * exponent` decibels per tenfold, from 1 metre (a law by the miss distance
/// takes off nothing under a metre, as the simulation's crack does). Not a number is
/// everything: such a sound is not heard.
pub fn level_law_db(law: &LevelLaw, distance_m: f64, miss_m: Option<f64>) -> f64 {
    let metres = if law.from == LevelFrom::Miss {
        miss_m.unwrap_or(1.0)
    } else {
        distance_m
    };
    if !(metres.is_finite() && metres >= 0.0) {
        return f64::INFINITY;
    }
    let decades = metres.max(1.0).log10();
    let exponent = law.exponent_or_default();
    if exponent.is_finite() && exponent > 0.0 {
        20.0 * exponent * decades
    } else {
        f64::INFINITY
    }
}

/// What the simulation took off a sound that its own law does not explain: the level it
/// heard, less what the source's level at 1 m is after the simulation's law (the spreading,
/// the air and nothing else) comes to at the ear. 0 when nothing more was taken (never a
/// boost), and 0 for anything that is not a number.
pub fn solids_db(level_db: f64, explained_db: f64) -> f64 {
    if !(level_db.is_finite() && explained_db.is_finite()) {
        return 0.0;
    }
    (level_db - explained_db).min(0.0)
}

/// The weight of a fade of four points at `metres` ([`SoundLayer::distance_m`]): 0 up to the
/// fade-in start, rising to 1 at the second point, 1 to the third, falling to 0 at the
/// fourth. Points that coincide make no ramp.
pub fn fade(points: [f64; 4], metres: f64) -> f64 {
    let [a, b, c, d] = points;
    if !metres.is_finite() || metres < 0.0 {
        return 0.0;
    }
    if b > a {
        if metres < b {
            return ((metres - a) / (b - a)).clamp(0.0, 1.0);
        }
    } else if metres < a {
        return 0.0;
    }
    if metres <= c {
        1.0
    } else if d > c {
        ((d - metres) / (d - c)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The attenuation of air, decibels per kilometre, at `hz`: ISO 9613-1 at 15 °C and 30 %
/// humidity, between its octave bands and by their slopes beyond them.
pub fn air_db_per_km(hz: f64) -> f64 {
    const BANDS: [(f64, f64); 7] = [
        (125.0, 0.6),
        (250.0, 1.21),
        (500.0, 2.23),
        (1000.0, 5.45),
        (2000.0, 17.77),
        (4000.0, 62.49),
        (8000.0, 191.75),
    ];
    if !(hz.is_finite() && hz > 0.0) {
        return 0.0;
    }
    let log = f64::log10;
    let power_law = |f0: f64, a0: f64, f1: f64, a1: f64, f: f64| -> f64 {
        let slope = (log(a1) - log(a0)) / (log(f1) - log(f0));
        a0 * (f / f0).powf(slope)
    };
    if hz <= BANDS[0].0 {
        return power_law(BANDS[0].0, BANDS[0].1, BANDS[1].0, BANDS[1].1, hz);
    }
    for (&(f0, a0), &(f1, a1)) in BANDS.iter().zip(BANDS.iter().skip(1)) {
        if hz <= f1 {
            let share = (log(hz) - log(f0)) / (log(f1) - log(f0));
            return a0 * (a1 / a0).powf(share);
        }
    }
    let (f0, a0) = BANDS[5];
    let (f1, a1) = BANDS[6];
    power_law(f0, a0, f1, a1, hz)
}

/// The low-pass of the air over `beyond_m` metres: the frequency at which the air takes 3 dB
/// over them ([`air_db_per_km`], scaled by `air_scale`: the world's `air_db_per_km` over
/// 10). `None` when the air takes nothing (no metres, no air) or less than 3 dB everywhere
/// below `nyquist_hz`.
pub fn air_lowpass_hz(beyond_m: f64, air_scale: f64, nyquist_hz: f64) -> Option<f32> {
    if !(beyond_m.is_finite() && beyond_m > 0.0 && air_scale.is_finite() && air_scale > 0.0) {
        return None;
    }
    // The attenuation the 3 dB at the cutoff asks of a kilometre of air.
    let wanted_db_per_km = 3000.0 / beyond_m / air_scale;
    // Solve air_db_per_km(f) = wanted between 20 Hz and 40 kHz by halving in log(f).
    let (mut lo, mut hi) = (20.0f64, 40_000.0f64);
    if air_db_per_km(hi) < wanted_db_per_km {
        return None;
    }
    for _ in 0..60 {
        let mid = (lo * hi).sqrt();
        if air_db_per_km(mid) < wanted_db_per_km {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let cutoff = (lo * hi).sqrt();
    (cutoff < nyquist_hz * 0.45).then_some(cutoff as f32)
}

/// Which layers of `input`'s event play, as voices: in the order of the event's layers.
pub fn voices(input: &mut MixIn<'_>, files: &[LayerFiles]) -> Vec<LayerVoice> {
    let event = input.event;
    if event.layers.len() != files.len() {
        return Vec::new();
    }
    let law = law_of(event, input.kind);
    let law_db = level_law_db(&law, input.distance_m, input.miss_m);
    if !law_db.is_finite() {
        return Vec::new();
    }
    // Beyond the event's distance the tails come from where the sound was made; a crack or
    // a flyby always from where the round passed.
    let environment: Option<&str> = if matches!(input.kind, Kind::Crack | Kind::Flyby)
        || input.distance_m <= event.environment_from_shooter_beyond_m()
    {
        input.listener_environment
    } else {
        input.source_environment
    };
    let mut out = Vec::new();
    for (index, (layer, layer_files)) in event.layers.iter().zip(files).enumerate() {
        if layer_files.files.is_empty() {
            continue;
        }
        match layer.first_person {
            Some(FirstPerson::Only) if !input.first_person => continue,
            Some(FirstPerson::Never) if input.first_person => continue,
            _ => {}
        }
        if let Some(tags) = &layer.environment
            && !environment.is_some_and(|e| tags.iter().any(|tag| tag == e))
        {
            continue;
        }
        let weight = match (layer.distance_m, layer.miss_m) {
            (Some(points), _) => fade(points, input.distance_m),
            (None, Some(points)) => fade(points, input.miss_m.unwrap_or(1.0)),
            (None, None) => 1.0,
        };
        if weight <= 0.0 {
            continue;
        }
        let mut rng = Rng::new(input.seed ^ mix(layer.name.as_str()));
        if let Some(chance) = layer.chance
            && rng.unit() >= chance.clamp(0.0, 1.0)
        {
            continue;
        }
        let key = format!("{}/{}", input.name, layer.name);
        let last = input
            .last_file
            .get(&key)
            .copied()
            .filter(|last| *last < layer_files.files.len());
        let first = pick(&mut rng, layer_files.files.len(), last);
        let second = layer
            .stereo_spread
            .filter(|_| layer_files.files.len() > 1)
            .map(|_| pick(&mut rng, layer_files.files.len(), Some(first)));
        let rate = layer.pitch_var.map_or(1.0, |var| {
            (1.0 + var.clamp(0.0, 0.5) * rng.signed_unit() as f64) as f32
        });
        let gain_var = layer.gain_var_db.map_or(0.0, |var| {
            var.clamp(0.0, 48.0) * f64::from(rng.signed_unit())
        });
        input.last_file.insert(key, second.unwrap_or(first));
        let Some(&(sample, file_gain)) = layer_files.files.get(first) else {
            continue;
        };
        let level_db = event.loudness_db + layer.balance_db + file_gain + gain_var - law_db
            + input.solids_db.min(0.0);
        let beyond = (input.distance_m
            - layer
                .design_m
                .unwrap_or(1.0)
                .max(layer.lowpass_beyond_m.unwrap_or(0.0)))
        .max(0.0);
        let lowpass_hz = air_lowpass_hz(beyond, input.air_scale, input.nyquist_hz);
        match (second, layer.stereo_spread) {
            (Some(second), Some(spread))
                if let Some(&(other, other_gain)) = layer_files.files.get(second) =>
            {
                // A wide bed: two files, one at each side, a pair that sums to the power of
                // one (-3.01 dB each).
                let spread = spread.clamp(0.0, 1.0) as f32;
                for (sample, gain, pan) in
                    [(sample, file_gain, -spread), (other, other_gain, spread)]
                {
                    out.push(LayerVoice {
                        layer: index,
                        name: layer.name.clone(),
                        sample,
                        level_db: level_db - file_gain + gain - 3.0103,
                        weight,
                        pan,
                        lowpass_hz,
                        rate,
                        bus: layer.bus_or_default().to_owned(),
                    });
                }
            }
            _ => out.push(LayerVoice {
                layer: index,
                name: layer.name.clone(),
                sample,
                level_db,
                weight,
                pan: input.pan,
                lowpass_hz,
                rate,
                bus: layer.bus_or_default().to_owned(),
            }),
        }
    }
    out
}

/// The index of the file to play: a draw of `rng`, and never `last` when there is another.
fn pick(rng: &mut Rng, len: usize, last: Option<usize>) -> usize {
    let drawn = (rng.unit() * len as f64) as usize % len.max(1);
    match last {
        Some(last) if drawn == last && len > 1 => (drawn + 1) % len,
        _ => drawn,
    }
}

/// A seeded stream of draws: splitmix64, the same on every platform.
#[derive(Clone, Debug, PartialEq)]
pub struct Rng(u64);

impl Rng {
    /// The stream of `seed`.
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A draw from 0 (inclusive) to 1 (exclusive).
    pub fn unit(&mut self) -> f64 {
        f64::from_bits(0x3FF0_0000_0000_0000 | (self.next() >> 12)) - 1.0
    }

    /// A draw from -1 to 1 (exclusive).
    pub fn signed_unit(&mut self) -> f32 {
        (self.unit() * 2.0 - 1.0) as f32
    }
}

/// A name's bits, mixed (FNV-1a): a layer's stream is its own, whatever the others draw.
fn mix(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The decibels a crack's law takes per tenfold miss distance, as the simulation's does.
pub const CRACK_LAW_EXPONENT: f64 = CRACK_DB_PER_DECADE / 20.0;

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_project::SoundLayer;

    fn layer(name: &str, points: Option<[f64; 4]>) -> SoundLayer {
        SoundLayer {
            name: name.to_owned(),
            files: vec![gamecraft_project::LayerFile::Path(format!(
                "assets/s/{name}.wav"
            ))],
            balance_db: 0.0,
            distance_m: points,
            miss_m: None,
            first_person: None,
            environment: None,
            lowpass_beyond_m: None,
            pitch_var: None,
            gain_var_db: None,
            chance: None,
            stereo_spread: None,
            design_m: None,
            bus: None,
        }
    }

    fn event(layers: Vec<SoundLayer>) -> SoundEvent {
        SoundEvent {
            loudness_db: 160.0,
            environment_from_shooter_beyond_m: None,
            crack_event: None,
            level_law: None,
            layers,
        }
    }

    fn files(event: &SoundEvent) -> Vec<LayerFiles> {
        event
            .layers
            .iter()
            .map(|l| LayerFiles {
                files: (0..l.files.len()).map(|i| (i, 0.0)).collect(),
            })
            .collect()
    }

    #[test]
    fn the_fade_follows_its_four_points() {
        let close = [0.0, 0.0, 15.0, 80.0];
        assert_eq!(fade(close, 0.0), 1.0);
        assert_eq!(fade(close, 15.0), 1.0, "whole to the third point");
        assert!((fade(close, 50.0) - 30.0 / 65.0).abs() < 1e-12);
        assert_eq!(fade(close, 80.0), 0.0, "gone at the fourth");
        let mid = [15.0, 80.0, 100.0, 500.0];
        assert_eq!(fade(mid, 15.0), 0.0, "starts at the first");
        assert!((fade(mid, 50.0) - 35.0 / 65.0).abs() < 1e-12);
        assert_eq!(fade(mid, 80.0), 1.0);
        assert_eq!(fade(mid, 100.0), 1.0);
        assert!((fade(mid, 300.0) - 0.5).abs() < 1e-12);
        assert_eq!(fade(mid, 500.0), 0.0);
        // Coinciding points make no ramp; the far tail never fades out.
        assert_eq!(fade([0.0, 10.0, 10.0, 20.0], 10.0), 1.0);
        assert_eq!(fade([300.0, 600.0, 3300.0, 3300.0], 3300.0), 1.0);
        assert_eq!(fade([300.0, 600.0, 3300.0, 3300.0], 3301.0), 0.0);
        assert_eq!(fade(close, -1.0), 0.0);
        assert_eq!(fade(close, f64::NAN), 0.0);
    }

    #[test]
    fn the_law_and_the_air() {
        let by_distance = law_of(&event(vec![]), Kind::Blast);
        assert_eq!(by_distance.from, LevelFrom::Distance);
        assert_eq!(by_distance.exponent_or_default(), 1.0);
        assert!((level_law_db(&by_distance, 100.0, None) - 40.0).abs() < 1e-9);
        assert_eq!(level_law_db(&by_distance, 0.5, None), 0.0, "from 1 m");
        assert_eq!(level_law_db(&by_distance, f64::NAN, None), f64::INFINITY);
        let by_miss = law_of(&event(vec![]), Kind::Crack);
        assert_eq!(by_miss.from, LevelFrom::Miss);
        assert!((by_miss.exponent_or_default() - 0.75).abs() < 1e-12);
        assert!(
            (level_law_db(&by_miss, 999.0, Some(3.0)) - 20.0 * 0.75 * 3.0f64.log10()).abs() < 1e-9
        );
        let flyby = law_of(&event(vec![]), Kind::Flyby);
        assert_eq!(flyby.from, LevelFrom::Miss);
        assert!(
            (flyby.exponent_or_default() - 0.5).abs() < 1e-12,
            "10 dB per tenfold"
        );
        assert!((level_law_db(&flyby, 999.0, Some(3.0)) - 10.0 * 3.0f64.log10()).abs() < 1e-9);
        // A pack names its own law where it wants another.
        let mut loud = event(vec![]);
        loud.level_law = Some(LevelLaw {
            from: LevelFrom::Distance,
            exponent: Some(2.0),
        });
        assert_eq!(law_of(&loud, Kind::Flyby), loud.level_law.unwrap());
        // ISO 9613-1's octave bands, and slopes beyond them.
        assert!((air_db_per_km(1000.0) - 5.45).abs() < 1e-9);
        assert!((air_db_per_km(4000.0) - 62.49).abs() < 1e-9);
        assert!(air_db_per_km(60.0) > 0.2 && air_db_per_km(60.0) < 0.4);
        assert!(air_db_per_km(16_000.0) > 550.0 && air_db_per_km(16_000.0) < 620.0);
        assert!((air_db_per_km(2000.0) * 2.0 - air_db_per_km(2828.0)).abs() > 0.0);
        // 300 m of air: 3 dB at about 1.35 kHz; 10 m at about 10.5 kHz; nothing, none.
        let far = f64::from(air_lowpass_hz(300.0, 1.0, 24_000.0).unwrap());
        assert!(far > 1200.0 && far < 1500.0, "{far}");
        let near = f64::from(air_lowpass_hz(10.0, 1.0, 24_000.0).unwrap());
        assert!(near > 9000.0 && near < 12000.0, "{near}");
        assert_eq!(air_lowpass_hz(0.0, 1.0, 24_000.0), None);
        assert_eq!(
            air_lowpass_hz(100.0, 0.0, 24_000.0),
            None,
            "a world without air"
        );
        assert_eq!(
            air_lowpass_hz(0.01, 1.0, 24_000.0),
            None,
            "nothing anywhere near"
        );
        // Twice the air halves the distance it takes to reach a cutoff.
        let thick = f64::from(air_lowpass_hz(150.0, 2.0, 24_000.0).unwrap());
        assert!((thick - far).abs() < 1.0, "{thick} against {far}");
    }

    #[test]
    fn the_solids_share_and_the_stream() {
        assert_eq!(solids_db(90.0, 160.0 - 40.0), -30.0);
        assert_eq!(solids_db(120.0, 120.0), 0.0, "never a boost");
        assert_eq!(solids_db(130.0, 120.0), 0.0, "never a boost");
        assert_eq!(solids_db(f64::NAN, 120.0), 0.0);
        assert_eq!(solids_db(90.0, f64::NAN), 0.0);
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        let draws: Vec<f64> = (0..8).map(|_| a.unit()).collect();
        for d in &draws {
            assert!((b.unit() - d).abs() < 1e-12);
            assert!((0.0..1.0).contains(d));
        }
        assert!(Rng::new(8).unit() != draws[0]);
        let r = Rng::new(1);
        assert_eq!(r, Rng::new(1));
        let shock = CRACK_LAW_EXPONENT;
        assert!(shock > 0.74 && shock < 0.76);
    }

    #[test]
    fn the_layers_play_by_distance_environment_and_listener() {
        // Three bodies, a mechanism that fades out, a first-person layer and a tail of the
        // street.
        let e = event(vec![
            layer("body_close", Some([0.0, 0.0, 15.0, 80.0])),
            layer("body_mid", Some([15.0, 80.0, 100.0, 500.0])),
            layer("body_far", Some([100.0, 500.0, 3000.0, 3300.0])),
            SoundLayer {
                distance_m: Some([0.0, 0.0, 10.0, 20.0]),
                balance_db: -9.0,
                ..layer("mech", None)
            },
            SoundLayer {
                first_person: Some(FirstPerson::Only),
                balance_db: -13.0,
                ..layer("fp", None)
            },
            SoundLayer {
                environment: Some(vec!["street".to_owned()]),
                distance_m: Some([0.0, 0.0, 300.0, 600.0]),
                balance_db: 2.0,
                design_m: Some(10.0),
                ..layer("tail_close_street", None)
            },
            SoundLayer {
                environment: Some(vec!["hills".to_owned()]),
                ..layer("tail_close_hills", None)
            },
        ]);
        let f = files(&e);
        let names =
            |v: &[LayerVoice]| -> Vec<String> { v.iter().map(|v| v.name.clone()).collect() };
        let weights = |v: &[LayerVoice], name: &str| -> f64 {
            v.iter().find(|v| v.name == name).map_or(0.0, |v| v.weight)
        };
        let mut last = HashMap::new();
        let street = Some("street");
        // At 5 m in the street: the close body whole, the mechanism whole, the street's tail,
        // no first-person layer for another's shot.
        let mut input = MixIn {
            name: "shot",
            event: &e,
            kind: Kind::Blast,
            distance_m: 5.0,
            miss_m: None,
            first_person: false,
            listener_environment: street,
            source_environment: street,
            solids_db: 0.0,
            pan: 0.25,
            seed: 1,
            air_scale: 1.0,
            nyquist_hz: 24_000.0,
            last_file: &mut last,
        };
        let v = voices(&mut input, &f);
        assert_eq!(names(&v), ["body_close", "mech", "tail_close_street"]);
        assert_eq!(weights(&v, "body_close"), 1.0);
        assert!((f64::from(v[0].pan) - 0.25).abs() < 1e-6);
        assert!((v[0].level_db - (160.0 - 20.0 * 5.0f64.log10())).abs() < 1e-9);
        assert!(
            (v[1].level_db - v[0].level_db + 9.0).abs() < 1e-9,
            "the balance"
        );
        // No air beyond the body's 1 m of design at 5 m: 4 m take 3 dB only at 19 kHz, past
        // what the output keeps; 20 m filter a little; the tail, made through 10 m, none.
        assert_eq!(v[0].lowpass_hz, None, "4 m of air filter nothing");
        assert_eq!(v[2].lowpass_hz, None);
        input.distance_m = 21.0;
        let v = voices(&mut input, &f);
        let hz = f64::from(v[0].lowpass_hz.unwrap());
        assert!(hz > 5500.0 && hz < 7500.0, "{hz}");
        // The crossfade: at 15 m the mid body starts, at 50 m close and mid share as the
        // four points say, at 80 m the close one is gone.
        for (metres, close, mid, mech) in [
            (15.0, 1.0, 0.0, 0.5),
            (50.0, 30.0 / 65.0, 35.0 / 65.0, 0.0),
            (80.0, 0.0, 1.0, 0.0),
        ] {
            input.distance_m = metres;
            let v = voices(&mut input, &f);
            assert!(
                (weights(&v, "body_close") - close).abs() < 1e-12,
                "{metres}"
            );
            assert!((weights(&v, "body_mid") - mid).abs() < 1e-12, "{metres}");
            assert!((weights(&v, "mech") - mech).abs() < 1e-12, "{metres}");
        }
        // At 300 m: the mid and the far body in half, no mechanism; the tails come from where
        // the shot was made (beyond 150 m): the shooter's zone.
        input.distance_m = 300.0;
        input.source_environment = Some("hills");
        let v = voices(&mut input, &f);
        assert_eq!(names(&v), ["body_mid", "body_far", "tail_close_hills"]);
        assert!((weights(&v, "body_mid") - 0.5).abs() < 1e-12);
        assert!((weights(&v, "body_far") - 0.5).abs() < 1e-12);
        assert!(v.iter().all(|v| v.name != "mech"));
        // Within 150 m the listener's zone says.
        input.distance_m = 100.0;
        let v = voices(&mut input, &f);
        assert_eq!(names(&v), ["body_mid", "tail_close_street"]);
        // The shooter hears its own shot: the first-person layer, the close body at 1 m and
        // the mechanism; no far body.
        input.first_person = true;
        input.distance_m = 0.0;
        input.kind = Kind::OwnShot;
        let v = voices(&mut input, &f);
        assert_eq!(names(&v), ["body_close", "mech", "fp", "tail_close_street"]);
        let fp = v.iter().find(|v| v.name == "fp").unwrap();
        assert!(
            (fp.level_db - 147.0).abs() < 1e-9,
            "160 less the 13 of the balance"
        );
        // A `never` layer is not for the shooter.
        let e2 = event(vec![
            layer("body", None),
            SoundLayer {
                first_person: Some(FirstPerson::Never),
                ..layer("ring", None)
            },
        ]);
        let f2 = files(&e2);
        let mut input = MixIn {
            name: "shot",
            event: &e2,
            kind: Kind::OwnShot,
            distance_m: 0.0,
            miss_m: None,
            first_person: true,
            listener_environment: None,
            source_environment: None,
            solids_db: 0.0,
            pan: 0.0,
            seed: 3,
            air_scale: 1.0,
            nyquist_hz: 24_000.0,
            last_file: &mut last,
        };
        assert_eq!(names(&voices(&mut input, &f2)), ["body"]);
        input.first_person = false;
        input.kind = Kind::Blast;
        input.distance_m = 2.0;
        assert_eq!(names(&voices(&mut input, &f2)), ["body", "ring"]);
        // What the simulation took for a wall is taken here too.
        input.solids_db = -6.0;
        assert!(
            (voices(&mut input, &f2)[0].level_db - (160.0 - 20.0 * 2.0f64.log10() - 6.0)).abs()
                < 1e-9
        );
        // A sound at no distance is not heard.
        input.distance_m = f64::NAN;
        assert!(voices(&mut input, &f2).is_empty());
        assert!(voices(&mut input, &[]).is_empty(), "no files, no voices");
    }

    #[test]
    fn chance_variety_and_the_wide_bed() {
        let e = event(vec![
            SoundLayer {
                files: (0..4)
                    .map(|i| gamecraft_project::LayerFile::WithGain {
                        file: format!("assets/s/{i}.wav"),
                        gain_db: i as f64,
                    })
                    .collect(),
                pitch_var: Some(0.03),
                gain_var_db: Some(1.5),
                ..layer("body", None)
            },
            SoundLayer {
                files: (0..3)
                    .map(|i| gamecraft_project::LayerFile::Path(format!("assets/s/t{i}.wav")))
                    .collect(),
                chance: Some(0.6),
                gain_var_db: Some(8.0),
                ..layer("snap", None)
            },
            SoundLayer {
                files: (0..3)
                    .map(|i| gamecraft_project::LayerFile::Path(format!("assets/s/x{i}.wav")))
                    .collect(),
                stereo_spread: Some(0.35),
                ..layer("tail", None)
            },
        ]);
        let f = files(&e);
        let mut last = HashMap::new();
        let mut input = MixIn {
            name: "crack",
            event: &e,
            kind: Kind::Crack,
            distance_m: 5.4,
            miss_m: Some(3.0),
            first_person: false,
            listener_environment: Some("street"),
            source_environment: None,
            solids_db: 0.0,
            pan: 0.0,
            seed: 11,
            air_scale: 1.0,
            nyquist_hz: 24_000.0,
            last_file: &mut last,
        };
        let law = 20.0 * 0.75 * 3.0f64.log10();
        let v = voices(&mut input, &f);
        let body = v.iter().find(|v| v.name == "body").unwrap();
        assert!((body.rate - 1.0).abs() <= 0.03 && body.rate != 1.0);
        let file_gain = f64::from(body.sample as u8);
        assert!(
            (body.level_db - (160.0 + file_gain - law)).abs() <= 1.5,
            "{}",
            body.level_db
        );
        // The bed: two different files, one at each side, 3 dB down each.
        let bed: Vec<&LayerVoice> = v.iter().filter(|v| v.name == "tail").collect();
        assert_eq!(bed.len(), 2);
        assert_ne!(bed[0].sample, bed[1].sample);
        assert_eq!((bed[0].pan, bed[1].pan), (-0.35, 0.35));
        assert!((bed[0].level_db - (160.0 - law - 3.0103)).abs() < 1e-9);
        // The same seed from the same start (a replay): the same voices; another seed:
        // another file of the body, mostly.
        let mut replay_last = HashMap::new();
        input.last_file = &mut replay_last;
        let again = voices(&mut input, &f);
        assert_eq!(again, v);
        let mut others = 0;
        for seed in 20..40 {
            input.seed = seed;
            if voices(&mut input, &f)[0].sample != v[0].sample {
                others += 1;
            }
        }
        assert!(others >= 14, "{others} of 20 seeds play another file");
        // Never the same file twice in a row.
        let mut repeats = 0;
        input.seed = 99;
        let mut previous = voices(&mut input, &f)[0].sample;
        for seed in 100..200 {
            input.seed = seed;
            let v = voices(&mut input, &f);
            if v[0].sample == previous {
                repeats += 1;
            }
            previous = v[0].sample;
        }
        assert_eq!(repeats, 0, "the same file twice in a row");
        // The snap plays in about 60 % of 1000 seeded plays.
        let mut played = 0;
        for seed in 0..1000 {
            input.seed = seed;
            played += usize::from(voices(&mut input, &f).iter().any(|v| v.name == "snap"));
        }
        assert!(played > 540 && played < 660, "{played}");
        // The bands of a crack by the miss distance: very close to 15 m, close to 75, mid to
        // 180; at 40 m none of the close ones.
        let bands = event(vec![
            layer("crack_veryclose", None),
            layer("crack_close", None),
            layer("crack_mid", None),
        ]);
        let mut bands = bands;
        bands.layers[0].miss_m = Some([0.0, 0.0, 10.0, 15.0]);
        bands.layers[1].miss_m = Some([10.0, 15.0, 55.0, 75.0]);
        bands.layers[2].miss_m = Some([55.0, 75.0, 140.0, 180.0]);
        let fb = files(&bands);
        let at = |miss: f64, last: &mut HashMap<String, usize>| -> Vec<(String, f64)> {
            let mut input = MixIn {
                name: "crack",
                event: &bands,
                kind: Kind::Crack,
                distance_m: 5.0,
                miss_m: Some(miss),
                first_person: false,
                listener_environment: None,
                source_environment: None,
                solids_db: 0.0,
                pan: 0.0,
                seed: 1,
                air_scale: 1.0,
                nyquist_hz: 24_000.0,
                last_file: last,
            };
            let mut w: Vec<(String, f64)> = voices(&mut input, &fb)
                .into_iter()
                .map(|v| (v.name, v.weight))
                .collect();
            w.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            w
        };
        let mut last = HashMap::new();
        assert_eq!(
            at(3.0, &mut last),
            [("crack_veryclose".to_owned(), 1.0)],
            "very close"
        );
        assert_eq!(
            at(40.0, &mut last),
            [("crack_close".to_owned(), 1.0)],
            "close alone"
        );
        // At 60 m the close band is on its way out and the mid one in.
        let w = at(60.0, &mut last);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!((w[0].1 - 0.25).abs() < 1e-12, "the mid band rising: {w:?}");
        assert!(
            (w[1].1 - 0.75).abs() < 1e-12,
            "the close band falling: {w:?}"
        );
        assert_eq!(at(100.0, &mut last), [("crack_mid".to_owned(), 1.0)], "mid");
        assert_eq!(
            at(12.5, &mut last).len(),
            2,
            "very close and close share at 12.5 m"
        );
    }
}
