//! Looping clips and blends of a model's animated nodes (`docs/design/clips.md`, *Looping
//! clips and blends*): what a clip's `extras.gamecraft` says of itself (`loop`, `blend_s`) and
//! the clip the asset autoplays are read from the file; and the pose a node takes under the
//! plays is a function of the plays and of the time alone. A looping clip is at the same pose
//! a cycle later; a played clip holds its last key; a clip that starts over another on the
//! same node blends in from the pose that showed, and the loop it cut takes over again with a
//! blend from the play's last pose. A clip of no length, a loop of one key, a blend longer
//! than the clip and a time that is not a number give a finite pose, never a panic. Nothing
//! here needs a GPU.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::keyframes::Trs;
use gamecraft_render::model::{self, Animation, ModelData, NodeClipPlay};
use gamecraft_render::playback::{self, BLEND_S, MAX_BLEND_S, MAX_LAYERS, NodePlay};
use gamecraft_render::{Clip, Play};
use gamecraft_world::EntityId;
use glam::Quat;
use serde_json::{Value, json};
use std::f32::consts::FRAC_1_SQRT_2;

const E: EntityId = EntityId(1);
/// The sail's node and the pennant's: 1 and 2, under the root.
const SAIL: usize = 1;
const PENNANT: usize = 2;

