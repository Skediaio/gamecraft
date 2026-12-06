//! A synthetic walk for the tests of three crates (the retargeting of
//! `gamecraft-project`, the renderer's picture of it, the host's `anim.*` commands), included
//! by path. It is a walk of known numbers written as a BVH file, and the same walk as a glTF
//! animation on a rig with other rest rotations, a wrapper node and another unit, so that both
//! readers of a motion source must give the same clip.
//!
//! The capture, in the conventions of the BVH conversions of the CMU database: centimetres,
//! Y up, the body facing +Z, a T-pose at rest (the arms along X), the root `Hips` with six
//! channels, the other joints with `Zrotation Yrotation Xrotation`. One cycle of 1 s in 31
//! frames at 30 Hz: two steps of 60 cm, the root travelling 120 cm/s along +Z. Each foot is
//! planted for half the cycle and swings to its next plant for half: the left foot from 0 to
//! 0.5 s, the right from 0.5 to 1 s. The legs are solved with two bones in the sagittal
//! plane so a planted foot is still in the world to a micrometre while the root passes over
//! it; the arms counter-swing; the pelvis twists 4 degrees. Every joint turns about one axis,
//! so the Euler order of the file does not matter here. The thigh is 42.6 cm and the shin
//! 45.7: the canonical skeleton's two bones in its proportions, so the clip scales onto the
//! mannequin by 1 and keeps its 1.2 m/s (directions copied joint for joint bend a leg of
//! other proportions, and its planted foot slides).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::f64::consts::PI;

/// Frames in the cycle; the last is the first pose again, a cycle on.
pub const FRAMES: usize = 31;
pub const FPS: f64 = 30.0;
/// The root's speed, centimetres a second.
pub const SPEED_CMPS: f64 = 120.0;
/// The thigh and the shin, centimetres: the canonical skeleton's two bones in its
/// proportions, so that the walk scales onto the mannequin by 1.
pub const THIGH_CM: f64 = 42.62007;
pub const SHIN_CM: f64 = 45.73566;
/// The rig's leg, metres.
pub const SOURCE_LEG_M: f64 = (THIGH_CM + SHIN_CM) / 100.0;
/// The ankle joint over the ground, centimetres, and the hip joints over it (the leg is
/// solved from the hip joint, 2 cm beside the pelvis's middle and 6 cm under the root).
pub const ANKLE_CM: f64 = 8.0;
pub const HIP_JOINT_Y_CM: f64 = 82.0;
/// Where the left foot stands from 0 to 0.5 s, and the root at 0 s, centimetres along +Z.
pub const LEFT_PLANT_Z_CM: f64 = 30.0;
/// How high a swinging foot lifts, centimetres.
pub const LIFT_CM: f64 = 6.0;
/// The leg of the mannequin, metres (`canonical::THIGH_M + SHIN_M`), as the retargeting
/// measures it on the rest pose, and the speed the walk takes on it: the root's 120 cm/s
/// times the scale the retargeting applies.
pub const TARGET_LEG_M: f64 = 0.426 + 0.457;
pub const MANNEQUIN_LEG_M: f64 = 0.883_557_277;
pub const SPEED_MPS: f64 = SPEED_CMPS / 100.0 * MANNEQUIN_LEG_M / SOURCE_LEG_M;

/// A joint of the rig: its name, its parent (empty for the root), its offset from its
/// parent in centimetres, and how many channels it has (0 for a joint that does not move).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bone {
    pub name: &'static str,
    pub parent: &'static str,
    pub offset: [f64; 3],
    pub channels: usize,
}

