//! The HDR window and the voice budget (`docs/design/sound.md`, *The HDR window*): the
//! loudest sound still sounding sets the top of a window of `window_db`; a sound whose level
//! at the ear lies under the window's bottom is not played; once nothing loud sounds the top
//! falls by the window's height in `release_s`. A sound holds the top while it sounds, by its
//! envelope ([`Sample::level_db_at`]). At most [`MAX_VOICES`] sound at once: the quietest
//! layer of a burst is the one left out. Numbers only: the clock is handed in.

use std::sync::Arc;

use super::backend::MAX_VOICES;
use super::sample::Sample;

/// A window of 40 decibels that falls back in a second.
pub const WINDOW_DEFAULT_DB: f64 = 40.0;
/// The default release, seconds.
pub const RELEASE_DEFAULT_S: f64 = 1.0;

/// The HDR window over what sounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Hdr {
    window_db: f64,
    release_s: f64,
    /// The top of the window now, decibels at the ear; never above what sounded.
    top_db: f64,
    /// The clock when `top_db` was last moved.
    at_s: f64,
    /// What sounds: when it started on the clock, its level, and its envelope.
    sounding: Vec<Sounding>,
}

/// A sound that was played and still holds the window.
#[derive(Clone, Debug, PartialEq)]
struct Sounding {
    start_s: f64,
    level_db: f64,
    sample: Arc<Sample>,
}

impl Default for Hdr {
    fn default() -> Self {
        Hdr {
            window_db: WINDOW_DEFAULT_DB,
            release_s: RELEASE_DEFAULT_S,
            top_db: f64::NEG_INFINITY,
            at_s: 0.0,
            sounding: Vec::new(),
        }
    }
}

impl Hdr {
    /// The window's height, decibels (0 and above), and its release, seconds (above 0);
    /// what is not a number keeps what was.
    pub fn set(&mut self, window_db: f64, release_s: f64) {
        if window_db.is_finite() && window_db >= 0.0 {
            self.window_db = window_db;
        }
        if release_s.is_finite() && release_s > 0.0 {
            self.release_s = release_s.clamp(1e-3, 30.0);
        }
    }

    /// The window's height and release.
    pub fn window(&self) -> (f64, f64) {
        (self.window_db, self.release_s)
    }

    /// The top of the window at `now_s`, after what ended was let go and what could fall has
    /// fallen: the loudest sound sounding now, or the top of before falling by the window's
    /// height per release, whichever is higher.
    pub fn top_db_at(&mut self, now_s: f64) -> f64 {
        self.sounding
            .retain(|s| s.start_s + s.sample.duration_s() > now_s);
        let loudest = self
            .sounding
            .iter()
            .map(|s| s.level_db + s.sample.level_db_at(now_s - s.start_s))
            .fold(f64::NEG_INFINITY, f64::max);
        let fallen = if self.top_db.is_finite() && now_s > self.at_s {
            self.top_db - self.window_db / self.release_s * (now_s - self.at_s)
        } else {
            self.top_db
        };
        self.top_db = fallen.max(loudest);
        self.at_s = now_s;
        self.top_db
    }

    /// Whether a sound of `level_db` at the ear, starting at `when_s`, is inside the window:
    /// it is played when it is at or above the top (which it then becomes) or not more than
    /// the window's height under it. The clock is moved to `when_s`.
    pub fn admits(&mut self, level_db: f64, when_s: f64) -> bool {
        let top = self.top_db_at(when_s);
        if !level_db.is_finite() {
            return false;
        }
        if level_db >= top {
            self.top_db = level_db;
            self.at_s = when_s;
            return true;
        }
        level_db > top - self.window_db
    }

    /// How many voices sound at `when_s`: started by then and not ended.
    pub fn voices_at(&self, when_s: f64) -> usize {
        self.sounding
            .iter()
            .filter(|s| s.start_s <= when_s && when_s < s.start_s + s.sample.duration_s())
            .count()
    }