/// A small glTF file under construction: float accessors in one buffer.
struct File {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl File {
    fn new() -> Self {
        Self {
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    fn push(&mut self, values: &[f32], kind: &str, bounds: Option<[f32; 3]>) -> usize {
        let offset = self.bin.len();
        for v in values {
            self.bin.extend_from_slice(&v.to_le_bytes());
        }
        self.views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": self.bin.len() - offset,
        }));
        let mut accessor = json!({
            "bufferView": self.views.len() - 1,
            "componentType": 5126,
            "count": values.len() / match kind {
                "SCALAR" => 1,
                "VEC3" => 3,
                _ => 4,
            },
            "type": kind,
        });
        if let Some(b) = bounds {
            accessor["min"] = json!(b);
            accessor["max"] = json!(b.map(|c| c + 1.0));
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    /// A sampler that turns a node about the up axis: `deg` at each of `times`.
    fn turn(&mut self, times: &[f32], deg: &[f64]) -> Value {
        let values: Vec<f32> = deg.iter().flat_map(|&d| turn(d)).collect();
        let input = self.push(times, "SCALAR", None);
        let output = self.push(&values, "VEC4", None);
        json!({"input": input, "output": output, "interpolation": "LINEAR"})
    }

    /// A sampler that moves a node: `at` at each of `times`.
    fn slide(&mut self, times: &[f32], at: &[[f32; 3]]) -> Value {
        let values: Vec<f32> = at.iter().flat_map(|v| v.iter().copied()).collect();
        let input = self.push(times, "SCALAR", None);
        let output = self.push(&values, "VEC3", None);
        json!({"input": input, "output": output, "interpolation": "LINEAR"})
    }

    /// The file: a root `windmill` with a `sail` and a `pennant` (a cube each), the asset's
    /// `extras` and the `animations`.
    fn finish(mut self, asset_extras: Value, animations: Vec<Value>) -> Vec<u8> {
        let cube_at = |x: f32| -> Vec<f32> {
            let corner = |i: u32| [x + (i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32];
            [
                1, 0, 2, 3, 2, 0, 4, 5, 6, 7, 6, 5, 2, 0, 4, 6, 4, 0, 5, 1, 7, 3, 7, 1, 6, 7, 2, 3,
                2, 7, 0, 1, 4, 5, 4, 1,
            ]
            .iter()
            .flat_map(|&i| corner(i))
            .collect()
        };
        let p0 = self.push(&cube_at(0.0), "VEC3", Some([0.0; 3]));
        let p1 = self.push(&cube_at(2.0), "VEC3", Some([2.0, 0.0, 0.0]));
        let doc = json!({
            "asset": {"version": "2.0", "extras": asset_extras},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [
                {"name": "windmill", "children": [1, 2]},
                {"name": "sail", "mesh": 0},
                {"name": "pennant", "mesh": 1},
            ],
            "meshes": [
                {"primitives": [{"attributes": {"POSITION": p0}}]},
                {"primitives": [{"attributes": {"POSITION": p1}}]},
            ],
            "animations": animations,
            "buffers": [{"byteLength": self.bin.len()}],
            "bufferViews": self.views,
            "accessors": self.accessors,
        });
        gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&self.bin))
            .unwrap()
    }
}

/// A turn of `deg` about the up axis, as glTF's `(x, y, z, w)`.
fn turn(deg: f64) -> [f32; 4] {
    Quat::from_rotation_y((deg as f32).to_radians()).to_array()
}

/// The windmill's clips: `spin` (the sail, a full turn in 2 s), `wave` (the pennant, 20 cm
/// out and back in 1 s), `brake` (the sail held at 45 degrees for 0.3 s), `jolt` (the pennant
/// 10 cm out
/// from its first key, 0.2 s), `tick` (the sail at 90 degrees, one key at 0.5 s), `still`
/// (the sail at 45 degrees, one key at 0 s: a clip of no length) and `blip` (the sail turned
/// to 90 degrees in 0.05 s). `said` is what a clip's `extras.gamecraft` says: (clip, field,
/// value); `asset` is the asset's own `extras`.
fn windmill(said: &[(&str, &str, Value)], asset: Value) -> Vec<u8> {
    let mut f = File::new();
    let sampler = |f: &mut File, name: &str| match name {
        "spin" => f.turn(
            &[0.0, 0.5, 1.0, 1.5, 2.0],
            &[0.0, 90.0, 180.0, 270.0, 360.0],
        ),
        "wave" => f.slide(&[0.0, 0.5, 1.0], &[[0.0; 3], [0.2, 0.0, 0.0], [0.0; 3]]),
        "brake" => f.turn(&[0.0, 0.3], &[45.0, 45.0]),
        "jolt" => f.slide(&[0.0, 0.2], &[[0.1, 0.0, 0.0], [0.1, 0.0, 0.0]]),
        "tick" => f.turn(&[0.5], &[90.0]),
        "still" => f.turn(&[0.0], &[45.0]),
        "blip" => f.turn(&[0.0, 0.05], &[0.0, 90.0]),
        _ => panic!("no clip `{name}`"),
    };
    let animations = ["spin", "wave", "brake", "jolt", "tick", "still", "blip"]
        .iter()
        .map(|name| {
            let sampler = sampler(&mut f, name);
            let node = if matches!(*name, "wave" | "jolt") {
                PENNANT
            } else {
                SAIL
            };
            let path = if matches!(*name, "wave" | "jolt") {
                "translation"
            } else {
                "rotation"
            };
            let mut said_of = serde_json::Map::new();
            for (clip, field, value) in said {
                if *clip == *name {
                    said_of.insert((*field).to_string(), value.clone());
                }
            }
            let mut animation = json!({
                "name": name,
                "samplers": [sampler],
                "channels": [{"sampler": 0, "target": {"node": node, "path": path}}],
            });
            if !said_of.is_empty() {
                animation["extras"] = json!({"gamecraft": Value::Object(said_of)});
            }
            animation
        })
        .collect();
    f.finish(asset, animations)
}

/// The windmill as made: `spin`, `tick` and `still` loop, `brake` blends over 0.3 s, and the
/// asset autoplays `spin`.
fn file() -> Vec<u8> {
    windmill(
        &[
            ("spin", "loop", json!(true)),
            ("brake", "blend_s", json!(0.3)),
            ("tick", "loop", json!(true)),
            ("still", "loop", json!(true)),
        ],
        json!({"gamecraft": {"autoplay": "spin"}}),
    )
}

fn read(bytes: &[u8]) -> ModelData {
    model::parse(bytes, &|_: &str| None).expect("the file reads")
}

fn animation(data: &ModelData) -> &Animation {
    data.animation.as_ref().expect("animated")
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    // A quaternion and its negative turn the same: a blend's answer may come either way.
    let furthest = |b: [f32; 4]| {
        a.iter()
            .zip(b)
            .fold(0.0f32, |d, (x, y)| d.max((x - y).abs()))
    };
    furthest(b) < 1e-5 || furthest(b.map(|c| -c)) < 1e-5
}

/// A play by name of the clip `name`, as authored, from `start_s`.
fn by_name(name: &str, start_s: f64) -> Play {
    Play {
        entity: E,
        clip: Clip::named(name),
        start_s,
        fit_s: None,
        looped: false,
    }
}

/// Every play of `plays` on the model, as the renderer poses it: the autoplay first.
fn layers<'a>(a: &'a Animation, plays: &[Play]) -> Vec<NodePlay<'a>> {
    let mut out = Vec::new();
    if a.autoplay.is_some() {
        out.push(NodePlay::autoplay(a).expect("the autoplay clip"));
    }
    for play in plays {
        let clip = a
            .clip(play.clip.name(|n| a.clip(n).is_some()))
            .expect("the model has it");
        out.push(NodePlay::of(a, clip, play));
    }
    out
}