/// The rig, parents first, in the order a BVH file lists it.
pub const RIG: &[Bone] = &[
    Bone {
        name: "Hips",
        parent: "",
        offset: [0.0, 0.0, 0.0],
        channels: 6,
    },
    Bone {
        name: "LHipJoint",
        parent: "Hips",
        offset: [2.0, -6.0, 0.0],
        channels: 0,
    },
    Bone {
        name: "LeftUpLeg",
        parent: "LHipJoint",
        offset: [0.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "LeftLeg",
        parent: "LeftUpLeg",
        offset: [0.0, -THIGH_CM, 0.0],
        channels: 3,
    },
    Bone {
        name: "LeftFoot",
        parent: "LeftLeg",
        offset: [0.0, -SHIN_CM, 0.0],
        channels: 3,
    },
    Bone {
        name: "LeftToeBase",
        parent: "LeftFoot",
        offset: [0.0, -5.0, 14.0],
        channels: 3,
    },
    Bone {
        name: "RHipJoint",
        parent: "Hips",
        offset: [-2.0, -6.0, 0.0],
        channels: 0,
    },
    Bone {
        name: "RightUpLeg",
        parent: "RHipJoint",
        offset: [0.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "RightLeg",
        parent: "RightUpLeg",
        offset: [0.0, -THIGH_CM, 0.0],
        channels: 3,
    },
    Bone {
        name: "RightFoot",
        parent: "RightLeg",
        offset: [0.0, -SHIN_CM, 0.0],
        channels: 3,
    },
    Bone {
        name: "RightToeBase",
        parent: "RightFoot",
        offset: [0.0, -5.0, 14.0],
        channels: 3,
    },
    Bone {
        name: "LowerBack",
        parent: "Hips",
        offset: [0.0, 10.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "Spine",
        parent: "LowerBack",
        offset: [0.0, 12.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "Spine1",
        parent: "Spine",
        offset: [0.0, 12.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "LeftShoulder",
        parent: "Spine1",
        offset: [2.5, 12.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "LeftArm",
        parent: "LeftShoulder",
        offset: [14.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "LeftForeArm",
        parent: "LeftArm",
        offset: [26.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "LeftHand",
        parent: "LeftForeArm",
        offset: [25.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "RightShoulder",
        parent: "Spine1",
        offset: [-2.5, 12.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "RightArm",
        parent: "RightShoulder",
        offset: [-14.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "RightForeArm",
        parent: "RightArm",
        offset: [-26.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "RightHand",
        parent: "RightForeArm",
        offset: [-25.0, 0.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "Neck",
        parent: "Spine1",
        offset: [0.0, 24.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "Neck1",
        parent: "Neck",
        offset: [0.0, 7.0, 0.0],
        channels: 3,
    },
    Bone {
        name: "Head",
        parent: "Neck1",
        offset: [0.0, 7.0, 0.0],
        channels: 3,
    },
];

/// The end sites of the rig: the joint they end and their offset from it, centimetres.
pub const END_SITES: &[(&str, [f64; 3])] = &[
    ("LeftToeBase", [0.0, -2.0, 7.0]),
    ("RightToeBase", [0.0, -2.0, 7.0]),
    ("LeftHand", [8.0, 0.0, 0.0]),
    ("RightHand", [-8.0, 0.0, 0.0]),
    ("Head", [0.0, 12.0, 0.0]),
];

/// A turn of one joint about one axis of its rest frame: the axis (0 x, 1 y, 2 z) and the
/// angle in degrees, counter-clockwise about the axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub axis: usize,
    pub deg: f64,
}

/// The time of `frame` in seconds.
pub fn time(frame: usize) -> f64 {
    frame as f64 / FPS
}

/// Where a foot's ankle stands in the world at `time`, centimetres, and how high it is
/// lifted. A foot is planted for half a cycle and swings on to its next plant for half: the
/// left foot from 0 to 0.5 s at [`LEFT_PLANT_Z_CM`], the right foot from 0.5 to 1 s at 60 cm
/// on; a swing lifts [`LIFT_CM`] at most.
pub fn ankle(side_is_left: bool, t: f64) -> ([f64; 3], f64) {
    let x = if side_is_left { 2.0 } else { -2.0 };
    let (plant, t_plant) = if side_is_left {
        (LEFT_PLANT_Z_CM, 0.0)
    } else {
        (LEFT_PLANT_Z_CM + 60.0, 0.5)
    };
    // Cycles before this one (a foot that has yet to plant is mid-swing of the cycle before).
    let p = t - t_plant;
    let cycle = if p < 0.0 { -1.0 } else { p.floor() };
    let q = p - cycle;
    if q < 0.5 {
        ([x, ANKLE_CM, plant + 120.0 * cycle], 0.0)
    } else {
        let s = 2.0 * q - 1.0;
        let lift = LIFT_CM * (PI * s).sin();
        (
            [x, ANKLE_CM + lift, plant + 120.0 * cycle + 120.0 * s],
            lift,
        )
    }
}

/// Where the root stands at `time`: 6 cm over the hip joints, travelling along +Z.
pub fn hips(t: f64) -> [f64; 3] {
    [0.0, HIP_JOINT_Y_CM + ANKLE_CM + 6.0, SPEED_CMPS * t]
}

/// The turn of each bone of [`RIG`] at `time`: `None` for a joint that does not move. The
/// legs by the two-bone solve (a turn forward about +X is negative: it takes down towards
/// -Z), the arms counter-swinging about Y, the pelvis twisting about Y.
pub fn turns(t: f64) -> Vec<Option<Turn>> {
    let mut out = vec![None; RIG.len()];
    let rad_to_deg = |rad: f64| rad * 180.0 / PI;
    for (left, side) in [(true, "Left"), (false, "Right")] {
        let ([_, ay, az], _) = ankle(left, t);
        let hip = [
            if left { 2.0 } else { -2.0 },
            HIP_JOINT_Y_CM + ANKLE_CM,
            hips(t)[2],
        ];
        let (dy, dz) = (hip[1] - ay, az - hip[2]);
        let (a, b) = (THIGH_CM, SHIN_CM);
        let d = (dy * dy + dz * dz).sqrt();
        let phi = dz.atan2(dy);
        let alpha = ((d * d + a * a - b * b) / (2.0 * d * a))
            .clamp(-1.0, 1.0)
            .acos();
        let beta = ((d * d + b * b - a * a) / (2.0 * d * b))
            .clamp(-1.0, 1.0)
            .acos();
        let (thigh, shin) = (phi + alpha, phi - beta);
        let solved = [
            (format!("{side}UpLeg"), thigh),
            (format!("{side}Leg"), shin - thigh),
            (format!("{side}Foot"), -shin),
        ];
        for (name, angle) in solved {
            if let Some(i) = RIG.iter().position(|b| b.name == name) {
                out[i] = Some(Turn {
                    axis: 0,
                    deg: rad_to_deg(-angle),
                });
            }
        }
    }
    let index = |name: &str| RIG.iter().position(|b| b.name == name);
    if let Some(i) = index("Hips") {
        out[i] = Some(Turn {
            axis: 1,
            deg: 4.0 * (2.0 * PI * t).sin(),
        });
    }
    // The left leg is ahead at 0 s, so the left arm is back then and the right one forward:
    // for an arm along either X, a turn about +Y by a positive angle swings it forward.
    let swing = 20.0 * (2.0 * PI * t).cos();
    for name in ["LeftArm", "RightArm"] {
        if let Some(i) = index(name) {
            out[i] = Some(Turn {
                axis: 1,
                deg: swing,
            });
        }
    }
    out
}

/// The three Euler numbers of a turn in the order `Zrotation Yrotation Xrotation`, degrees.
fn euler_zyx(turn: Option<Turn>) -> [f64; 3] {
    let mut e = [0.0; 3];
    if let Some(turn) = turn {
        e[2 - turn.axis] = turn.deg;
    }
    e
}

/// The walk as the text of a BVH file.
pub fn bvh() -> String {
    let mut text = String::from("HIERARCHY\n");
    fn write(text: &mut String, bone: &Bone, depth: usize) {
        let tabs = "\t".repeat(depth);
        let inner = "\t".repeat(depth + 1);
        text.push_str(&format!(
            "{tabs}{} {}\n{tabs}{{\n{inner}OFFSET {:.6} {:.6} {:.6}\n",
            if bone.parent.is_empty() {
                "ROOT"
            } else {
                "JOINT"
            },
            bone.name,
            bone.offset[0],
            bone.offset[1],
            bone.offset[2]
        ));
        if bone.channels > 0 {
            let names = if bone.channels == 6 {
                "Xposition Yposition Zposition Zrotation Yrotation Xrotation"
            } else {
                "Zrotation Yrotation Xrotation"
            };
            text.push_str(&format!("{inner}CHANNELS {} {names}\n", bone.channels));
        }
        for child in RIG.iter().filter(|b| b.parent == bone.name) {
            write(text, child, depth + 1);
        }
        for (joint, [x, y, z]) in END_SITES {
            if *joint == bone.name {
                text.push_str(&format!(
                    "{inner}End Site\n{inner}{{\n{inner}\tOFFSET {x:.6} {y:.6} {z:.6}\n{inner}}}\n"
                ));
            }
        }
        text.push_str(&format!("{tabs}}}\n"));
    }
    write(&mut text, &RIG[0], 0);
    text.push_str(&format!(
        "MOTION\nFrames: {FRAMES}\nFrame Time: {:.9}\n",
        1.0 / FPS
    ));
    for frame in 0..FRAMES {
        let t = time(frame);
        let [hx, hy, hz] = hips(t);
        text.push_str(&format!("{hx:.6} {hy:.6} {hz:.6}"));
        for (bone, turn) in RIG.iter().zip(turns(t)) {
            if bone.channels == 0 {
                continue;
            }
            for e in euler_zyx(turn) {
                text.push_str(&format!(" {e:.6}"));
            }
        }
        text.push('\n');
    }
    text
}

/// A quaternion (x, y, z, w) for a turn.
pub fn quat(turn: Turn) -> [f64; 4] {
    let (s, c) = (turn.deg * PI / 180.0 / 2.0).sin_cos();
    let mut q = [0.0; 4];
    q[turn.axis] = s;
    q[3] = c;
    q
}

/// The quaternion product `a * b`.
pub fn qmul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

/// `q` turned on a vector.
pub fn qrot(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let u = [q[0], q[1], q[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross(u, v);
    let t2 = cross(u, t);
    [
        v[0] + 2.0 * (q[3] * t[0] + t2[0]),
        v[1] + 2.0 * (q[3] * t[1] + t2[1]),
        v[2] + 2.0 * (q[3] * t[2] + t2[2]),
    ]
}

/// The rest rotation of joint `i` of the glTF version: 35 degrees about a tilted axis of its
/// own, so no two joints share a frame.
fn rest_of(i: usize) -> [f64; 4] {
    let a = i as f64 * 0.7;
    let v = [a.cos(), 1.0 + 0.3 * a.sin(), a.sin()];
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let (s, c) = (35.0_f64.to_radians() / 2.0).sin_cos();
    [v[0] / l * s, v[1] / l * s, v[2] / l * s, c]
}

/// The same walk as a glTF binary: the rig under a wrapper node that turns it to face -Z (180
/// degrees about Y) and scales centimetres to metres (0.01), every joint given a rest
/// rotation of its own with its children's offsets turned into the parent's rest frame, and
/// the animation `walk` keyed per frame with quaternions, so that the motion from the rest
/// pose is the BVH's, turned by the wrapper: the root's translation in the wrapper's frame
/// (centimetres), each joint's local rotation `R_parent_rest^-1 * motion * R_joint_rest`.
/// No skin and no mesh: a motion source, not a model.
pub fn gltf() -> Vec<u8> {
    use serde_json::{Value, json};
    let conj = |q: [f64; 4]| [-q[0], -q[1], -q[2], q[3]];
    // The rest rotation of each joint in the world of the rig: its own after its parent's
    // chain (the rig lists parents first).
    let mut rest_world: Vec<[f64; 4]> = Vec::with_capacity(RIG.len());
    for (i, bone) in RIG.iter().enumerate() {
        let own = rest_of(i);
        let parent = RIG
            .iter()
            .position(|b| b.name == bone.parent)
            .and_then(|p| rest_world.get(p).copied());
        rest_world.push(match parent {
            Some(p) => qmul(p, own),
            None => own,
        });
    }
    let index = |name: &str| -> usize { 1 + RIG.iter().position(|b| b.name == name).unwrap() };
    let mut nodes: Vec<Value> = vec![json!({
        "name": "Armature", "rotation": [0.0, 1.0, 0.0, 0.0], "scale": [0.01, 0.01, 0.01]
    })];
    for (i, bone) in RIG.iter().enumerate() {
        let mut node = json!({"name": bone.name, "rotation": rest_of(i).map(|c| c as f32)});
        match RIG.iter().position(|b| b.name == bone.parent) {
            Some(p) => {
                // The offset in the parent's rest frame, in the world of the rig.
                node["translation"] =
                    json!(qrot(conj(rest_world[p]), bone.offset).map(|c| c as f32));
            }
            None => node["translation"] = json!(hips(0.0).map(|c| c as f32)),
        }
        nodes.push(node);
    }
    // The end sites, as leaves a joint's bone runs to.
    for (n, (joint, offset)) in END_SITES.iter().enumerate() {
        let parent = index(joint);
        let parent_rest = rest_world[RIG.iter().position(|b| b.name == *joint).unwrap()];
        nodes.push(json!({
            "name": format!("{joint}_End"),
            "translation": qrot(conj(parent_rest), *offset).map(|c| c as f32),
        }));
        if nodes[parent].get("children").is_none() {
            nodes[parent]["children"] = json!([]);
        }
        nodes[parent]["children"]
            .as_array_mut()
            .unwrap()
            .push(json!(RIG.len() + 1 + n));
    }
    for bone in RIG {
        let child = index(bone.name);
        let parent = match RIG.iter().position(|b| b.name == bone.parent) {
            Some(p) => 1 + p,
            None => 0,
        };
        if nodes[parent].get("children").is_none() {
            nodes[parent]["children"] = json!([]);
        }
        nodes[parent]["children"]
            .as_array_mut()
            .unwrap()
            .push(json!(child));
    }
    let mut bin: Vec<u8> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut accessor = |component: u32,
                        kind: &str,
                        count: usize,
                        bytes: &[u8],
                        bounds: Option<(f64, f64)>|
     -> usize {
        let offset = bin.len();
        bin.extend_from_slice(bytes);
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()}));
        let mut accessor = json!({
            "bufferView": views.len() - 1, "componentType": component, "count": count, "type": kind
        });
        if let Some((min, max)) = bounds {
            accessor["min"] = json!([min]);
            accessor["max"] = json!([max]);
        }
        accessors.push(accessor);
        accessors.len() - 1
    };
    let f32s = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let times: Vec<f32> = (0..FRAMES).map(|f| time(f) as f32).collect();
    let last = times[times.len() - 1];
    let input = accessor(
        5126,
        "SCALAR",
        FRAMES,
        &f32s(&times),
        Some((0.0, last as f64)),
    );
    let mut samplers: Vec<Value> = Vec::new();
    let mut channels: Vec<Value> = Vec::new();
    let mut sampler_for = |values: Vec<f32>, kind: &str| -> usize {
        let output = accessor(5126, kind, FRAMES, &f32s(&values), None);
        samplers.push(json!({"input": input, "output": output}));
        samplers.len() - 1
    };
    let root: Vec<f32> = (0..FRAMES)
        .flat_map(|f| hips(time(f)).map(|c| c as f32))
        .collect();
    let s = sampler_for(root, "VEC3");
    channels.push(json!({"sampler": s, "target": {"node": index("Hips"), "path": "translation"}}));
    for (i, bone) in RIG.iter().enumerate() {
        if bone.channels == 0 {
            continue;
        }
        let parent_rest = match RIG.iter().position(|b| b.name == bone.parent) {
            Some(p) => rest_world[p],
            None => [0.0, 0.0, 0.0, 1.0],
        };
        let own_rest = rest_world[i];
        let values: Vec<f32> = (0..FRAMES)
            .flat_map(|f| {
                let motion = quat(turns(time(f))[i].unwrap_or(Turn { axis: 1, deg: 0.0 }));
                qmul(conj(parent_rest), qmul(motion, own_rest)).map(|c| c as f32)
            })
            .collect();
        let s = sampler_for(values, "VEC4");
        channels
            .push(json!({"sampler": s, "target": {"node": index(bone.name), "path": "rotation"}}));
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "animations": [{"name": "walk", "samplers": samplers, "channels": channels}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    pack_glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// A GLB of a JSON chunk and a BIN chunk: 12 bytes of header, then each chunk as its length,
/// its type and its bytes, padded to four.
fn pack_glb(json: &[u8], bin: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(28 + json.len() + bin.len() + 8);
    let json_len = (json.len() + 3) & !3;
    let bin_len = (bin.len() + 3) & !3;
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&(12 + 8 + json_len as u32 + 8 + bin_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_len as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(json);
    out.resize(out.len() + json_len - json.len(), b' ');
    out.extend_from_slice(&(bin_len as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(bin);
    out.resize(out.len() + bin_len - bin.len(), 0);
    out
}
