//! Clips by name, blending and the locomotion graph (`docs/design/animation.md`, *Clips by
//! name and the locomotion graph*), on the mannequin built in code with its locomotion clips:
//! the plan's oracles. Pure maths: no GPU, nothing drawn (a walk in stills waits for the
//! stage that draws).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{
    CRAWL_SPEED, HIPS, WALK_PERIOD, WALK_SPEED, clip_infos, idle, locomotion_clips, rest,
    stance_clips, walk, with_joints,
};
use gamecraft_math::wrap_deg_signed;
use gamecraft_render::keyframes::{Channel, Clip, Interpolation, Path, Trs};
use gamecraft_render::locomotion::{
    Band, CRAWL, CROUCH_IDLE, CROUCH_WALK, ClipInfo, DIRECTIONS, FADE_S, IDLE, IDLE_SPEED_MPS,
    JUMP, LAND, LocomotionClips, LocomotionPose, LocomotionState, Mode, PRONE_IDLE, RATE_MAX,
    RATE_MIN, RUN, SPRINT, Source, State, TURN_LEFT, TURN_RIGHT, WALK, Weight,
};
use gamecraft_render::pose::{Motion, Pose, Skeleton};
use gamecraft_sim::perception::MOVING_SPEED_MPS;
use gamecraft_sim::stance::{NOTCHES, Posture, Stance};
use gamecraft_sim::{DT, Input, Sim};
use gamecraft_world::Character;
use glam::Vec3;
use std::time::Instant;

const DT_TEST: f64 = 1.0 / 60.0;

fn mannequin() -> (Skeleton, LocomotionClips) {
    let sk = common::skeleton();
    sk.check().expect("a valid skeleton");
    let clips = locomotion_clips();
    let set = LocomotionClips::from_clips(
        &sk,
        &stance_clips(&sk.rig, &common::clips()),
        &clips,
        &clip_infos(&clips),
    );
    assert!(set.sentences().is_empty(), "{:?}", set.sentences());
    (sk, set)
}

/// The set of `clips` on the mannequin, with its stance clips.
fn set_of(clips: &[Clip], info: &[(String, ClipInfo)]) -> (Skeleton, LocomotionClips) {
    let sk = common::skeleton();
    let mut all = common::clips();
    all.extend_from_slice(clips);
    let set = LocomotionClips::from_clips(&sk, &stance_clips(&sk.rig, &all), &all, info);
    (sk, set)
}

fn moving(speed_mps: f32) -> Motion {
    Motion {
        speed_mps,
        ..Motion::default()
    }
}

fn state(band: Band, mode: Mode) -> State {
    State::new(band, mode)
}

fn source_of(set: &LocomotionClips, name: &str) -> Source {
    Source::Clip(set.clips().iter().position(|c| c.name == name).unwrap())
}

fn weight_of(set: &LocomotionClips, out: &LocomotionPose, name: &str) -> f32 {
    out.weight_of(source_of(set, name))
}

fn sum(out: &LocomotionPose) -> f32 {
    out.weights.iter().map(|w| w.weight).sum()
}

fn bits(palette: &[glam::Mat4]) -> Vec<[u32; 16]> {
    palette
        .iter()
        .map(|m| m.to_cols_array().map(|c| c.to_bits()))
        .collect()
}

fn walk_only() -> Vec<Clip> {
    vec![idle(), walk()]
}

/// The bands are the simulation's own, at every notch and between them, and a character is
/// still below the speed the simulation hears nothing at.
#[test]
fn the_bands_and_the_still_threshold_are_the_simulations() {
    for u in NOTCHES {
        assert_eq!(
            Band::of_upright(u as f32).name(),
            Stance::of_upright(u).name(),
            "u {u}"
        );
    }
    for u in [
        0.1, 0.15, 0.3, 0.32, 0.33, 0.4, 0.5, 0.6, 0.7, 0.72, 0.73, 0.75, 0.8, 0.9, 1.0,
    ] {
        assert_eq!(
            Band::of_upright(u).name(),
            Stance::of_upright(f64::from(u)).name(),
            "u {u}"
        );
    }
    assert!((f64::from(IDLE_SPEED_MPS) - MOVING_SPEED_MPS).abs() < 1e-9);
    for (band, notch) in [(Band::Prone, 1), (Band::Crouch, 3), (Band::Stand, 8)] {
        assert!((f64::from(band.upright()) - NOTCHES[notch]).abs() < 1e-6);
    }
}