/// The sail's rotation in the pose of `plays` at `t`.
fn sail(a: &Animation, plays: &[Play], t: f64) -> [f32; 4] {
    playback::nodes(&a.rig, &layers(a, plays), t)[SAIL].rotation
}

/// The pennant's translation in the pose of `plays` at `t`.
fn pennant(a: &Animation, plays: &[Play], t: f64) -> [f32; 3] {
    playback::nodes(&a.rig, &layers(a, plays), t)[PENNANT].translation
}

/// The file says what loops, over how long a clip blends and which clip plays from the
/// start: `spin` loops and blends over the engine's 0.15 s, `brake` over the 0.3 s it names,
/// `wave` neither loops nor is autoplayed, and the asset's `autoplay` is `spin`. A word of
/// another kind, or a negative number, is as good as none; a blend longer
/// than the most is cut to it, and 0 is no blend (*below*); an `autoplay` that names no clip
/// of the file plays nothing and is said once.
#[test]
fn the_file_says_what_loops_what_blends_and_what_plays_from_the_start() {
    let data = read(&file());
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    let a = animation(&data);
    let (spin, wave, brake) = (
        a.clip("spin").unwrap(),
        a.clip("wave").unwrap(),
        a.clip("brake").unwrap(),
    );
    assert_eq!(
        a.play_of(spin),
        NodeClipPlay {
            looped: true,
            blend_s: BLEND_S as f32,
        }
    );
    assert_eq!(
        a.play_of(brake),
        NodeClipPlay {
            looped: false,
            blend_s: 0.3,
        }
    );
    assert_eq!(
        a.play_of(wave),
        NodeClipPlay::DEFAULT,
        "a clip the file says nothing of"
    );
    assert_eq!(a.autoplay, Some(spin), "the asset autoplays `spin`");
    // A clip that is not: the default, never a panic.
    assert_eq!(a.play_of(a.clips.len()), NodeClipPlay::DEFAULT);
    assert_eq!(a.rig.rest.len(), 3);
    assert_eq!(a.rig.parents, vec![None, Some(0), Some(0)]);

    // What is wrong in a file is as good as left out: a `loop` that is not true or false, a
    // `blend_s` that is not a positive number, an `autoplay` of another kind than a string.
    let data = read(&windmill(
        &[
            ("spin", "loop", json!("yes")),
            ("brake", "blend_s", json!(-1.0)),
            ("jolt", "blend_s", json!("0.2")),
            ("blip", "blend_s", json!(1e9)),
        ],
        json!({"gamecraft": {"autoplay": 3}}),
    ));
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    let a = animation(&data);
    assert!(!a.play_of(a.clip("spin").unwrap()).looped);
    assert_eq!(a.play_of(a.clip("brake").unwrap()).blend_s, BLEND_S as f32);
    assert_eq!(a.play_of(a.clip("jolt").unwrap()).blend_s, BLEND_S as f32);
    assert_eq!(
        f64::from(a.play_of(a.clip("blip").unwrap()).blend_s),
        MAX_BLEND_S,
        "cut to the most"
    );
    assert_eq!(a.autoplay, None);
    // An `autoplay` that names no clip of the file: said, and nothing plays.
    let data = read(&windmill(&[], json!({"gamecraft": {"autoplay": "spn"}})));
    assert_eq!(
        data.warnings,
        vec![
            "asset.extras.gamecraft.autoplay names `spn`, which is no clip of the file; nothing \
             plays from the start of the world"
        ]
    );
    assert_eq!(animation(&data).autoplay, None);
    // An empty name, or no word at all, is as good as none and says nothing.
    for asset in [json!({}), json!({"gamecraft": {"autoplay": "  "}})] {
        let data = read(&windmill(&[], asset));
        assert!(data.warnings.is_empty(), "{:?}", data.warnings);
        assert_eq!(animation(&data).autoplay, None);
    }
}

