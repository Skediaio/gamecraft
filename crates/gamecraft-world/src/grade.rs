//! The grade limit of a balanced road profile (`road.flatten.max_grade`): the profile under
//! the limit that differs least from the window mean of the ground (`crate::flatten`, *A
//! balanced profile*).
//!
//! **The nearest profile.** Of all the profiles whose rise or fall between two consecutive
//! stations is at most the grade times the distance between them, the one with the least sum
//! of squared differences from the window mean is taken. So where the mean already keeps the
//! grade the profile is the mean, to the bit; a hill the mean climbs too steeply is cut at the
//! top and filled on its flanks, the same on both sides. The profile starts at the ground's
//! height at the first station, so a road over a hill keeps its flats; only where the limit
//! holds every step (a road that climbs or falls at the grade from end to end, touching the
//! ground nowhere) is the whole profile lifted into the middle of the ground, cutting what it
//! fills.
//!
//! **How it is found.** The profile is written as its increments between stations, which the
//! limit keeps in a box each, and the sum of squares is least when no increment can move on
//! its own: a convex problem with a box, where moving one increment at a time to where it
//! does the least harm ends at the one answer. Moving an increment shifts everything after it,
//! which is why a hill's correction would creep along a long road one station per sweep; so a
//! sweep also shifts whole stretches between two increments, long ones first, and a few sweeps
//! reach the answer (the profile stops when a sweep moves nothing). Every step is `+`, `-`,
//! `*` and `/` in a fixed order, on every platform the same bits.

use crate::limits::{ROAD_GRADE_CYCLE_MOVE_M, ROAD_GRADE_CYCLES_MAX};