/// The clips are found by name, each state is given what it plays, and what falls back along
/// its chain is said once; a file with none of them is no locomotion and says nothing.
#[test]
fn clips_are_found_by_name_and_the_fallbacks_are_reported() {
    let (_, full) = mannequin();
    assert!(!full.is_empty());
    assert_eq!(full.plays(state(Band::Stand, Mode::Idle)), Some(IDLE));
    assert_eq!(full.plays(state(Band::Stand, Mode::Move)), Some(WALK));
    assert_eq!(full.plays(state(Band::Stand, Mode::Run)), Some(RUN));
    assert_eq!(
        full.plays(state(Band::Crouch, Mode::Move)),
        Some(CROUCH_WALK)
    );
    assert_eq!(full.plays(state(Band::Prone, Mode::Move)), Some(CRAWL));
    assert_eq!(full.plays(State::AIR), Some(JUMP));
    assert_eq!(full.plays(State::LAND), Some(LAND));
    assert_eq!(
        full.plays(state(Band::Stand, Mode::TurnLeft)),
        Some(TURN_LEFT)
    );
    assert_eq!(
        full.plays(state(Band::Stand, Mode::TurnRight)),
        Some(TURN_RIGHT)
    );
    assert_eq!(full.states().count(), 11);
    assert_eq!(
        full.info(WALK),
        Some(ClipInfo {
            speed_mps: Some(WALK_SPEED),
            looped: Some(true),
            ..ClipInfo::default()
        })
    );
    assert_eq!(
        full.info(JUMP),
        Some(ClipInfo {
            speed_mps: None,
            looped: Some(false),
            ..ClipInfo::default()
        }),
        "a jump plays once unless the file says otherwise"
    );
    assert_eq!(
        full.clips()
            .iter()
            .filter(|c| c.name.starts_with("walk"))
            .count(),
        8
    );

    // Only `walk` and `idle`: running and crouch-walking fall back to the walk (a standing
    // clip), the rest to the stance pose, each in a sentence that names what plays instead.
    let (sk, poor) = set_of(&walk_only(), &[]);
    assert!(!poor.is_empty());
    assert_eq!(poor.plays(state(Band::Stand, Mode::Run)), Some(WALK));
    assert!(poor.has(state(Band::Stand, Mode::Run)));
    assert_eq!(poor.plays(state(Band::Crouch, Mode::Move)), Some(WALK));
    assert_eq!(
        poor.plays(state(Band::Crouch, Mode::Idle)),
        None,
        "the stance pose"
    );
    assert!(!poor.has(state(Band::Crouch, Mode::Idle)));
    assert_eq!(poor.plays(State::AIR), None, "no jump: no state in the air");
    assert!(!poor.has(State::LAND));
    let said = poor.sentences().join("\n");
    eprintln!("--- a file with only `walk` and `idle`:\n{said}");
    for (missing, instead) in [
        (RUN, "`walk` plays instead"),
        (
            CROUCH_WALK,
            "`walk` plays instead, a stand clip: the body stands",
        ),
        (CROUCH_IDLE, "the stance pose plays, still"),
        (PRONE_IDLE, "the stance pose plays, still"),
        (CRAWL, "the stance pose plays, still"),
    ] {
        assert!(
            poor.sentences()
                .iter()
                .any(|s| s.contains(&format!("no clip `{missing}`")) && s.contains(instead)),
            "{missing}: {said}"
        );
    }
    assert!(
        said.contains("up to 0.8") && said.contains("while crouch walk plays"),
        "the standing walk is measured against the crouch: {said}"
    );
    assert!(!said.contains(&format!("no clip `{IDLE}`")), "{said}");
    assert_eq!(poor.sentences().len(), 6, "{said}");
    // What is left of the stance pose is the crouched key pose: the head at the crouch's height.
    let mut locomotion = LocomotionState::default();
    let out = locomotion.step(
        &poor,
        &sk,
        &Motion {
            upright: 0.55,
            ..Motion::default()
        },
        DT_TEST,
    );
    assert_eq!(
        out.weights,
        vec![Weight {
            source: Source::Stance,
            weight: 1.0
        }]
    );
    assert!(
        out.drawn.report.head_miss_m < 0.03,
        "{:?}",
        out.drawn.report
    );

    // Nothing at all: no locomotion, nothing said, and the stance pose drawn.
    let (sk, none) = set_of(&[], &[]);
    assert!(none.is_empty());
    assert!(none.sentences().is_empty());
    assert_eq!(none.states().count(), 0);
    let mut locomotion = LocomotionState::default();
    let out = locomotion.step(&none, &sk, &moving(1.0), DT_TEST);
    assert_eq!(out.state, state(Band::Stand, Mode::Idle));
    assert_eq!(
        out.weights,
        vec![Weight {
            source: Source::Stance,
            weight: 1.0
        }]
    );

    // A clip that is not well-formed is not played and is said; a declared speed that is not
    // a positive number is ignored and said.
    let mut broken = walk();
    broken.duration = -1.0;
    let info = vec![(
        IDLE.to_string(),
        ClipInfo {
            speed_mps: Some(-1.0),
            looped: None,
            ..ClipInfo::default()
        },
    )];
    let (_, bad) = set_of(&[broken, idle()], &info);
    let said = bad.sentences().join("\n");
    eprintln!("--- a file with a broken `walk`:\n{said}");
    assert!(
        said.contains(&format!("clip `{WALK}` is not played: the duration")),
        "{said}"
    );
    assert!(said.contains("`idle` declares speed_mps -1"), "{said}");
    assert_eq!(
        bad.plays(state(Band::Stand, Mode::Move)),
        Some(IDLE),
        "the idle stands in"
    );
    assert_eq!(bad.sentences().len(), 9, "{said}");
    assert_eq!(bad.info(IDLE).map(|i| i.speed_mps), Some(None));

    // A looping clip whose root travels over its cycle is played, and said: it must be in place.
    let mut travelling = walk();
    let hips = travelling
        .channels
        .iter_mut()
        .find(|c| c.node == HIPS && c.path == Path::Translation)
        .unwrap();
    let end = hips.values.len() - 3;
    hips.values[end] = 1.2;
    let info = vec![(
        WALK.to_string(),
        ClipInfo {
            speed_mps: Some(f32::NAN),
            looped: None,
            ..ClipInfo::default()
        },
    )];
    let (_, bad) = set_of(&[travelling], &info);
    let said = bad.sentences().join("\n");
    eprintln!("--- a file with a travelling `walk`:\n{said}");
    assert!(said.contains("`walk` declares speed_mps NaN"), "{said}");
    assert!(
        said.contains("clip `walk` moves `hips` 1.20 m over its cycle: a looping clip must be"),
        "{said}"
    );
    assert_eq!(bad.plays(state(Band::Stand, Mode::Move)), Some(WALK));
    assert_eq!(bad.info(WALK).map(|i| i.speed_mps), Some(None));
    assert_eq!(bad.sentences().len(), 9, "{said}");
}

/// The playback rate is the simulation's speed over the speed the clip was captured at,
/// clamped to 0.5 and 2; a clip that does not say plays at its own rate.
#[test]
fn the_rate_is_the_quotient_clamped() {
    let (sk, set) = mannequin();
    let mut locomotion = LocomotionState::default();
    let mut rate = |m: &Motion| {
        let out = locomotion.step(&set, &sk, m, DT_TEST);
        (out.rate, out.state)
    };
    for (speed, want) in [
        (WALK_SPEED, 1.0),
        (2.0 * WALK_SPEED, 2.0),
        (7.0, RATE_MAX),
        (0.7, 0.5),
        (0.2, RATE_MIN),
        (2.1, 1.5),
    ] {
        let (got, now) = rate(&moving(speed));
        assert!(
            (got - want).abs() < 1e-6,
            "{speed} m/s: rate {got}, wanted {want}"
        );
        assert_eq!(now, state(Band::Stand, Mode::Move));
    }
    for (speed, want) in [(5.0, 1.25), (1.0, 0.5), (8.0, RATE_MAX)] {
        let (got, now) = rate(&Motion {
            run: true,
            ..moving(speed)
        });
        assert!(
            (got - want).abs() < 1e-6,
            "run at {speed} m/s: rate {got}, wanted {want}"
        );
        assert_eq!(now, state(Band::Stand, Mode::Run));
    }
    let (got, now) = rate(&Motion {
        run: true,
        upright: 0.55,
        ..moving(1.0)
    });
    assert_eq!(now, state(Band::Crouch, Mode::Move), "no running crouched");
    assert!((got - 1.0).abs() < 1e-6, "crouch_walk: {got}");
    let (got, now) = rate(&Motion {
        upright: 0.2,
        ..moving(0.4)
    });
    assert_eq!(now, state(Band::Prone, Mode::Move));
    assert!((got - 1.0).abs() < 1e-6, "crawl: {got}");
    assert_eq!(
        rate(&Motion::default()).0,
        1.0,
        "still: the idle's own rate"
    );

    // Without a declared speed the walk plays as it was authored.
    let (sk, bare) = set_of(&walk_only(), &[]);
    let mut locomotion = LocomotionState::default();
    for speed in [0.3, 1.4, 5.0] {
        assert_eq!(
            locomotion.step(&bare, &sk, &moving(speed), DT_TEST).rate,
            1.0
        );
    }
}

/// A deterministic script of motions: every step a new one (flicker, many states fading at
/// once), then motions held for a while (fades that complete).
struct Script(u32);

impl Script {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    fn motion(&mut self) -> Motion {
        let upright = NOTCHES[(self.next() * 9.0) as usize % 9] as f32;
        let run = self.next() < 0.25 && Band::of_upright(upright) == Band::Stand;
        let still = self.next() < 0.3;
        Motion {
            upright,
            lean: self.next() - 0.5,
            head_yaw_deg: self.next() * 120.0 - 60.0,
            head_pitch_deg: self.next() * 60.0 - 30.0,
            speed_mps: if still {
                0.0
            } else if run {
                5.0
            } else {
                self.next() * 1.6 + 0.06
            },
            move_dir_deg: self.next() * 360.0 - 180.0,
            turn_rate_deg: self.next() * 400.0 - 200.0,
            grounded: self.next() > 0.04,
            run,
            ..Motion::default()
        }
    }
}

