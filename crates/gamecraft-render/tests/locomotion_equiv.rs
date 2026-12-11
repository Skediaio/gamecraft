//! The locomotion graph against the graph as it was code (`docs/design/state-machines.md`,
//! *The built-in graph*): a recorded sequence of motions through the evaluator, to the bit
//! against a fixture the old code path of `locomotion.rs` wrote before it was removed. Every
//! step names the state, what it blends and the shares, the rate, the clock, the crossfade,
//! and a digest of the palette and of the head's top: the picture, not only the state. Pure
//! maths: no GPU, nothing drawn.
//!
//! To record the fixture again (when the graph changes on purpose): run this test with
//! `GAMECRAFT_DUMP_FIXTURE=1` and `--nocapture`, and keep its output as
//! `tests/fixtures/locomotion_graph.txt`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{clip_infos, locomotion_clips, stance_clips};
use gamecraft_render::locomotion::{ClipInfo, LocomotionClips, LocomotionPose, LocomotionState};
use gamecraft_render::pose::{Motion, Skeleton};

const DT_TEST: f64 = 1.0 / 60.0;

/// The recorded motions: every state of the built-in graph and every threshold, each held
/// long enough for its crossfade to end (and some not), then what a frame may hold that is
/// not a number.
fn sequence() -> Vec<Motion> {
    struct Seq(Vec<Motion>);
    impl Seq {
        #[allow(clippy::too_many_arguments)]
        fn hold(
            &mut self,
            speed: f32,
            dir: f32,
            turn: f32,
            upright: f32,
            grounded: bool,
            run: bool,
            n: usize,
        ) {
            for _ in 0..n {
                self.0.push(Motion {
                    speed_mps: speed,
                    move_dir_deg: dir,
                    turn_rate_deg: turn,
                    upright,
                    grounded,
                    run,
                    ..Motion::default()
                });
            }
        }
        fn odd(&mut self, motion: Motion) {
            self.0.push(motion);
        }
    }
    let mut out = Seq(Vec::new());
    let hold = |out: &mut Seq, a: f32, b: f32, c: f32, d: f32, e: bool, f: bool, n: usize| {
        out.hold(a, b, c, d, e, f, n);
    };

    // Still, then walking ahead, strafing left, back and to the right (the variants).
    hold(&mut out, 0.0, 0.0, 0.0, 1.0, true, false, 30);
    hold(&mut out, 1.6, 0.0, 0.0, 1.0, true, false, 40);
    hold(&mut out, 1.6, 60.0, 0.0, 1.0, true, false, 30);
    hold(&mut out, 1.6, -135.0, 0.0, 1.0, true, false, 30);
    // Running, then the same speed without the run flag: the walk at its clamped rate.
    hold(&mut out, 4.4, 0.0, 0.0, 1.0, true, true, 40);
    hold(&mut out, 4.4, 0.0, 0.0, 1.0, true, false, 30);
    hold(&mut out, 0.3, 0.0, 0.0, 1.0, true, false, 30);
    // Turning in place: fast, then under the rate it took to start (it goes on), then under
    // the rate it stops at; the other way; then moving while turning (no turn in place).
    hold(&mut out, 0.0, 0.0, 120.0, 1.0, true, false, 20);
    hold(&mut out, 0.0, 0.0, 45.0, 1.0, true, false, 20);
    hold(&mut out, 0.0, 0.0, 20.0, 1.0, true, false, 20);
    hold(&mut out, 0.0, 0.0, -90.0, 1.0, true, false, 20);
    hold(&mut out, 1.2, 0.0, 200.0, 1.0, true, false, 20);
    // The bands: crouched still and walking, prone still and crawling, between the notches,
    // and running asked for while crouched (a walk).
    hold(&mut out, 0.0, 0.0, 0.0, 0.55, true, false, 30);
    hold(&mut out, 1.1, 0.0, 0.0, 0.55, true, false, 40);
    hold(&mut out, 2.0, 0.0, 0.0, 0.55, true, true, 20);
    hold(&mut out, 0.0, 0.0, 0.0, 0.2, true, false, 30);
    hold(&mut out, 0.4, 45.0, 0.0, 0.2, true, false, 40);
    hold(&mut out, 0.8, 0.0, 0.0, 0.5, true, false, 20);
    hold(&mut out, 0.8, 0.0, 0.0, 0.6, true, false, 20);
    hold(&mut out, 0.8, 0.0, 0.0, 0.3, true, false, 20);
    // A turn in place while crouched: none, there are no clips for it.
    hold(&mut out, 0.0, 0.0, 100.0, 0.55, true, false, 20);
    // Off the ground and back: the jump, the landing, walking on before the landing ends,
    // off again before the landing ends.
    hold(&mut out, 0.0, 0.0, 0.0, 1.0, false, false, 12);
    hold(&mut out, 0.0, 0.0, 0.0, 1.0, true, false, 6);
    hold(&mut out, 1.0, 0.0, 0.0, 1.0, true, false, 30);
    hold(&mut out, 0.0, 0.0, 0.0, 1.0, false, false, 5);
    hold(&mut out, 0.0, 0.0, 0.0, 0.55, true, false, 10);
    // Not numbers and no step: nothing changes that a number would not.
    hold(&mut out, 0.0, 0.0, 0.0, 1.0, true, false, 3);
    out.odd(Motion {
        upright: f32::NAN,
        speed_mps: f32::INFINITY,
        move_dir_deg: f32::NAN,
        turn_rate_deg: f32::NEG_INFINITY,
        ..Motion::default()
    });
    out.odd(Motion {
        lean: f32::NAN,
        grounded: true,
        ..Motion::default()
    });
    hold(&mut out, 0.0, 0.0, 0.0, 1.0, true, false, 20);
    // A still character turning exactly at the thresholds, both sides of each.
    hold(&mut out, 0.0, 0.0, 60.0, 1.0, true, false, 10);
    hold(&mut out, 0.0, 0.0, 61.0, 1.0, true, false, 10);
    hold(&mut out, 0.0, 0.0, 30.0, 1.0, true, false, 10);
    hold(&mut out, 0.0, 0.0, 29.0, 1.0, true, false, 10);
    hold(&mut out, 0.049, 0.0, 0.0, 1.0, true, false, 10);
    hold(&mut out, 0.051, 0.0, 0.0, 1.0, true, false, 10);
    out.0
}

