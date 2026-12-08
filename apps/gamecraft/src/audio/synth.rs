//! The window's own samples: what a pack without samples sounds like
//! (`docs/design/sound.md`, *The samples a pack gives*). Made from noise and sines at load,
//! the same on every run: a blast is a thump with a burst, a crack a short N-wave with a
//! hiss, a flyby a hiss that swells and goes, a step a click, an impact a thud, a splash a
//! plop under a spray. Short and plain, so a play test hears where a sound comes from and
//! when, until a pack gives the real thing.

use super::sample::Sample;

/// The rate the window makes its samples at, hertz.
pub const RATE_HZ: u32 = 48_000;

/// A white noise source that is the same on every run (xorshift64*, seeded once).
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        let bits = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((bits >> 40) as f32 / 8_388_607.5) - 1.0
    }
}

/// A one-pole low-pass filter: it follows its input as far as its cutoff lets it.
struct LowPass {
    y: f32,
}

impl LowPass {
    fn feed(&mut self, x: f32, cutoff_hz: f64) -> f32 {
        let a = 1.0 - (-2.0 * std::f64::consts::PI * cutoff_hz / f64::from(RATE_HZ)).exp();
        self.y += (x - self.y) * a as f32;
        self.y
    }
}

/// `seconds` of the sample `frame` makes of the time `t` and a noise source, brought to a
/// peak of `peak`.
fn render(
    name: &str,
    seconds: f64,
    peak: f32,
    mut frame: impl FnMut(f64, &mut Noise) -> f32,
) -> Sample {
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
    let mut data: Vec<f32> = (0..(seconds * f64::from(RATE_HZ)) as usize)
        .map(|i| frame(i as f64 / f64::from(RATE_HZ), &mut noise))
        .collect();
    let loudest = data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if loudest > 0.0 {
        let scale = peak / loudest;
        for v in &mut data {
            *v *= scale;
        }
    }
    Sample::mono(name, RATE_HZ, data)
}

/// The muzzle report of a shot: a burst of noise that opens wide and shuts, over a thump
/// that falls from 120 to 40 Hz. 1.2 s.
pub fn blast() -> Sample {
    let mut body = LowPass { y: 0.0 };
    let mut thump = LowPass { y: 0.0 };
    let mut phase = 0.0f64;
    render("synth:blast", 1.2, 0.95, |t, noise| {
        let burst = body.feed(noise.next(), 150.0 + 3000.0 * (-t * 6.0).exp());
        let hz = 40.0 + 80.0 * (-t * 10.0).exp();
        phase += 2.0 * std::f64::consts::PI * hz / f64::from(RATE_HZ);
        let sine = phase.sin() as f32;
        let thump_v = thump.feed(sine, 400.0) * (-t * 9.0).exp() as f32;
        let onset = if t < 0.004 { noise.next() * 0.8 } else { 0.0 };
        thump_v * 1.2 + burst * (-t * 3.5).exp() as f32 * 0.7 + onset
    })
}

/// The crack of a supersonic round: an N-wave, one cycle of 1.4 kHz with a sharp front,
/// over a short hiss. 90 ms.
pub fn crack() -> Sample {
    let mut hiss = LowPass { y: 0.0 };
    render("synth:crack", 0.09, 0.95, |t, noise| {
        let n = if t < 0.0008 {
            (t / 0.0008) as f32
        } else {
            (-(t - 0.0008) * 2500.0).exp() as f32
        };
        let wave = (2.0 * std::f64::consts::PI * 1400.0 * t).sin() as f32 * n;
        wave + hiss.feed(noise.next(), 6000.0) * (-t * 45.0).exp() as f32 * 0.25
    })
}

/// The flyby of a round passing: a hiss of noise through a filter that opens as it comes
/// and shuts as it goes, a snap at its nearest. 250 ms, loudest in the middle.
pub fn flyby() -> Sample {
    let mut hiss = LowPass { y: 0.0 };
    let mut snap = LowPass { y: 0.0 };
    render("synth:flyby", 0.25, 0.8, |t, noise| {
        // Nearest at 120 ms: the Doppler shift of what goes by, as a cutoff that falls.
        let near = (t - 0.12).abs();
        let cutoff = 7000.0 * (-near * 25.0).exp() + 900.0;
        let swell = (-near * 28.0).exp();
        let hiss_v = hiss.feed(noise.next(), cutoff) * swell as f32;
        let snap_v = if (0.118..0.124).contains(&t) {
            snap.feed(noise.next(), 3000.0) * 1.5
        } else {
            0.0
        };
        hiss_v + snap_v
    })
}

/// A step: a click of noise through a closed filter. 80 ms.
pub fn step() -> Sample {
    let mut body = LowPass { y: 0.0 };
    render("synth:step", 0.08, 0.5, |t, noise| {
        body.feed(noise.next(), 1800.0) * (-t * 55.0).exp() as f32
    })
}