/// [`windmill`] with what the clips and the asset say.
/// The clip the asset autoplays plays from the start of the clock, at its phase: a looping
/// clip of 2 s is at 90 degrees at 0.5 s and at 2.5 s alike, at 180 at 1 s and at 3 s, and a
/// long-running loop keeps its phase (a day and half a second on it is at 90 degrees again).
/// A clip that does not loop holds its last key from its end on; a play by name of a looping
/// clip loops by the file's word, without the host's; a play fitted to the simulation's
/// numbers ends with them whatever the file says.
#[test]
fn a_looping_clip_is_at_the_same_pose_a_cycle_later_and_a_played_one_holds_its_last_key() {
    let data = read(&file());
    let a = animation(&data);
    // The autoplay alone: nothing else is played.
    assert!(near(sail(a, &[], 0.0), turn(0.0)));
    assert!(near(sail(a, &[], 0.5), turn(90.0)));
    assert!(near(sail(a, &[], 2.5), turn(90.0)), "a cycle later");
    assert!(near(sail(a, &[], 1.0), turn(180.0)));
    assert!(near(sail(a, &[], 3.0), turn(180.0)));
    assert!(near(sail(a, &[], 2.0), turn(0.0)), "the loop starts over");
    assert!(
        (sail(a, &[], 86_400.5)[1] - FRAC_1_SQRT_2).abs() < 1e-4,
        "a day on"
    );
    // Before the clock, and at a time that is not a number: at rest.
    assert_eq!(sail(a, &[], -0.5), a.rig.rest[SAIL].rotation);
    assert_eq!(sail(a, &[], f64::NAN), a.rig.rest[SAIL].rotation);
    // The pennant is at rest while nothing plays it; `wave` moves it out and back, and holds
    // its last key (the rest) from its end on. The first play on a node blends with nothing.
    assert_eq!(pennant(a, &[], 0.25), a.rig.rest[PENNANT].translation);
    let wave = [by_name("wave", 7.0)];
    assert!((pennant(a, &wave, 7.25)[0] - 0.1).abs() < 1e-6);
    assert!((pennant(a, &wave, 7.5)[0] - 0.2).abs() < 1e-6);
    assert_eq!(pennant(a, &wave, 8.0), [0.0; 3], "home at its end");
    assert_eq!(pennant(a, &wave, 9.0), [0.0; 3], "its last key holds");
    // A play of `jolt`, whose first key is not the rest pose, starts at its first key: with
    // nothing showing under it there is nothing to blend from.
    let jolt = [by_name("jolt", 7.0)];
    assert_eq!(pennant(a, &jolt, 7.0), [0.1, 0.0, 0.0]);
    assert_eq!(pennant(a, &jolt, 7.1), [0.1, 0.0, 0.0]);
    // A play by name of a looping clip loops by the file's word, without the host's: from
    // 5.0 s, the sail is at 90 degrees at 5.5 s.
    let spin = [by_name("spin", 5.0)];
    assert!(near(sail(a, &spin, 5.5), turn(90.0)));
    // Fitted to the simulation's numbers, a play ends with them whatever the file says.
    let mut fitted = by_name("spin", 5.0);
    fitted.fit_s = Some(0.5);
    let plays = layers(a, std::slice::from_ref(&fitted));
    assert!(
        !plays[1].looped,
        "a fitted play is never looped by the file"
    );
    assert!(!plays[1].live(5.6) && plays[1].live(5.4));
    // The host's word loops any play.
    let mut host = by_name("wave", 7.0);
    host.looped = true;
    let plays = layers(a, std::slice::from_ref(&host));
    assert!(plays[1].looped && plays[1].live(100.0));
}