/// FNV-1a over 32-bit words, for the digests.
fn mix(hash: u64, words: impl IntoIterator<Item = u32>) -> u64 {
    words.into_iter().fold(hash, |h, w| {
        (0..4).fold(h, |h, k| {
            (h ^ (w >> (8 * k)) as u64).wrapping_mul(0x100000001b3)
        })
    })
}

/// One line per step: the state, what it blends, and the picture's digest.
fn lines() -> String {
    let sk: Skeleton = common::skeleton();
    let clips = locomotion_clips();
    let info: Vec<(String, ClipInfo)> = clip_infos(&clips)
        .into_iter()
        .map(|(name, said)| {
            (
                name,
                ClipInfo {
                    speed_mps: said.speed_mps,
                    looped: said.looped,
                    ..ClipInfo::default()
                },
            )
        })
        .collect();
    let set =
        LocomotionClips::from_clips(&sk, &stance_clips(&sk.rig, &common::clips()), &clips, &info);
    assert!(set.sentences().is_empty(), "{:?}", set.sentences());
    let mut locomotion = LocomotionState::default();
    let mut out = String::new();
    for (k, motion) in sequence().into_iter().enumerate() {
        let dt = if k % 7 == 3 { 0.0 } else { DT_TEST };
        let pose: LocomotionPose = locomotion.step(&set, &sk, &motion, dt);
        let weights: Vec<String> = pose
            .weights
            .iter()
            .map(|w| {
                let name = set.clip_name(w.source).unwrap_or("stance");
                format!("{name}:{:08x}", w.weight.to_bits())
            })
            .collect();
        let palette: Vec<u32> = pose
            .palette(&sk)
            .iter()
            .flat_map(|m| m.to_cols_array().map(|c| c.to_bits()))
            .collect();
        let head: Vec<u32> = pose.head_top(&sk).map_or(vec![u32::MAX; 3], |v| {
            v.to_array().map(|c| c.to_bits()).to_vec()
        });
        let fading = pose
            .fading
            .map_or("none".to_string(), |f| format!("{:08x}", f.to_bits()));
        out.push_str(&format!(
            "{k} {} [{}] rate={:08x} time={:016x} fading={fading} head={:016x} palette={:016x}\n",
            pose.state.name(),
            weights.join(" "),
            pose.rate.to_bits(),
            pose.time_s.to_bits(),
            mix(0xcbf29ce484222325, head),
            mix(0x84222325cbf29ce4, palette),
        ));
    }
    out
}

/// Every step of the sequence is the old code path's, to the bit: the state, the shares,
/// the clock, the rate, the crossfade, the palette and the head's top.
#[test]
fn the_graph_is_the_old_code_path_to_the_bit() {
    let text = lines();
    if std::env::var_os("GAMECRAFT_DUMP_FIXTURE").is_some() {
        println!("{text}");
        return;
    }
    let fixture = include_str!("fixtures/locomotion_graph.txt");
    let was: Vec<&str> = fixture
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .collect();
    let mine: Vec<&str> = text.lines().collect();
    assert_eq!(mine.len(), was.len(), "steps");
    for (k, (mine, was)) in mine.iter().zip(&was).enumerate() {
        assert_eq!(mine, was, "step {k}");
    }
}