/// An impact: a thud under a click. 200 ms.
pub fn impact() -> Sample {
    let mut thud = LowPass { y: 0.0 };
    let mut click = LowPass { y: 0.0 };
    let mut phase = 0.0f64;
    render("synth:impact", 0.2, 0.8, |t, noise| {
        let hz = 60.0 + 140.0 * (-t * 20.0).exp();
        phase += 2.0 * std::f64::consts::PI * hz / f64::from(RATE_HZ);
        let thud_v = thud.feed(phase.sin() as f32, 500.0) * (-t * 18.0).exp() as f32;
        let click_v = click.feed(noise.next(), 2500.0) * (-t * 120.0).exp() as f32;
        thud_v + click_v * 0.5
    })
}

/// A splash: a plop that falls from 300 to 80 Hz under a burst of noise through a filter
/// that opens wide and shuts, as water closes over what went in. 350 ms.
pub fn splash() -> Sample {
    let mut plop = LowPass { y: 0.0 };
    let mut spray = LowPass { y: 0.0 };
    let mut phase = 0.0f64;
    render("synth:splash", 0.35, 0.85, |t, noise| {
        let hz = 80.0 + 220.0 * (-t * 18.0).exp();
        phase += 2.0 * std::f64::consts::PI * hz / f64::from(RATE_HZ);
        let plop_v = plop.feed(phase.sin() as f32, 600.0) * (-t * 9.0).exp() as f32;
        // The spray: noise through a filter that is open for the first 40 ms and shuts.
        let cutoff = 1200.0 + 6000.0 * (-t * 35.0).exp();
        let spray_v = spray.feed(noise.next(), cutoff) * (-t * 14.0).exp() as f32;
        plop_v + spray_v * 0.6
    })
}

/// A hand bell's ring: three partials of a small bronze bell (the hum, the prime and the
/// tierce, not in a whole-number ratio) that die away at their own rates. 1.2 s.
pub fn chime() -> Sample {
    // The partials of a small bell: 1, 2.76 and 5.4 of the prime (a nominal 1.2 kHz), each
    // with its own decay, the higher the faster, as a struck bell's do.
    const PRIME_HZ: f64 = 1200.0;
    const PARTIALS: [(f64, f64); 3] = [(1.0, 2.4), (2.76, 4.0), (5.4, 7.0)];
    let mut phases = [0.0f64; 3];
    render("synth:chime", 1.2, 0.8, |t, _| {
        let mut v = 0.0f32;
        for ((ratio, decay), phase) in PARTIALS.iter().zip(phases.iter_mut()) {
            *phase += 2.0 * std::f64::consts::PI * PRIME_HZ * ratio / f64::from(RATE_HZ);
            v += (phase.sin() as f32) * (-t * decay).exp() as f32;
        }
        v
    })
}

/// What comes back from a wall of a bell's ring: the same partials, duller (the high ones
/// faint), over in a third of a second. 0.3 s.
pub fn echo() -> Sample {
    const PRIME_HZ: f64 = 900.0;
    const PARTIALS: [(f64, f64); 3] = [(1.0, 10.0), (2.76, 16.0), (5.4, 30.0)];
    let mut phases = [0.0f64; 3];
    render("synth:echo", 0.3, 0.6, |t, _| {
        let mut v = 0.0f32;
        for (i, ((ratio, decay), phase)) in PARTIALS.iter().zip(phases.iter_mut()).enumerate() {
            *phase += 2.0 * std::f64::consts::PI * PRIME_HZ * ratio / f64::from(RATE_HZ);
            let faint = if i == 0 { 1.0 } else { 0.4 };
            v += (phase.sin() as f32) * (-t * decay).exp() as f32 * faint;
        }
        v
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_samples_are_short_loud_and_the_same_twice() {
        let a = blast();
        let b = blast();
        assert_eq!(a, b, "made the same way");
        assert_eq!(a.name, "synth:blast");
        assert_eq!(a.rate_hz, RATE_HZ);
        assert_eq!(a.channels.len(), 1);
        assert!((a.duration_s() - 1.2).abs() < 1e-9);
        for s in [
            a,
            crack(),
            flyby(),
            step(),
            impact(),
            chime(),
            echo(),
            splash(),
        ] {
            let loudest = s.channels[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(loudest > 0.45 && loudest <= 0.96, "{}: {loudest}", s.name);
            assert!(s.channels[0].iter().all(|v| v.is_finite()));
        }
        // A chime rings over a second, an echo is over in a third; both the same twice.
        assert!((chime().duration_s() - 1.2).abs() < 1e-9);
        assert_eq!(chime(), chime());
        assert!((echo().duration_s() - 0.3).abs() < 1e-9);
        // A splash takes a third of a second, the same twice.
        assert!((splash().duration_s() - 0.35).abs() < 1e-9);
        assert_eq!(splash(), splash());
        // The crack is over in a tenth of a second, a step in less; a flyby in a quarter.
        assert!(crack().duration_s() < 0.1);
        assert!((flyby().duration_s() - 0.25).abs() < 1e-9);
        assert!(step().duration_s() < 0.1);
        // A blast starts loud and dies away: its last quarter is nearly silent.
        let tail = &blast().channels[0][BLAST_TAIL..];
        assert!(tail.iter().all(|v| v.abs() < 0.02));
    }

    const BLAST_TAIL: usize = 43_200;
}