/// A clip that starts while another plays on the same node blends in from the pose that
/// showed, over its blend: `brake` (the sail held at 45 degrees, 0.3 s, blending over 0.3 s)
/// over the spinning sail from 5.0 s, where the sail is at 180 degrees. At the start the sail
/// is where the loop has it; a quarter into the blend it is a quarter of the way from 180
/// degrees to 45 (146.25), at its midpoint half way (112.5), from the end of the blend on 45;
/// and the pennant, which `brake` does not key, goes on with its own play. The loop `brake`
/// cut takes over when it ends (5.3 s) with a blend from the pose it ended on: half way
/// through the sail's own 0.15 s blend (5.375 s) half way from 45 degrees to where the loop
/// is then (247.5 degrees, by the short arc -112.5), so -33.75; and from 5.45 s on where the
/// loop has it. (No pose a blend here starts from is exactly a half turn from where it
/// goes: there the short arc is either way, by the sign of a rounding error.)
#[test]
fn a_clip_over_a_playing_loop_blends_in_and_the_loop_takes_over_blended() {
    let data = read(&file());
    let a = animation(&data);
    let brake = [by_name("brake", 5.0)];
    assert!(
        near(sail(a, &brake, 4.999), turn(179.82)),
        "the loop before"
    );
    assert!(
        near(sail(a, &brake, 5.0), turn(180.0)),
        "the start is the loop's pose"
    );
    // From the pose that showed (the loop at 5.0 s: 180 degrees) to `brake`'s own.
    assert!(
        near(sail(a, &brake, 5.075), turn(146.25)),
        "a quarter of the blend"
    );
    assert!(
        near(sail(a, &brake, 5.15), turn(112.5)),
        "half way is between the two"
    );
    assert!(near(sail(a, &brake, 5.225), turn(78.75)));
    assert!(
        near(sail(a, &brake, 5.3), turn(45.0)),
        "held from the end of the blend"
    );
    // The pennant is not `brake`'s: it plays its own clip undisturbed.
    let both = [by_name("brake", 5.0), by_name("wave", 5.0)];
    assert!((pennant(a, &both, 5.5)[0] - 0.2).abs() < 1e-6);
    assert!(near(sail(a, &both, 5.15), turn(112.5)));
    // The loop takes over at 5.3 s with a blend from the pose that showed: 45 degrees.
    assert!(near(sail(a, &brake, 5.375), turn(-33.75)), "half way back");
    assert!(
        near(sail(a, &brake, 5.45), turn(261.0)),
        "the loop from then on"
    );
    assert!(
        near(sail(a, &brake, 5.5), turn(270.0)),
        "as if nothing played"
    );
    // Without a blend (the clip says 0 s) the clip takes over at once, and the loop again.
    let data = read(&windmill(
        &[
            ("spin", "loop", json!(true)),
            ("brake", "blend_s", json!(0.0)),
        ],
        json!({"gamecraft": {"autoplay": "spin"}}),
    ));
    let a = animation(&data);
    assert!(near(sail(a, &brake, 5.001), turn(45.0)), "no blend");
    assert!(near(sail(a, &brake, 5.3), turn(45.0)));
    // 1 ms into the sail's blend from 45 degrees to where the loop is (234.18 degrees, by
    // the short arc -125.82, 170.82 degrees away): a 150th of the way.
    let expected = 45.0 - 170.82 * (0.001 / 0.15);
    assert!(near(sail(a, &brake, 5.301), turn(expected)), "back at once");
}