/// A profile brought under `grade`: `m` is a height per station and `s` the station's metres
/// along the road (each further than the one before). A profile of fewer than two stations, a
/// grade that is not finite or not above 0, or stations that do not match is given back as it
/// is.
pub(crate) fn limit_grade(m: &[f64], s: &[f64], grade: f64) -> Vec<f64> {
    let n = m.len();
    if n < 2 || s.len() != n || !(grade.is_finite() && grade > 0.0) {
        return m.to_vec();
    }
    let nf = n as f64;
    // The most each increment between two consecutive stations may be, and the increments
    // themselves, each brought within it.
    let bound = |i: usize| -> f64 {
        match (s.get(i), s.get(i + 1)) {
            (Some(&s0), Some(&s1)) => grade * (s1 - s0).max(0.0),
            _ => 0.0,
        }
    };
    // Whether the limit had to hold any increment back.
    let mut held = false;
    let mut inc: Vec<f64> = Vec::with_capacity(n.saturating_sub(1));
    for i in 0..n.saturating_sub(1) {
        let raw = match (m.get(i), m.get(i + 1)) {
            (Some(&a), Some(&b)) => b - a,
            _ => 0.0,
        };
        let d = raw.clamp(-bound(i), bound(i));
        held |= d != raw;
        inc.push(d);
    }
    // base[i]: the sum over the stations from i of (m[0] - m[k]).
    let mut base = vec![0.0; n + 1];
    for i in (0..n).rev() {
        let next = base.get(i + 1).copied().unwrap_or(0.0);
        let m0 = m.first().copied().unwrap_or(0.0);
        let mk = m.get(i).copied().unwrap_or(0.0);
        if let Some(b) = base.get_mut(i) {
            *b = next + (m0 - mk);
        }
    }
    let mut sums = Sums::new(n.saturating_sub(1));
    for (i, &d) in inc.iter().enumerate() {
        sums.add(i, d, nf - i as f64 - 1.0);
    }
    // The sum over the stations from i of (p[k] - m[k]).
    let suffix = |sums: &Sums, i: usize| -> f64 {
        base.get(i).copied().unwrap_or(0.0)
            + (nf - i as f64) * sums.prefix(i.checked_sub(1))
            + (sums.total_weighted() - sums.prefix_weighted(i.checked_sub(1)))
    };
    // The sum over the stations i..j of (p[k] - m[k]).
    let block_sum = |sums: &Sums, i: usize, j: usize| -> f64 {
        let p_lo = sums.prefix(i.checked_sub(1));
        let p_hi = sums.prefix(j.checked_sub(1));
        (base.get(i).copied().unwrap_or(0.0) - base.get(j).copied().unwrap_or(0.0))
            + (j - i) as f64 * p_lo
            + (sums.prefix_weighted(j.checked_sub(1)) - sums.prefix_weighted(i.checked_sub(1)))
            - (nf - j as f64) * (p_hi - p_lo)
    };
    let shift = |sums: &mut Sums, inc: &mut [f64], i: usize, delta: f64| {
        if let Some(d) = inc.get_mut(i) {
            *d += delta;
            sums.add(i, delta, nf - i as f64 - 1.0);
        }
    };
    let single = |sums: &mut Sums, inc: &mut [f64], i: usize| -> f64 {
        let Some(&d) = inc.get(i) else { return 0.0 };
        let count = nf - i as f64 - 1.0;
        let tail = suffix(sums, i + 1);
        let b = bound(i);
        let (lo, hi) = (-b - d, b - d);
        let delta = if count.is_finite() && count > 0.0 && lo <= hi {
            (-tail / count).clamp(lo, hi)
        } else {
            0.0
        };
        // A move of less than a nanometre is no move: a profile that keeps the grade from
        // the start is left as it came, to the bit.
        if delta.abs() < ROAD_GRADE_CYCLE_MOVE_M {
            return 0.0;
        }
        shift(sums, inc, i, delta);
        delta.abs()
    };
    let stretch = |sums: &mut Sums, inc: &mut [f64], i: usize, j: usize| -> f64 {
        // The stations i..j, with the increments into the first and out of the last one.
        if i == 0 || j >= n {
            return 0.0;
        }
        let (Some(&d_in), Some(&d_out)) = (inc.get(i - 1), inc.get(j - 1)) else {
            return 0.0;
        };
        let (b_in, b_out) = (bound(i - 1), bound(j - 1));
        let lo = (-b_in - d_in).max(d_out - b_out);
        let hi = (b_in - d_in).min(d_out + b_out);
        if lo > hi {
            return 0.0;
        }
        let delta = (-block_sum(sums, i, j) / (j - i) as f64).clamp(lo, hi);
        if delta.abs() < ROAD_GRADE_CYCLE_MOVE_M {
            return 0.0;
        }
        shift(sums, inc, i - 1, delta);
        shift(sums, inc, j - 1, -delta);
        delta.abs()
    };
    // Stretches of half the profile, then a quarter, and so on down to one station.
    let mut sizes: Vec<usize> = Vec::new();
    let mut size = n / 2;
    while size >= 1 {
        sizes.push(size);
        size /= 2;
    }
    let last = n.saturating_sub(1);
    let mut moved_ever = false;
    for _ in 0..ROAD_GRADE_CYCLES_MAX {
        let mut moved = 0.0f64;
        for &size in &sizes {
            let mut i = 1;
            while i < last {
                let j = (i + size).min(last);
                moved += stretch(&mut sums, &mut inc, i, j);
                i += size;
            }
        }
        for i in 0..last {
            moved += single(&mut sums, &mut inc, i);
        }
        for i in (0..last).rev() {
            moved += single(&mut sums, &mut inc, i);
        }
        moved_ever |= moved > 0.0;
        if !moved.is_finite() || moved <= ROAD_GRADE_CYCLE_MOVE_M {
            break;
        }
    }
    // A profile the limit holds at every step, from the first station to the last, touches
    // the ground nowhere: it is lifted into the middle of the ground, so that it cuts what it
    // fills. A profile that reaches the ground anywhere keeps it (a hill is cut at the top and
    // filled on its flanks, its flats untouched).
    let lift = if held && (0..last).all(|i| inc.get(i).copied().unwrap_or(0.0).abs() == bound(i)) {
        let Some(&base0) = base.first() else {
            return m.to_vec();
        };
        -(base0 + sums.total_weighted()) / nf
    } else {
        0.0
    };
    // A profile that kept the grade from the start is given back as it came, to the bit.
    if !held && !moved_ever {
        return m.to_vec();
    }
    let mut p = Vec::with_capacity(n);
    let mut h = m.first().copied().unwrap_or(0.0) + lift;
    p.push(h);
    for &d in inc.iter().take(n.saturating_sub(1)) {
        h += d;
        p.push(h);
    }
    p
}

/// Running sums over the increments: of the increments up to a position, and of the
/// increments times their weight (a Fenwick tree for each, so a change and a sum are both
/// logarithmic).
struct Sums {
    plain: Vec<f64>,
    weighted: Vec<f64>,
}

impl Sums {
    fn new(n: usize) -> Sums {
        Sums {
            plain: vec![0.0; n.saturating_add(1)],
            weighted: vec![0.0; n.saturating_add(1)],
        }
    }

    /// Adds `delta` to the increment at `i`.
    fn add(&mut self, i: usize, delta: f64, weight: f64) {
        let mut k = i.saturating_add(1);
        while let Some(slot) = self.plain.get_mut(k) {
            *slot += delta;
            k += k.isolate_lowest_one();
        }
        let mut k = i.saturating_add(1);
        while let Some(slot) = self.weighted.get_mut(k) {
            *slot += delta * weight;
            k += k.isolate_lowest_one();
        }
    }