/// The weights sum to one at every time, through band changes, gait changes, turns, a jump
/// and a landing, while states pile up and as they are dropped; nothing is not finite.
#[test]
fn weights_sum_to_one_at_every_time() {
    let (sk, set) = mannequin();
    let mut script = Script(7);
    let mut locomotion = LocomotionState::default();
    let (mut most_sources, mut fades) = (0, 0);
    let mut held = script.motion();
    for i in 0..6000 {
        if i < 3000 || i % 30 == 0 {
            held = script.motion();
        }
        let out = locomotion.step(
            &set,
            &sk,
            &held,
            if i % 7 == 0 { 1.0 / 30.0 } else { DT_TEST },
        );
        let total = sum(&out);
        assert!(
            (total - 1.0).abs() < 1e-6,
            "step {i}: state {} weights {:?} sum {total}",
            out.state.name(),
            out.weights
        );
        assert!(
            out.weights
                .iter()
                .all(|w| w.weight.is_finite() && w.weight >= 0.0),
            "{:?}",
            out.weights
        );
        assert!(out.drawn.fit.is_finite() && out.drawn.palette(&sk).iter().all(|m| m.is_finite()));
        if let Some(fading) = out.fading {
            fades += 1;
            assert!((0.0..=1.0).contains(&fading), "{fading}");
            most_sources = most_sources.max(out.weights.len());
        }
        match out.state.mode {
            Mode::Move | Mode::Run => assert!(out.rate >= RATE_MIN && out.rate <= RATE_MAX),
            _ => assert_eq!(out.rate, 1.0),
        }
    }
    assert!(
        fades > 100 && most_sources >= 3,
        "{fades} fades, at most {most_sources} sources"
    );
}

/// A crossfade into a new state grows monotonically from exactly nothing to exactly the whole
/// picture in `FADE_S`, and what is drawn from then on is what that state draws by itself.
#[test]
fn a_crossfade_is_monotone_and_ends_exactly_in_the_target() {
    let (sk, set) = mannequin();
    let mut faded = LocomotionState::default();
    for _ in 0..30 {
        let _ = faded.step(&set, &sk, &Motion::default(), DT_TEST);
    }
    assert_eq!(faded.state(), Some(state(Band::Stand, Mode::Idle)));
    let gait = moving(WALK_SPEED);
    let mut shares = Vec::new();
    let mut settled_at = None;
    for k in 0..30 {
        let out = faded.step(&set, &sk, &gait, DT_TEST);
        assert_eq!(out.state, state(Band::Stand, Mode::Move));
        let share = weight_of(&set, &out, WALK);
        shares.push(share);
        if settled_at.is_none() && out.fading.is_none() {
            settled_at = Some(k);
            // From the step the fade is over, the picture is the state's own, to the bit:
            // the same state entered at the same moment and stepped as often.
            let mut alone = LocomotionState::default();
            for _ in 0..=k {
                let _ = alone.step(&set, &sk, &gait, DT_TEST);
            }
            for _ in 0..5 {
                let own = alone.step(&set, &sk, &gait, DT_TEST);
                let now = faded.step(&set, &sk, &gait, DT_TEST);
                assert_eq!(bits(&now.palette(&sk)), bits(&own.palette(&sk)));
                assert_eq!(now.weights, own.weights);
            }
            break;
        }
    }
    let k = settled_at.expect("the fade ends");
    // Monotone from exactly nothing to exactly one, within FADE_S (and not a step sooner).
    assert_eq!(
        shares[0], 0.0,
        "nothing of the new state on the step it is entered"
    );
    for w in shares.windows(2).take(k) {
        assert!(w[1] > w[0], "{shares:?}");
    }
    assert_eq!(shares[k], 1.0, "{shares:?}");
    let until = f64::from(k as u32) * DT_TEST;
    assert!(
        (FADE_S - 1e-12..FADE_S + DT_TEST + 1e-9).contains(&until),
        "settled at step {k}: {until} s against {FADE_S} s"
    );

    // A gait that follows a gait starts where the old one was in its cycle.
    let sprint = Motion {
        run: true,
        ..moving(5.0)
    };
    let mut walk_at = 0.0;
    for _ in 0..7 {
        walk_at = faded.step(&set, &sk, &gait, DT_TEST).time_s;
    }
    let out = faded.step(&set, &sk, &sprint, DT_TEST);
    assert_eq!(out.state, state(Band::Stand, Mode::Run));
    // The old gait runs one step on, at the new speed's rate (5 m/s over 1.4, clamped to
    // 2), and the new one starts where it then is in its cycle.
    let want = (walk_at + DT_TEST * f64::from(RATE_MAX)) / f64::from(WALK_PERIOD) * 0.7;
    assert!(
        (out.time_s - want).abs() < 1e-6,
        "{} against {want}",
        out.time_s
    );
    // The idle a walk comes out of is no gait: the walk starts at its first key.
    let mut fresh = LocomotionState::default();
    let idle_at = fresh.step(&set, &sk, &Motion::default(), DT_TEST).time_s;
    let out = fresh.step(&set, &sk, &gait, DT_TEST);
    assert_eq!(idle_at, 0.0);
    assert_eq!(out.time_s, 0.0);
}

/// A character that gets up from lying plays its stance from the first step:
/// [`LocomotionState::restart`] leaves nothing of the prone state under the state the motion
/// enters, however long the step. Without it the first step after the motion changed plays
/// nothing of the new state (as above), so for a host that drew no frame between (a still a
/// quarter of a second of clock or more after the revive: the renderer cuts a picture's step
/// there) the picture was the prone body it is leaving. What it blends to is what its
/// locomotion draws (`downpose.rs`): on the full gate of 2026-12-09 a revived body was still
/// lying three quarters of a second after it came up.
#[test]
fn a_restarted_state_plays_the_stance_of_the_motion_from_the_first_step() {
    let (sk, set) = mannequin();
    let lying = Motion {
        upright: 0.0,
        reach_m: 1.5,
        ..Motion::default()
    };
    let up = Motion::default();
    let hips = sk.joint("hips").unwrap();
    let pelvis = |out: &LocomotionPose| sk.globals(&out.drawn.pose)[hips];

    // Lying, in pictures that go back in time: stepped, with no time passing.
    let mut locomotion = LocomotionState::default();
    let mut prone = None;
    for _ in 0..3 {
        let out = locomotion.step(&set, &sk, &lying, 0.0);
        assert_eq!(out.state, state(Band::Prone, Mode::Idle));
        prone = Some(out);
    }
    let prone = prone.expect("stepped lying");

    // Not restarted: the stance is entered, and nothing of it plays on that step. What is
    // drawn is the prone body (to the bit: the prone idle's clock turns its head alone).
    let lagging = locomotion.step(&set, &sk, &up, 0.25);
    assert_eq!(lagging.state, state(Band::Stand, Mode::Idle));
    assert_eq!(
        lagging.fading,
        Some(0.0),
        "entered on this step: nothing of it plays yet"
    );
    assert_eq!(weight_of(&set, &lagging, PRONE_IDLE), 1.0);
    assert_eq!(weight_of(&set, &lagging, IDLE), 0.0);
    assert_eq!(bits(&[pelvis(&lagging)]), bits(&[pelvis(&prone)]));

    // Restarted: the stance plays alone from the first step, as one that stood all along
    // draws it (its idle at its first key), and it goes on as any state does.
    let mut restarted = LocomotionState::default();
    for _ in 0..3 {
        let _ = restarted.step(&set, &sk, &lying, 0.0);
    }
    assert_eq!(restarted.state(), Some(state(Band::Prone, Mode::Idle)));
    restarted.restart();
    assert_eq!(restarted.state(), None, "nothing plays until the next step");
    let out = restarted.step(&set, &sk, &up, 0.25);
    assert_eq!(out.state, state(Band::Stand, Mode::Idle));
    assert_eq!(out.fading, None, "no crossfade: the stance plays alone");
    assert_eq!(weight_of(&set, &out, PRONE_IDLE), 0.0);
    assert_eq!(weight_of(&set, &out, IDLE), 1.0);
    assert_ne!(bits(&[pelvis(&out)]), bits(&[pelvis(&prone)]));
    let mut stood = LocomotionState::default();
    let own = stood.step(&set, &sk, &up, 0.0);
    assert_eq!(bits(&out.palette(&sk)), bits(&own.palette(&sk)));
    // A crossfade into the next state after it is not cut short.
    let walk = restarted.step(&set, &sk, &moving(WALK_SPEED), DT_TEST);
    assert_eq!(walk.state, state(Band::Stand, Mode::Move));
    assert_eq!(walk.fading, Some(0.0));
}