    /// A voice was played: `sample` from `when_s` at `level_db` (its loudest, as the event
    /// compares them). Beyond [`MAX_VOICES`] the quietest one sounding is let go.
    pub fn sounded(&mut self, when_s: f64, level_db: f64, sample: Arc<Sample>) {
        if self.sounding.len() >= MAX_VOICES
            && let Some(quietest) = self
                .sounding
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.level_db.total_cmp(&b.level_db))
                .map(|(i, _)| i)
            && self
                .sounding
                .get(quietest)
                .is_some_and(|q| q.level_db < level_db)
        {
            self.sounding.swap_remove(quietest);
        }
        self.sounding.push(Sounding {
            start_s: when_s,
            level_db,
            sample,
        });
    }

    /// Forgets everything that sounds: a new world, a restart.
    pub fn reset(&mut self) {
        self.sounding.clear();
        self.top_db = f64::NEG_INFINITY;
    }

    /// How many sounds hold the window now.
    pub fn len(&self) -> usize {
        self.sounding.len()
    }

    /// Whether nothing sounds.
    pub fn is_empty(&self) -> bool {
        self.sounding.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sample of `seconds` at a steady level.
    fn steady(name: &str, seconds: f64) -> Arc<Sample> {
        Arc::new(Sample::mono(
            name,
            1000,
            vec![0.5; (seconds * 1000.0) as usize],
        ))
    }

    #[test]
    fn the_loudest_sound_sets_the_top_and_the_window_culls_under_it() {
        let mut hdr = Hdr::default();
        assert_eq!(hdr.window(), (40.0, 1.0));
        // Nothing sounds: the first sound of all is let in, whatever its level, and the top
        // is it.
        assert!(hdr.admits(60.0, 0.0), "the first sound of all");
        assert!(hdr.admits(60.0, 0.0), "at the top: let in");
        assert!(!hdr.admits(19.0, 0.0), "41 dB under a step: culled");
        // A close shot at 160: the top jumps to it; a step 50 dB under is culled and a tail
        // 39 dB under is not.
        assert!(hdr.admits(160.0, 0.5));
        assert!(!hdr.admits(110.0, 0.5), "50 dB under: culled");
        assert!(hdr.admits(121.0, 0.5), "39 dB under: inside the window");
        // The shot (a tenth of a second) holds the top while it sounds.
        hdr.sounded(0.5, 160.0, steady("shot", 0.1));
        assert_eq!(hdr.voices_at(0.55), 1);
        assert!(!hdr.admits(110.0, 0.59), "while the shot sounds");
        // It ends at 0.6; the top was 160 at 0.59 and falls 40 dB a second: 151.6 at 0.8,
        // where the step is still culled, 149.6 at 0.85, where it comes back.
        assert!(!hdr.admits(110.0, 0.8));
        assert!(hdr.admits(110.0, 0.85), "let in after the release");
        // A narrower window lets the step back sooner: of 10 dB, at 0.5 the top is 140 and
        // 150 is in, 125 out.
        let mut hdr = Hdr::default();
        hdr.set(10.0, 1.0);
        assert!(hdr.admits(160.0, 0.0));
        hdr.sounded(0.0, 160.0, steady("shot", 0.1));
        assert!(hdr.admits(150.0, 0.5));
        assert!(!hdr.admits(125.0, 0.5));
        // A shorter release too: a quarter of a second, 160 dB a second.
        let mut hdr = Hdr::default();
        hdr.set(40.0, 0.25);
        assert!(hdr.admits(160.0, 0.0));
        hdr.sounded(0.0, 160.0, steady("shot", 0.1));
        assert!(hdr.admits(110.0, 0.6), "the top has fallen to 64");
        // A tail holds the top while it sounds, by its envelope: a 2 s tail at 152 that
        // falls 20 dB a second keeps a step 51 dB under it culled at half a second, where it
        // is 10 dB down, and lets it in at two seconds, where it is 40 dB down.
        let tail = Sample::mono(
            "tail",
            1000,
            (0..2000)
                .map(|i| 0.5 * 10f32.powf(-(i as f32) / 1000.0))
                .collect(),
        );
        assert!(
            (f64::from(tail.envelope[25]) + 10.0).abs() < 0.3,
            "{:?}",
            &tail.envelope[20..30]
        );
        let tail = Arc::new(tail);
        let mut hdr = Hdr::default();
        assert!(hdr.admits(152.0, 0.0));
        hdr.sounded(0.0, 152.0, tail);
        assert!(
            !hdr.admits(101.0, 0.5),
            "the tail is 10 dB down: the top 142"
        );
        assert!(
            hdr.admits(101.0, 2.0),
            "the tail is 40 dB down: the top 112"
        );
        // What is not a number is not admitted, and sets nothing.
        let mut hdr = Hdr::default();
        assert!(!hdr.admits(f64::NAN, 0.0));
        assert_eq!(hdr.top_db_at(0.0), f64::NEG_INFINITY);
        hdr.set(f64::NAN, f64::NAN);
        assert_eq!(hdr.window(), (40.0, 1.0));
        hdr.set(60.0, 0.5);
        assert_eq!(hdr.window(), (60.0, 0.5));
    }

    #[test]
    fn the_budget_keeps_the_loudest_and_lets_the_quietest_go() {
        let mut hdr = Hdr::default();
        for i in 0..MAX_VOICES {
            hdr.sounded(0.0, 100.0 - i as f64, steady("v", 1.0));
        }
        assert_eq!(hdr.len(), MAX_VOICES);
        // A voice quieter than everything sounding is not let in by the caller; one louder
        // than the quietest sounding takes its place.
        hdr.sounded(0.5, 150.0, steady("loud", 1.0));
        assert_eq!(hdr.len(), MAX_VOICES, "the quietest made way");
        assert_eq!(hdr.voices_at(0.5), MAX_VOICES);
        assert_eq!(hdr.voices_at(2.0), 0, "all ended");
        assert_eq!(hdr.top_db_at(2.0), f64::NEG_INFINITY);
        hdr.reset();
        assert!(hdr.is_empty());
        assert_eq!(hdr.len(), 0);
    }
}