    /// The sum of the increments up to `i` (none when `i` is `None`).
    fn prefix(&self, upto: Option<usize>) -> f64 {
        let mut k = upto.map_or(0, |i| i.saturating_add(1));
        let mut sum = 0.0;
        while k > 0 {
            if let Some(v) = self.plain.get(k) {
                sum += v;
            } else {
                break;
            }
            k -= k.isolate_lowest_one();
        }
        sum
    }

    fn prefix_weighted(&self, upto: Option<usize>) -> f64 {
        let mut k = upto.map_or(0, |i| i.saturating_add(1));
        let mut sum = 0.0;
        while k > 0 {
            if let Some(v) = self.weighted.get(k) {
                sum += v;
            } else {
                break;
            }
            k -= k.isolate_lowest_one();
        }
        sum
    }

    fn total_weighted(&self) -> f64 {
        self.prefix_weighted(self.weighted.len().checked_sub(2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;

    fn stations(n: usize) -> Vec<f64> {
        (0..n).map(|i| i as f64 * 4.0).collect()
    }

    fn grade_of(p: &[f64], s: &[f64]) -> f64 {
        (1..p.len())
            .map(|i| (p[i] - p[i - 1]).abs() / (s[i] - s[i - 1]))
            .fold(0.0, f64::max)
    }

    /// Near enough after the cycles: the moves shrink with each cycle, and what is left is
    /// micrometres.
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn a_profile_within_the_grade_is_given_back_untouched() {
        let m = [0.0, 0.1, 0.3, 0.2, 0.0, -0.3];
        let s = stations(m.len());
        assert_eq!(limit_grade(&m, &s, 0.08), m);
        // One just over it is brought under it, nearer than clamping the step would be.
        let m = [0.0, 0.1, 0.3, 0.2, -0.5, -0.5];
        let p = limit_grade(&m, &s, 0.08);
        assert!(grade_of(&p, &s) <= 0.08 + 1e-12, "{p:?}");
        let clamped = [0.0, 0.1, 0.3, 0.2, -0.12, -0.5];
        let err = |q: &[f64]| m.iter().zip(q).map(|(g, v)| (g - v) * (g - v)).sum::<f64>();
        assert!(err(&p) < err(&clamped), "{p:?}");
    }

    #[test]
    fn a_hill_is_cut_at_the_top_and_filled_on_its_flanks_the_same_both_sides() {
        // A dome of 12 m over 120 m (31 percent at its foot), 240 m from each end of a 480 m
        // road: its flanks are too steep for 8 percent.
        let n = 121;
        let s = stations(n);
        let m: Vec<f64> = (0..n)
            .map(|i| {
                let x = i as f64 * 4.0;
                if (180.0..=300.0).contains(&x) {
                    12.0 * (1.0 - (2.0 * core::f64::consts::PI * (x - 180.0) / 120.0).pcos()) / 2.0
                } else {
                    0.0
                }
            })
            .collect();
        let p = limit_grade(&m, &s, 0.08);
        assert!(grade_of(&p, &s) <= 0.08 + 1e-12);
        // Symmetric round the top, and the flats kept.
        for i in 0..n {
            assert!(
                close(p[i], p[n - 1 - i]),
                "{i}: {} against {}",
                p[i],
                p[n - 1 - i]
            );
        }
        for (i, &h) in p.iter().enumerate() {
            let x = i as f64 * 4.0;
            if x < 120.0 || x > 360.0 {
                assert!(close(h, m[i]), "{x}: {h}");
            }
        }
        // The top is cut to a ramp of the grade, 7.59 m at the crest; the flanks are filled.
        assert!((p[60] - 7.588_085).abs() < 1e-6, "{}", p[60]);
        assert!(p[60] < m[60], "the top is cut");
        assert!(p[45] > m[45] && p[75] > m[75], "the flanks are filled");
        // Cut and fill balance over the road.
        let cut: f64 = m.iter().zip(&p).map(|(g, q)| (g - q).max(0.0)).sum();
        let fill: f64 = m.iter().zip(&p).map(|(g, q)| (q - g).max(0.0)).sum();
        assert!(
            (0.8..=1.25).contains(&(cut / fill)),
            "cut {cut} fill {fill}"
        );
    }

    /// The window mean of `v`, as a road's balanced profile takes it first: `half` stations
    /// round each one, the ground mirrored beyond the ends.
    fn window_mean(v: &[f64], half: usize) -> Vec<f64> {
        let last = v.len().saturating_sub(1);
        let at = |k: isize| -> f64 {
            let inside = |k: isize| usize::try_from(k.max(0)).unwrap_or(0).min(last);
            if k < 0 {
                2.0 * v[0] - v[inside(-k)]
            } else if k > last as isize {
                2.0 * v[last] - v[inside(2 * last as isize - k)]
            } else {
                v[k as usize]
            }
        };
        (0..v.len())
            .map(|i| {
                let mut sum = 0.0;
                for d in -(half as isize)..=(half as isize) {
                    sum += at(i as isize + d);
                }
                sum / (2 * half + 1) as f64
            })
            .collect()
    }

    #[test]
    fn a_slope_steeper_than_the_grade_is_cut_as_much_as_filled() {
        // A road of 80 m on a slope of 20 degrees: every step is held at the limit, and the
        // ramp is lifted into the middle of the ground, so it cuts what it fills. The lift is
        // the mean of what the ramp at the ground's foot is off the ground.
        let s = stations(21);
        let step = 4.0 * 0.363_970_234;
        let m: Vec<f64> = (0..21).map(|i| i as f64 * step).collect();
        let p = limit_grade(&m, &s, 0.08);
        assert!(grade_of(&p, &s) <= 0.08 + 1e-12, "{p:?}");
        let lift = -(0.32 - step) * 210.0 / 21.0;
        assert!(close(p[0], m[0] + lift), "{} {lift}", p[0]);
        for i in 1..21 {
            assert!((p[i] - p[i - 1] - 0.32).abs() < 1e-9, "{i}: {p:?}");
        }
        let off: f64 = p.iter().zip(&m).map(|(a, b)| a - b).sum();
        assert!(off.abs() < 1e-6, "{off}");
        // Down it falls at the grade, cut and filled the same.
        let down: Vec<f64> = m.iter().rev().copied().collect();
        let p = limit_grade(&down, &s, 0.08);
        for i in 1..21 {
            assert!((p[i - 1] - p[i] - 0.32).abs() < 1e-9, "{i}: {p:?}");
        }
        assert!(close(p[20], down[20] + lift), "{p:?}");
    }

    #[test]
    fn a_spike_is_cut_by_a_ramp_that_leaves_the_ground_and_returns_to_it() {
        // A spike of 10 m on a flat: cut to a ramp of the grade, up over three stations and
        // down again, the flats beyond untouched. Nothing is lifted: the ramp reaches the
        // ground.
        let s = stations(8);
        let p = limit_grade(&[0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 0.0], &s, 0.08);
        let want = [0.0, 0.32, 0.64, 0.96, 0.64, 0.32, 0.0, 0.0];
        for (a, b) in p.iter().zip(want) {
            assert!(close(*a, b), "{p:?}");
        }
    }

    #[test]
    fn short_and_odd_inputs_are_given_back() {
        let s = stations(3);
        assert_eq!(limit_grade(&[5.0], &[0.0], 0.08), vec![5.0]);
        assert_eq!(limit_grade(&[0.0, 1.0], &s, 0.08), vec![0.0, 1.0]);
        assert_eq!(
            limit_grade(&[0.0, 1.0, 2.0], &s, f64::NAN),
            vec![0.0, 1.0, 2.0]
        );
        assert_eq!(limit_grade(&[0.0, 1.0, 2.0], &s, 0.0), vec![0.0, 1.0, 2.0]);
    }

    #[test]
    fn a_rough_slope_runs_from_the_grade_up_to_the_grade_down() {
        // A road of 2.4 km over rough ground far steeper than the grade, as a road reads it:
        // the window mean first. The profile keeps to the grade, and is near the ground:
        // within a thousandth of the sum of squares a far slower solver finds.
        let n = 601;
        let s = stations(n);
        let g: Vec<f64> = (0..n)
            .map(|i| {
                let x = i as f64 * 4.0;
                30.0 * (x / 40.0).psin() + 20.0 * (x / 13.0).psin()
            })
            .collect();
        let m = window_mean(&g, 12);
        let p = limit_grade(&m, &s, 0.08);
        assert!(grade_of(&p, &s) <= 0.08 + 1e-12);
        let err: f64 = m.iter().zip(&p).map(|(g, q)| (g - q) * (g - q)).sum();
        assert!(err < 106_910.0, "{err}");
    }

    #[test]
    fn the_sums_match_plain_sums() {
        let mut sums = Sums::new(5);
        for i in 0..5 {
            sums.add(i, i as f64, 5.0 - i as f64);
        }
        sums.add(2, 10.0, 3.0);
        let inc = [0.0, 1.0, 12.0, 3.0, 4.0];
        for upto in 0..5 {
            let plain: f64 = inc[..=upto].iter().sum();
            let weighted: f64 = inc[..=upto]
                .iter()
                .enumerate()
                .map(|(i, v)| v * (5.0 - i as f64))
                .sum();
            assert!(close(sums.prefix(Some(upto)), plain));
            assert!(close(sums.prefix_weighted(Some(upto)), weighted));
        }
        assert_eq!(sums.prefix(None), 0.0);
    }
}