/// The feet cross at the cadence the speed implies: a walk cycle of `WALK_PERIOD` seconds
/// captured at `WALK_SPEED` has the ankles pass each other every half cycle, so at speed `v`
/// they cross every `WALK_PERIOD / (2 x rate)` seconds, the rate being the quotient until it
/// is clamped.
#[test]
fn the_feet_cross_at_the_cadence_the_speed_implies() {
    let (sk, set) = mannequin();
    let dt = 1.0 / 240.0;
    let (foot_l, foot_r) = (sk.joint("foot_l").unwrap(), sk.joint("foot_r").unwrap());
    for (speed, rate) in [
        (WALK_SPEED, 1.0),
        (2.0 * WALK_SPEED, 2.0),
        (0.6 * WALK_SPEED, 0.6),
        (5.0, RATE_MAX),
        (0.1, RATE_MIN),
    ] {
        let want = f64::from(WALK_PERIOD) / (2.0 * f64::from(rate));
        let mut locomotion = LocomotionState::default();
        let (mut crossings, mut previous) = (Vec::new(), None);
        let mut t = 0.0;
        for _ in 0..(want * 3.5 / dt) as usize {
            let out = locomotion.step(&set, &sk, &moving(speed), dt);
            assert_eq!(out.state, state(Band::Stand, Mode::Move));
            assert!(
                (f64::from(out.rate) - f64::from(rate)).abs() < 1e-6,
                "{}: {}",
                speed,
                out.rate
            );
            let g = sk.globals(&out.drawn.pose);
            let apart =
                g[foot_l].transform_point3(Vec3::ZERO).z - g[foot_r].transform_point3(Vec3::ZERO).z;
            t += dt;
            if let Some((t0, d0)) = previous {
                if apart == 0.0 {
                    if d0 != 0.0 {
                        crossings.push(t);
                    }
                } else if d0 != 0.0 && (d0 > 0.0) != (apart > 0.0) {
                    crossings.push(t0 + (t - t0) * f64::from(d0 / (d0 - apart)));
                }
            }
            previous = Some((t, apart));
        }
        eprintln!("speed {speed} m/s: crossings at {crossings:?}, wanted every {want} s");
        assert!(crossings.len() >= 3, "{crossings:?}");
        for w in crossings.windows(2) {
            let interval = w[1] - w[0];
            assert!(
                (interval - want).abs() < 0.015 * want,
                "{speed} m/s: the feet crossed {interval} s apart, wanted {want}"
            );
        }
    }
}

/// A channel of a locomotion clip that moves a node carrying no joint of the skin is left out
/// and said; one that moves a node joints hang under stays.
#[test]
fn channels_that_carry_no_joint_are_dropped_and_said() {
    let mut sk = common::skeleton();
    // A pack on the spine: a node of the rig that is no joint.
    sk.rig.rest.push(Trs {
        translation: [0.0, 0.1, 0.1],
        ..Trs::IDENTITY
    });
    sk.rig.parents.push(Some(common::SPINE));
    let pack = sk.rig.parents.len() - 1;
    sk.check().expect("still a valid skeleton");
    let mut clip = walk();
    for (node, times, values) in [
        (pack, vec![0.0, 1.0], vec![0.0, 0.0, 0.0, 0.0, 0.2, 0.0]),
        (99, vec![0.0, 1.0], vec![0.0; 6]),
        (
            0,
            vec![0.0, 0.5, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 0.02, 0.0, 0.0, 0.0, 0.0],
        ),
    ] {
        clip.channels.push(Channel {
            node,
            path: Path::Translation,
            interpolation: Interpolation::Linear,
            times,
            values,
        });
    }
    let mut all = locomotion_clips();
    all.retain(|c| c.name != WALK);
    all.push(clip);
    let (_, set) = set_of(&all, &clip_infos(&all));
    let said = set.sentences().join("\n");
    assert_eq!(set.sentences().len(), 1, "{said}");
    let kept = set.clips().iter().find(|c| c.name == WALK).unwrap();
    assert!(
        kept.channels
            .iter()
            .all(|ch| ch.node != pack && ch.node != 99),
        "left out"
    );
    assert!(
        kept.channels.iter().any(|ch| ch.node == 0),
        "the root carries the joints below it"
    );
    assert_eq!(kept.channels.len(), walk().channels.len() + 1);
    assert_eq!(
        said,
        format!(
            "clip `{WALK}` moves node {pack} and node 99, which are no joint of the skin and \
             carry none: they are left out"
        )
    );
}

/// The directions blend the file's variants along the circle, in step with each other, and a
/// file without them plays the forward clip alone whichever way the character moves.
#[test]
fn directions_blend_the_variants_or_play_the_forward_clip_alone() {
    let (sk, set) = mannequin();
    let mut locomotion = LocomotionState::default();
    let gait = |dir: f32| Motion {
        move_dir_deg: dir,
        ..moving(WALK_SPEED)
    };
    for (dir, want) in [
        (0.0, vec![(WALK, 1.0)]),
        (90.0, vec![("walk_left", 1.0)]),
        (45.0, vec![("walk_forward_left", 1.0)]),
        (22.5, vec![(WALK, 0.5), ("walk_forward_left", 0.5)]),
        (-157.5, vec![("walk_back", 0.5), ("walk_back_right", 0.5)]),
        (180.0, vec![("walk_back", 1.0)]),
        (742.5, vec![(WALK, 0.5), ("walk_forward_left", 0.5)]),
    ] {
        let out = locomotion.step(&set, &sk, &gait(dir), DT_TEST);
        assert_eq!(out.state, state(Band::Stand, Mode::Move), "{dir}");
        let got: Vec<(String, f32)> = out
            .weights
            .iter()
            .map(|w| (set.clip_name(w.source).unwrap().to_string(), w.weight))
            .collect();
        let want: Vec<(String, f32)> = want.into_iter().map(|(n, w)| (n.to_string(), w)).collect();
        assert_eq!(got.len(), want.len(), "{dir}: {got:?}");
        for ((a, x), (b, y)) in got.iter().zip(&want) {
            assert_eq!(a, b, "{dir}: {got:?}");
            assert!((x - y).abs() < 1e-6, "{dir}: {got:?}");
        }
        assert!((sum(&out) - 1.0).abs() < 1e-6);
    }
    // Half way between ahead and left, the left ankle lies between where each gait has it at
    // that moment: the variants keep step because they share one clock.
    let foot = sk.joint("foot_l").unwrap();
    let ankle = |dir: f32| {
        let mut l = LocomotionState::default();
        let mut out = l.step(&set, &sk, &gait(dir), DT_TEST);
        for _ in 0..23 {
            out = l.step(&set, &sk, &gait(dir), DT_TEST);
        }
        assert!(
            (out.time_s - 23.0 * DT_TEST).abs() < 1e-12,
            "{}",
            out.time_s
        );
        sk.globals(&out.drawn.pose)[foot].transform_point3(Vec3::ZERO)
    };
    let (ahead, left, between) = (ankle(0.0), ankle(90.0), ankle(45.0));
    let apart = (ahead - left).length();
    assert!(apart > 0.1, "{ahead:?} {left:?}");
    assert!(
        (between - (ahead + left) / 2.0).length() < 0.35 * apart,
        "{between:?} against {:?}, {ahead:?} and {left:?}",
        (ahead + left) / 2.0
    );
    assert!(
        (between - ahead).length() > 0.3 * apart && (between - left).length() > 0.3 * apart,
        "{between:?} {ahead:?} {left:?}"
    );

    // Without the variants, the forward clip is every direction.
    let (sk, plain) = set_of(&walk_only(), &[]);
    assert!(plain.clips().iter().all(|c| !c.name.contains('_')));
    let mut locomotion = LocomotionState::default();
    for dir in [0.0, 45.0, 90.0, -90.0, 180.0] {
        let out = locomotion.step(&plain, &sk, &gait(dir), DT_TEST);
        assert_eq!(
            out.weights,
            vec![Weight {
                source: source_of(&plain, WALK),
                weight: 1.0
            }]
        );
    }
}