/// Two clips that start at one instant stack in the order they came: each blends in over the
/// one before. An ended play is kept only for a hand-over: one that ended with nothing
/// playing under it is forgotten as before, and one that ended over a loop stays until the
/// loop's blend from it is over, and only while they key a node in common.
#[test]
fn plays_stack_in_order_and_an_ended_one_stays_only_for_the_hand_over() {
    let data = read(&file());
    let a = animation(&data);
    let plays = [by_name("brake", 5.0), by_name("spin", 5.0)];
    // `brake` takes the sail from the loop at once (no blend yet at its first instant), and
    // the named `spin` takes it from `brake`.
    assert!(near(sail(a, &plays, 5.0), turn(180.0)));
    // 75 ms on: the named `spin` (at 13.5 degrees) is half way over the pose that showed
    // when it took the sail, the loop at 5.0 s kept where it was (180 degrees; `brake` had
    // not moved it yet): 96.75.
    assert!(near(sail(a, &plays, 5.075), turn(96.75)));
    assert!(
        near(sail(a, &plays, 5.3), turn(54.0)),
        "the named spin from its blend's end"
    );
    assert!(near(sail(a, &plays, 7.0), turn(0.0)), "and it starts over");

    // An ended play is kept only for a hand-over.
    let (wave, brake) = (by_name("wave", 7.0), by_name("brake", 5.0));
    let plays = layers(a, &[wave, brake.clone()]);
    assert_eq!(plays.len(), 3, "the autoplay, then the two plays");
    assert!(
        !playback::wanted(&plays, 1, 8.0),
        "`wave` ended: nothing under it"
    );
    assert!(!playback::wanted(&plays, 1, 8.5));
    assert!(playback::wanted(&plays, 1, 7.5), "`wave` plays");
    assert!(playback::wanted(&plays, 1, 6.0), "not started yet");
    assert!(
        playback::wanted(&plays, 2, 5.3),
        "`brake` just ended over the loop"
    );
    assert!(playback::wanted(&plays, 2, 5.449));
    assert!(!playback::wanted(&plays, 2, 5.46), "the hand-over is over");
    assert!(
        !playback::wanted(&plays, 2, f64::NAN),
        "no time: nothing is kept"
    );
    // Without the autoplay, `brake` ending has nothing under it.
    let data = read(&windmill(&[], json!({})));
    let b = animation(&data);
    let plays = layers(b, &[brake]);
    assert_eq!(plays.len(), 1);
    // Past its end (0.3 s as the file's single precision gives it is a hair over 0.3).
    assert!(!playback::wanted(&plays, 0, 5.31), "ended over nothing");
    assert!(playback::wanted(&plays, 0, 5.2));
    // A clip of no length, looping, is its one key at any time.
    let still = [by_name("still", 3.0)];
    assert!(near(sail(a, &still, 3.2), turn(45.0)));
    assert!(near(sail(a, &still, 1000.0), turn(45.0)));
}