/// Turn in place above the turn rate, going on until it slows to half, standing with the
/// clips for it; off the ground the jump plays once and holds, and landing plays once.
#[test]
fn turns_in_place_jumps_and_lands() {
    let (sk, set) = mannequin();
    let mut locomotion = LocomotionState::default();
    let mut step = |m: &Motion| locomotion.step(&set, &sk, m, DT_TEST).state;
    let turning = |rate: f32| Motion {
        turn_rate_deg: rate,
        ..Motion::default()
    };
    assert_eq!(
        step(&turning(45.0)),
        state(Band::Stand, Mode::Idle),
        "below the threshold"
    );
    assert_eq!(step(&turning(100.0)), state(Band::Stand, Mode::TurnLeft));
    assert_eq!(
        step(&turning(40.0)),
        state(Band::Stand, Mode::TurnLeft),
        "still turning"
    );
    assert_eq!(step(&turning(10.0)), state(Band::Stand, Mode::Idle));
    assert_eq!(step(&turning(-120.0)), state(Band::Stand, Mode::TurnRight));
    assert_eq!(
        step(&Motion {
            turn_rate_deg: 100.0,
            upright: 0.55,
            ..Motion::default()
        }),
        state(Band::Crouch, Mode::Idle),
        "no turn in place crouched"
    );
    assert_eq!(
        step(&Motion {
            turn_rate_deg: 100.0,
            speed_mps: 1.0,
            ..Motion::default()
        }),
        state(Band::Stand, Mode::Move),
        "a moving character does not turn in place"
    );
    for _ in 0..20 {
        let _ = step(&Motion::default());
    }
    let mut out = locomotion.step(&set, &sk, &turning(100.0), DT_TEST);
    assert_eq!(
        weight_of(&set, &out, TURN_LEFT),
        0.0,
        "it fades in from nothing"
    );
    for _ in 0..20 {
        out = locomotion.step(&set, &sk, &turning(100.0), DT_TEST);
    }
    assert_eq!(
        (weight_of(&set, &out, TURN_LEFT), out.fading),
        (1.0, None),
        "the turn clip alone"
    );

    // A jump: off the ground, the clip plays once and holds its last key.
    let mut air = Motion {
        grounded: false,
        ..Motion::default()
    };
    let out = locomotion.step(&set, &sk, &air, DT_TEST);
    assert_eq!(out.state, State::AIR);
    assert_eq!(out.time_s, 0.0, "the jump starts at its first key");
    let mut last = out;
    for _ in 0..80 {
        last = locomotion.step(&set, &sk, &air, DT_TEST);
    }
    assert_eq!(last.state, State::AIR);
    assert!(
        (last.time_s - f64::from(0.9f32)).abs() < 1e-9,
        "held at the end: {}",
        last.time_s
    );
    assert_eq!(weight_of(&set, &last, JUMP), 1.0);
    // Landing: the land clip once, then back to the idle over a crossfade.
    air.grounded = true;
    let mut out = locomotion.step(&set, &sk, &air, DT_TEST);
    assert_eq!(out.state, State::LAND);
    assert_eq!(out.time_s, 0.0, "the landing starts at its first key");
    // The crossfade into it settles in 12 steps; the clip is 0.3 s, so it plays alone for
    // a few steps before the idle fades back in.
    let mut land_steps = 1;
    let mut alone = false;
    while out.state == State::LAND && land_steps < 60 {
        out = locomotion.step(&set, &sk, &air, DT_TEST);
        land_steps += 1;
        if out.fading.is_none() && out.state == State::LAND {
            alone = true;
            assert_eq!(weight_of(&set, &out, LAND), 1.0);
        }
    }
    assert!(alone, "the land clip played alone before it ended");
    assert!(
        (17..=21).contains(&land_steps),
        "the landing lasted {land_steps} steps, wanted about 18"
    );
    assert_eq!(out.state, state(Band::Stand, Mode::Idle));
    for _ in 0..40 {
        out = locomotion.step(&set, &sk, &air, DT_TEST);
    }
    assert_eq!(
        (out.state, out.fading),
        (state(Band::Stand, Mode::Idle), None)
    );
    assert_eq!(weight_of(&set, &out, IDLE), 1.0);

    // Without a clip for it, a character in the air plays what it played on the ground.
    let (sk, poor) = set_of(&walk_only(), &[]);
    let mut locomotion = LocomotionState::default();
    let out = locomotion.step(&poor, &sk, &air, DT_TEST);
    assert_eq!(out.state, state(Band::Stand, Mode::Idle));
    let out = locomotion.step(
        &poor,
        &sk,
        &Motion {
            grounded: false,
            ..moving(1.4)
        },
        DT_TEST,
    );
    assert_eq!(out.state, state(Band::Stand, Mode::Move));
}

/// A walker takes the posture: the lean moves the shoulders as much as when it stands, the
/// head looks where the simulation looks, and each clip puts the head where its stance has
/// it, the model being the character's height.
#[test]
fn a_walker_takes_the_posture() {
    let (sk, set) = mannequin();
    let neck = sk.joint("neck").unwrap();
    let chest_x = |m: &Motion, steps: usize| {
        let mut locomotion = LocomotionState::default();
        let mut out = locomotion.step(&set, &sk, m, DT_TEST);
        for _ in 0..steps {
            out = locomotion.step(&set, &sk, m, DT_TEST);
        }
        sk.joint_position(&sk.globals(&out.drawn.pose), out.drawn.fit, neck)
            .unwrap()
            .x
    };
    let gait = moving(WALK_SPEED);
    let straight = chest_x(&gait, 23);
    for lean in [-1.0, 0.5, 1.0] {
        let m = Motion { lean, ..gait };
        let moved = chest_x(&m, 23) - straight;
        assert!(
            (moved - lean * 0.35).abs() < 0.05,
            "lean {lean}: the shoulders moved {moved}"
        );
    }
    // The head turns with the look: the eye's forward is 40 degrees left of the facing.
    let m = Motion {
        head_yaw_deg: 40.0,
        ..gait
    };
    let mut locomotion = LocomotionState::default();
    let mut out = locomotion.step(&set, &sk, &m, DT_TEST);
    for _ in 0..11 {
        out = locomotion.step(&set, &sk, &m, DT_TEST);
    }
    let g = sk.globals(&out.drawn.pose);
    let look = g[sk.joint("eye").unwrap()].transform_vector3(Vec3::NEG_Z);
    let yaw =
        wrap_deg_signed(gamecraft_math::yaw_of(f64::from(look.x), f64::from(look.z)).unwrap());
    assert!((yaw - 40.0).abs() < 2.0, "{yaw}");
    let up = g[sk.joint("head").unwrap()].transform_vector3(Vec3::Y);
    assert!(up.x.abs() < 0.05, "the head stays level: {up:?}");

    // The height: the model is the character's, and the clips are authored for their stance.
    for (m, top) in [
        (
            Motion {
                upright: 1.0,
                ..gait
            },
            1.8,
        ),
        (
            Motion {
                upright: 0.55,
                speed_mps: 1.0,
                ..Motion::default()
            },
            0.99,
        ),
        (
            Motion {
                upright: 0.55,
                ..Motion::default()
            },
            0.99,
        ),
        (Motion::default(), 1.8),
    ] {
        let mut locomotion = LocomotionState::default();
        let mut out = locomotion.step(&set, &sk, &m, DT_TEST);
        for _ in 0..17 {
            out = locomotion.step(&set, &sk, &m, DT_TEST);
        }
        let got = out.head_top(&sk).unwrap().y;
        assert!(
            (got - top).abs() < 0.06,
            "{}: the head top at {got}, wanted {top}",
            out.state.name()
        );
        assert!(
            out.drawn.report.head_miss_m < 0.06,
            "{:?}",
            out.drawn.report
        );
        assert!(
            out.drawn.report.foot_miss_m.is_empty(),
            "nothing is planted"
        );
        let scale = out.drawn.fit.transform_vector3(Vec3::Y).length();
        assert!(
            (scale - 1.0).abs() < 1e-5,
            "the default character is the model's height"
        );
        let small = Motion {
            height_m: 1.6,
            eye_height_m: 1.45,
            ..m
        };
        let out = locomotion.step(&set, &sk, &small, DT_TEST);
        let scale = out.drawn.fit.transform_vector3(Vec3::Y).length();
        assert!((scale - 1.6f32 / 1.8).abs() < 1e-5, "{scale}");
    }
}

/// A crawling body has its eyes where the simulation has them, at `reach` ahead, all through
/// the cycle; still prone, it plays the prone idle.
#[test]
fn a_crawling_body_has_its_eyes_where_the_simulation_has_them() {
    let (sk, set) = mannequin();
    let c = Character::default();
    let p = Posture {
        upright: NOTCHES[1],
        ..Posture::default()
    };
    let m = Motion {
        upright: p.upright as f32,
        reach_m: p.reach(&c) as f32,
        eye_height_m: c.eye_height_m as f32,
        speed_mps: CRAWL_SPEED,
        ..Motion::default()
    };
    let mut locomotion = LocomotionState::default();
    let eye = sk.joint("eye").unwrap();
    let want = p.eye([0.0; 3], 0.0, &c);
    let want = Vec3::new(want[0] as f32, want[1] as f32, want[2] as f32);
    for i in 0..120 {
        let out = locomotion.step(&set, &sk, &m, DT_TEST);
        assert_eq!(out.state, state(Band::Prone, Mode::Move));
        assert!((out.rate - 1.0).abs() < 1e-6, "{}", out.rate);
        let at = sk
            .joint_position(&sk.globals(&out.drawn.pose), out.drawn.fit, eye)
            .unwrap();
        let miss = (at - want).length();
        assert!(
            miss < 0.3,
            "step {i}: the eye at {at:?}, the simulation's at {want:?}"
        );
        assert!(out.head_top(&sk).unwrap().y < 0.5, "step {i}: lying");
    }
    let still = Motion {
        speed_mps: 0.0,
        ..m
    };
    let mut locomotion = LocomotionState::default();
    let out = locomotion.step(&set, &sk, &still, DT_TEST);
    assert_eq!(out.state, state(Band::Prone, Mode::Idle));
    assert_eq!(weight_of(&set, &out, PRONE_IDLE), 1.0);
}

/// What the host hands over follows the simulation: a character the simulation walks, stands
/// crouched, walks to its right and runs is moving ahead, crouched and still, moving to its
/// right and running; and the simulation never hears of a pose: a run that steps the
/// locomotion every tick hashes the same as one that never does.
#[test]
fn the_host_s_numbers_follow_the_simulation_and_it_never_hears() {
    let c = Character::default();
    let run = |pose: bool| {
        let (world, id) = common::world_with_character(&c);
        let mut sim = Sim::new(world).unwrap();
        for _ in 0..5 {
            sim.step(1);
        }
        let (sk, set) = mannequin();
        let mut locomotion = LocomotionState::default();
        let mut hashes = Vec::new();
        let mut seen: Vec<(State, f32)> = Vec::new();
        let mut yaw_before = 0.0f64;
        for tick in 0..240 {
            // Ahead and walking, then still standing, then still crouched, then walking to
            // its right, then running.
            let walking = !(30..180).contains(&tick);
            let to_the_right = (90..180).contains(&tick);
            let running = tick >= 180;
            sim.set_input(
                id,
                Input {
                    forward: if walking { 1.0 } else { 0.0 },
                    right: if to_the_right { 1.0 } else { 0.0 },
                    // It keeps turning while it moves, and holds its facing while still.
                    yaw_deg: f64::from(if walking || running { tick } else { 30 }) * 2.0,
                    run: running,
                    stance: if (60..90).contains(&tick) {
                        Stance::Crouch
                    } else {
                        Stance::Stand
                    },
                    lean: if tick % 120 >= 60 { 1.0 } else { 0.0 },
                    head_yaw_deg: 30.0,
                    ..Input::default()
                },
            )
            .unwrap();
            sim.step(1);
            let body = *sim.body(id).unwrap();
            let posture = *sim.posture(id).unwrap();
            let yaw = sim.world().entity(id).unwrap().rotation_y_deg;
            let (speed, dir) = Motion::direction_of(body.velocity.map(|v| v as f32), yaw as f32);
            let m = Motion {
                height_m: c.height_m as f32,
                eye_height_m: c.eye_height_m as f32,
                upright: posture.upright as f32,
                lean: posture.lean as f32,
                head_yaw_deg: posture.head_yaw_deg as f32,
                head_pitch_deg: posture.head_pitch_deg as f32,
                reach_m: posture.reach(&c) as f32,
                speed_mps: speed,
                move_dir_deg: dir,
                turn_rate_deg: Motion::turn_rate(yaw as f32, yaw_before as f32, DT as f32),
                grounded: body.grounded,
                run: running,
                aiming: false,
                seat: gamecraft_render::seated::Seat::None,
            };
            yaw_before = yaw;
            if pose {
                let out = locomotion.step(&set, &sk, &m, DT);
                assert!(out.drawn.fit.is_finite());
                assert!((sum(&out) - 1.0).abs() < 1e-6);
                // Only once the crossfade is over, so that the state is what the motion asks.
                if out.fading.is_none() {
                    seen.push((out.state, dir));
                }
            }
            hashes.push(sim.state_hash());
        }
        let states: Vec<State> = seen.iter().map(|(s, _)| *s).collect();
        eprintln!("states settled in: {states:?}");
        if pose {
            for wanted in [
                state(Band::Stand, Mode::Idle),
                state(Band::Stand, Mode::Move),
                state(Band::Crouch, Mode::Idle),
                state(Band::Stand, Mode::Run),
            ] {
                assert!(states.contains(&wanted), "{wanted:?} among {states:?}");
            }
            assert!(
                seen.iter()
                    .any(|(s, dir)| *s == state(Band::Stand, Mode::Move) && dir.abs() == 90.0),
                "walked to its right: {seen:?}"
            );
            assert!(
                seen.iter()
                    .any(|(s, dir)| *s == state(Band::Stand, Mode::Move) && dir.abs() < 1.0),
                "walked ahead: {seen:?}"
            );
        }
        hashes
    };
    let (posed, plain) = (run(true), run(false));
    assert_eq!(posed, plain);
}