/// A loop of one key, a blend longer than the clip, a stack deeper than the most and times
/// that are not numbers: every pose is finite and nothing panics. A clip shorter than its
/// blend is cut short where it ends, and the hand-over starts from what it showed then.
#[test]
fn a_hostile_clip_or_time_gives_a_finite_pose() {
    let data = read(&windmill(
        &[
            ("spin", "loop", json!(true)),
            ("tick", "loop", json!(true)),
            ("blip", "blend_s", json!(5.0)),
        ],
        json!({"gamecraft": {"autoplay": "spin"}}),
    ));
    let a = animation(&data);
    // `tick`: one key at 0.5 s, looping: the sail at 90 degrees whatever the time, from the
    // end of its blend in.
    let tick = [by_name("tick", 4.0)];
    for t in [4.2, 4.5, 4.6, 5.0, 100.0, 86_400.25] {
        assert!(near(sail(a, &tick, t), turn(90.0)), "{t}");
    }
    // `blip`: 0.05 s long, blending over 5 s: at 40 ms it is 0.8 % of the way from where the
    // loop stood (180 degrees) to its own 72 degrees.
    let blip = [by_name("blip", 5.0)];
    assert!(near(sail(a, &blip, 5.04), turn(179.136)));
    // It ends at 5.05 s, 1 % into its blend: the loop takes over from what it showed then
    // (179.1 degrees), and 10 ms on is a fifteenth of the way from there to where it is
    // (190.8 degrees).
    assert!(near(sail(a, &blip, 5.06), turn(179.88)));
    // A play that starts at a time that is not a number never starts.
    let nan = by_name("brake", f64::NAN);
    let plays = layers(a, std::slice::from_ref(&nan));
    assert!(
        near(sail(a, std::slice::from_ref(&nan), 5.0), turn(180.0)),
        "only the autoplay"
    );
    assert!(!playback::wanted(&plays, 1, 5.0));
    // A time that is not a number: the rest pose.
    assert_eq!(playback::nodes(&a.rig, &plays, f64::NAN), a.rig.rest);
    // A stack deeper than the most: the pose stays finite.
    let many: Vec<Play> = (0..(MAX_LAYERS + 4))
        .map(|i| {
            by_name(
                if i.is_multiple_of(2) { "brake" } else { "spin" },
                5.0 + i as f64 * 0.3,
            )
        })
        .collect();
    let plays = layers(a, &many);
    assert_eq!(plays.len(), MAX_LAYERS + 5);
    let out = playback::nodes(&a.rig, &plays, 9.0);
    assert!(out.iter().all(Trs::is_finite));
    // Every number is finite for a sweep of times with every clip playing at once.
    let all: Vec<Play> = ["wave", "brake", "jolt", "tick", "blip", "spin", "still"]
        .iter()
        .enumerate()
        .map(|(i, name)| by_name(name, 5.0 + i as f64 * 0.07))
        .collect();
    let plays = layers(a, &all);
    for step in 0..=400 {
        let t = 4.9 + step as f64 * 0.01;
        let out = playback::nodes(&a.rig, &plays, t);
        assert_eq!(out.len(), a.rig.rest.len());
        assert!(out.iter().all(Trs::is_finite), "{t}: {out:?}");
        for i in 1..plays.len() {
            let _ = playback::wanted(&plays, i, t);
        }
    }
}

/// The clip maths themselves: a node is sampled from its own channels only, as the whole rig
/// is; a node no channel of the clip moves keeps its rest transform.
#[test]
fn a_node_is_sampled_as_the_whole_rig_samples_it() {
    let data = read(&file());
    let a = animation(&data);
    let spin = &a.clips[a.clip("spin").unwrap()];
    let whole = gamecraft_render::keyframes::sample(&a.rig, spin, 0.75, true);
    assert_eq!(
        gamecraft_render::keyframes::sample_node(&a.rig, spin, 2.75, true, SAIL),
        whole[SAIL]
    );
    assert_eq!(
        gamecraft_render::keyframes::sample_node(&a.rig, spin, 0.25, false, PENNANT),
        a.rig.rest[PENNANT],
        "a node the clip does not key"
    );
}