/// The same inputs give the same bits, step for step.
#[test]
fn the_same_inputs_give_the_same_bits() {
    let (sk, set) = mannequin();
    let mut script = Script(41);
    let motions: Vec<Motion> = (0..1500)
        .map(|i| {
            let mut m = script.motion();
            if i % 40 < 30 {
                m.grounded = true;
            }
            m
        })
        .collect();
    let (mut a, mut b) = (LocomotionState::default(), LocomotionState::default());
    for (i, m) in motions.iter().enumerate() {
        let dt = if i % 5 == 0 { 1.0 / 144.0 } else { DT_TEST };
        let (x, y) = (a.step(&set, &sk, m, dt), b.step(&set, &sk, m, dt));
        assert_eq!(x.state, y.state);
        assert_eq!(x.weights, y.weights, "step {i}");
        assert_eq!(x.time_s.to_bits(), y.time_s.to_bits());
        assert_eq!(bits(&x.palette(&sk)), bits(&y.palette(&sk)), "step {i}");
    }
    assert_eq!(a, b);
}

/// What is hostile is still a pose: a motion or a step that is not finite, a skeleton
/// without roles, a clip that moves nothing.
#[test]
fn hostile_inputs_still_give_a_finite_pose() {
    let (sk, set) = mannequin();
    let mut locomotion = LocomotionState::default();
    let weird = Motion {
        height_m: f32::NAN,
        upright: f32::INFINITY,
        lean: f32::NAN,
        speed_mps: f32::NEG_INFINITY,
        move_dir_deg: f32::NAN,
        turn_rate_deg: f32::INFINITY,
        reach_m: f32::NAN,
        run: true,
        grounded: false,
        ..Motion::default()
    };
    for dt in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e-9, 1.0] {
        let out = locomotion.step(&set, &sk, &weird, dt);
        assert!(out.drawn.fit.is_finite() && out.drawn.palette(&sk).iter().all(|m| m.is_finite()));
        assert!((sum(&out) - 1.0).abs() < 1e-6, "{dt}");
        assert!(out.time_s.is_finite());
    }
    // A still clip (no channels) has no clock to run: the rest pose, moving or not.
    let still = Clip {
        name: WALK.into(),
        duration: 0.0,
        channels: Vec::new(),
    };
    let (sk, set) = set_of(&[still, idle()], &[]);
    let mut locomotion = LocomotionState::default();
    let out = locomotion.step(&set, &sk, &moving(1.0), 1.0);
    assert_eq!(out.state, state(Band::Stand, Mode::Move));
    assert_eq!(out.time_s, 0.0);
    assert_eq!(out.drawn.pose.locals, rest());
    // A skeleton with no roles at all (no pelvis, head or legs): the clips still play.
    let mut bare = common::skeleton();
    bare.roles = Default::default();
    let all = locomotion_clips();
    let set = LocomotionClips::from_clips(
        &bare,
        &stance_clips(&bare.rig, &all),
        &all,
        &clip_infos(&all),
    );
    let mut locomotion = LocomotionState::default();
    let out = locomotion.step(&set, &bare, &weird, DT_TEST);
    assert!(out.drawn.fit.is_finite() && out.drawn.palette(&bare).iter().all(|m| m.is_finite()));
    assert_eq!(out.drawn.pose.locals.len(), bare.rig.parents.len());
}

/// The file's clips are as the mannequin's builders say: valid, the cyclic ones closing, the
/// stance ones untouched, and each moving something.
#[test]
fn the_fixtures_are_well_formed() {
    let clips = locomotion_clips();
    assert_eq!(clips.len(), 18);
    let rig = common::rig();
    for clip in &clips {
        clip.validate().expect(&clip.name);
        if !matches!(clip.name.as_str(), "jump" | "land") {
            let first = Pose::from_clip(&rig, clip, 0.0).locals;
            let last = Pose::from_clip(&rig, clip, f64::from(clip.duration)).locals;
            let mut worst = 0.0f32;
            for (a, b) in first.iter().zip(&last) {
                for (x, y) in a
                    .translation
                    .iter()
                    .zip(&b.translation)
                    .chain(a.rotation.iter().zip(&b.rotation))
                    .chain(a.scale.iter().zip(&b.scale))
                {
                    worst = worst.max((x - y).abs());
                }
            }
            assert_eq!(first.len(), last.len());
            assert!(worst < 1e-6, "{} does not close: {worst}", clip.name);
        }
        let t = match clip.name.as_str() {
            "jump" => 0.15,
            "land" => 0.08,
            _ => 0.37,
        };
        let moved = Pose::from_clip(&rig, clip, t).locals;
        assert_ne!(moved, rest(), "{} moves something", clip.name);
        for other in common::clips() {
            assert_ne!(clip.name, other.name);
        }
    }
    assert_eq!(DIRECTIONS.len(), 8);
    for (suffix, _) in DIRECTIONS {
        let name = format!("{WALK}{suffix}");
        assert!(clips.iter().any(|c| c.name == name), "{name}");
    }
    // `walk` swings the legs in counter-phase.
    let posed = Pose::from_clip(&rig, &walk(), 0.25).locals;
    assert_ne!(posed[common::THIGH_L], posed[common::THIGH_R]);
}

/// Counts (AGENTS.md rule 18): what a step costs on the CPU for a rig of 104 joints, with
/// one state playing and while states crossfade every other step. The numbers are printed;
/// the bound is loose.
#[test]
fn counts_of_a_step() {
    let (sk, stance) = with_joints(104);
    let clips = locomotion_clips();
    let set = LocomotionClips::from_clips(&sk, &stance, &clips, &clip_infos(&clips));
    assert_eq!(sk.len(), 104);
    let mut locomotion = LocomotionState::default();
    let gait = moving(WALK_SPEED);
    for _ in 0..200 {
        let _ = locomotion.step(&set, &sk, &gait, DT_TEST);
    }
    let n = 2000;
    let start = Instant::now();
    for _ in 0..n {
        let out = locomotion.step(&set, &sk, &gait, DT_TEST);
        assert_eq!(out.palette(&sk).len(), 104);
    }
    let alone = start.elapsed().as_secs_f64() / f64::from(n) * 1e6;
    let still = Motion::default();
    let start = Instant::now();
    for i in 0..n {
        let out = locomotion.step(&set, &sk, if i % 4 < 2 { &gait } else { &still }, DT_TEST);
        // Each state lasts two steps; at the second the new one is 1/12 into its
        // crossfade, so both count (the walk was already playing when the loop began).
        if i % 4 == 3 {
            assert!(out.weights.len() >= 2, "{:?}", out.weights);
        }
    }
    let fading = start.elapsed().as_secs_f64() / f64::from(n) * 1e6;
    eprintln!(
        "counts: {} joints, {alone:.1} us per step with one state playing, {fading:.1} us \
         while states crossfade",
        sk.len()
    );
    assert!(alone < 4000.0 && fading < 8000.0, "{alone} {fading}");
}

/// A pack's graph may have a gait for a raised weapon: `aiming` is a parameter of the graph,
/// and a state with a condition on it plays while the input holds it, at the simulation's
/// speed over the clip's own. The engine's own graph declares the parameter and plays the same
/// with it either way.
#[test]
fn a_packs_graph_has_a_gait_for_aiming() {
    let mut text: serde_json::Value =
        serde_json::from_str(gamecraft_project::builtin_locomotion_text()).unwrap();
    text["states"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "aim_walk", "clip": "aim_walk", "fallback": ["walk"], "last_resort": "none",
            "rate": "speed_over_declared", "band": "stand"
        }));
    text["transitions"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "from": "*", "to": "aim_walk", "priority": 5, "when": [
                {"param": "aiming", "op": "==", "value": true},
                {"param": "speed_mps", "op": ">=", "value": 0.05},
                {"param": "upright", "op": ">=", "value": 0.725}
            ]
        }));
    let machine =
        gamecraft_world::statemachine::Machine::parse(&text.to_string(), "aimed").unwrap();
    let sk = common::skeleton();
    let mut clips = common::clips();
    clips.extend(locomotion_clips());
    let mut aimed = walk();
    aimed.name = "aim_walk".to_string();
    clips.push(aimed);
    let mut info = clip_infos(&clips);
    info.push((
        "aim_walk".to_string(),
        ClipInfo {
            speed_mps: Some(1.0),
            ..ClipInfo::default()
        },
    ));
    let stance = stance_clips(&sk.rig, &common::clips());
    let pack = LocomotionClips::from_clips_with(&sk, &stance, &clips, &info, &machine);
    let own = LocomotionClips::from_clips(&sk, &stance, &clips, &info);
    let playing = |set: &LocomotionClips, aiming: bool| {
        let mut locomotion = LocomotionState::default();
        let motion = Motion {
            aiming,
            ..moving(1.2)
        };
        let out = locomotion.step(set, &sk, &motion, DT_TEST);
        let report = locomotion.report(set).unwrap();
        let clip = report.layers.last().unwrap().clip.clone().unwrap();
        (clip, out.rate, bits(&out.palette(&sk)))
    };
    let (clip, rate, _) = playing(&pack, true);
    assert_eq!(clip, "aim_walk");
    assert!((rate - 1.2).abs() < 1e-6, "{rate}");
    let (clip, rate, _) = playing(&pack, false);
    assert_eq!(clip, WALK);
    assert!((rate - 1.2 / WALK_SPEED).abs() < 1e-6, "{rate}");
    assert_eq!(playing(&own, true), playing(&own, false));
}

/// A file with a `sprint` clip runs with a stride of its own from 4 m/s, down to 3.5 once it
/// does, and with its `run` below; the foot on the ground goes back as fast as the body goes
/// on, at every speed it plays at. A file without the clip runs as it always did and says
/// nothing of it.
#[test]
fn a_sprint_has_its_own_pace_and_its_foot_stays_put() {
    let sk = common::skeleton();
    let mut clips = common::clips();
    clips.extend(locomotion_clips());
    let mut info = clip_infos(&clips);
    let stance = stance_clips(&sk.rig, &common::clips());
    let without = LocomotionClips::from_clips(&sk, &stance, &clips, &info);
    clips.push(common::sprint());
    info.push((
        SPRINT.to_string(),
        ClipInfo {
            speed_mps: Some(common::SPRINT_SPEED),
            ..ClipInfo::default()
        },
    ));
    let with = LocomotionClips::from_clips(&sk, &stance, &clips, &info);
    assert!(with.sentences().is_empty(), "{:?}", with.sentences());
    assert!(without.sentences().is_empty(), "{:?}", without.sentences());
    let running = |speed_mps: f32| Motion {
        run: true,
        ..moving(speed_mps)
    };
    let mode = |set: &LocomotionClips, speeds: &[f32]| {
        let mut locomotion = LocomotionState::default();
        let mut last = None;
        for &speed in speeds {
            last = Some(
                locomotion
                    .step(set, &sk, &running(speed), DT_TEST)
                    .state
                    .mode,
            );
        }
        last.unwrap()
    };
    assert_eq!(mode(&with, &[3.9]), Mode::Run);
    assert_eq!(mode(&with, &[4.0]), Mode::Sprint);
    assert_eq!(mode(&with, &[4.0, 3.6]), Mode::Sprint);
    assert_eq!(mode(&with, &[4.0, 3.6, 3.4]), Mode::Run);
    assert_eq!(mode(&with, &[4.0, 3.4, 3.6]), Mode::Run);
    assert_eq!(mode(&without, &[5.0]), Mode::Run);
    let mut walking = LocomotionState::default();
    let out = walking.step(&with, &sk, &moving(5.0), DT_TEST);
    assert_eq!(out.state.mode, Mode::Move, "it runs only when asked to");

    let feet = [sk.joint("foot_l").unwrap(), sk.joint("foot_r").unwrap()];
    let ground = {
        // The rig's matrices are one a node, the skeleton's one a joint.
        let g = sk.rig.rest_space();
        feet.map(|f| g[sk.node(Some(f)).unwrap()].transform_point3(Vec3::ZERO).y)
    };
    for speed in [4.0, 5.0, 5.5, 7.0] {
        let mut locomotion = LocomotionState::default();
        let dt = 1.0 / 480.0;
        let (mut before, mut planted, mut worst) = (None, 0, 0.0f32);
        for _ in 0..960 {
            let out = locomotion.step(&with, &sk, &running(speed), dt);
            assert!((out.rate - speed / common::SPRINT_SPEED).abs() < 1e-5);
            let g = sk.globals(&out.drawn.pose);
            let now = feet.map(|f| g[f].transform_point3(Vec3::ZERO));
            let phase = (out.time_s / f64::from(common::SPRINT_PERIOD)) as f32;
            // Which feet are on the ground, a little inside the keys it lands and leaves at.
            let down = [0.0, 0.5].map(|offset| {
                let p = (phase + offset).rem_euclid(1.0);
                p > 0.005 && p < common::SPRINT_DUTY - 0.005
            });
            if let Some((was, was_down)) = before {
                let (was, was_down): ([Vec3; 2], [bool; 2]) = (was, was_down);
                for k in 0..2 {
                    if down[k] && was_down[k] {
                        assert!((now[k].y - ground[k]).abs() < 0.01, "{}", now[k].y);
                        // Back is +z: the foot stays put when it goes back at the speed.
                        let slide = (now[k].z - was[k].z) / dt as f32 - speed;
                        worst = worst.max(slide.abs());
                        planted += 1;
                    }
                }
            }
            before = Some((now, down));
        }
        eprintln!("{speed} m/s: {planted} planted steps, the foot slides {worst:.3} m/s at most");
        assert!(planted > 200, "{planted}");
        assert!(worst < 0.08 * speed, "{speed} m/s: slides {worst} m/s");
    }
}
