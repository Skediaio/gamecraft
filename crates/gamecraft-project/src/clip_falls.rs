//! The clips of a model's file that are falls (`docs/design/death.md`, *Choosing the fall*): one
//! named `fall_back`, `fall_front`, `fall_left` or `fall_right`, or one whose
//! `extras.gamecraft.fall` says where the head goes. What the file says of it, with the box
//! around the body in its last key, which the simulation lays the body by.

use std::collections::BTreeMap;

use gamecraft_math::DVec3;
use gamecraft_world::limits::{FALL_BOX_MAX_M, FALL_BOX_MIN_M, FALL_DOWN_MAX_S, FALL_DOWN_MIN_S};
use gamecraft_world::{BodySide, ClipFall, FallStance, LiesOn, ModelClip};
use serde_json::Value;

use crate::retarget::{Pose, Source};
use crate::skin::AnimationSummary;

/// The clips that are falls by their name, and where the head goes.
pub const FALL_CLIPS: [(&str, BodySide); 4] = [
    ("fall_back", BodySide::Back),
    ("fall_front", BodySide::Front),
    ("fall_left", BodySide::Left),
    ("fall_right", BodySide::Right),
];
/// How thick a limb is about its joint, metres: what the box is wider by than the joints.
pub const LIMB_RADIUS_M: f64 = 0.08;
/// How far the crown is over the joint at the base of the skull, metres.
const CROWN_M: f64 = 0.2;
/// The frames a second a clip is read at to find its last key.
const FPS: f64 = 60.0;
/// The most a front may lean and the body still lie on its side.
const ON_SIDE: f64 = 0.5;
/// The keys of `extras.gamecraft.fall`.
const KEYS: [&str; 6] = ["stance", "hit_from", "moving", "head", "lies", "down_s"];

/// What a file, or a recipe of a clip list, says of a fall: every key it gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FallSaid {
    pub stance: Option<Vec<FallStance>>,
    pub hit_from: Option<Vec<BodySide>>,
    pub moving: Option<bool>,
    pub head: Option<BodySide>,
    pub lies: Option<LiesOn>,
    pub down_s: Option<f64>,
}

impl FallSaid {
    /// What `value` (`extras.gamecraft.fall`) says; `Err` with the sentence.
    pub fn from_json(value: &Value) -> Result<FallSaid, String> {
        let object = value
            .as_object()
            .ok_or("`fall` is not an object like {\"head\": \"back\", \"down_s\": 0.9}")?;
        if let Some(key) = object.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!(
                "`fall.{key}` is not a key of a fall; the nearest is `{}`",
                gamecraft_world::statemachine::nearest(key, &KEYS).unwrap_or("head")
            ));
        }
        let down_s = match object.get("down_s") {
            None => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|s| (FALL_DOWN_MIN_S..=FALL_DOWN_MAX_S).contains(s))
                    .ok_or_else(|| {
                        format!(
                            "`fall.down_s` is not a number of seconds from {FALL_DOWN_MIN_S} to \
                             {FALL_DOWN_MAX_S}"
                        )
                    })?,
            ),
        };
        Ok(FallSaid {
            stance: list(object.get("stance"), "stance", "stand, crouch, prone")?,
            hit_from: list(
                object.get("hit_from"),
                "hit_from",
                "front, back, left, right",
            )?,
            moving: match object.get("moving") {
                None => None,
                Some(v) => Some(v.as_bool().ok_or("`fall.moving` is not true or false")?),
            },
            head: one(object.get("head"), "head", "front, back, left, right")?,
            lies: one(object.get("lies"), "lies", "prone, supine, side")?,
            down_s,
        })
    }

    /// The JSON of the keys it gives.
    pub fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        let mut put = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                out.insert(key.to_owned(), value);
            }
        };
        put("stance", self.stance.as_ref().map(|s| serde_json::json!(s)));
        put(
            "hit_from",
            self.hit_from.as_ref().map(|s| serde_json::json!(s)),
        );
        put("moving", self.moving.map(Value::from));
        put("head", self.head.map(|s| serde_json::json!(s)));
        put("lies", self.lies.map(|s| serde_json::json!(s)));
        put("down_s", self.down_s.map(Value::from));
        Value::Object(out)
    }

    /// The fall of the clip `name`, `duration_s` long (0: not known), whose last key is
    /// `last`; `None` for a clip that is no fall: it has no name of one and nothing says where
    /// its head goes.
    pub fn of_clip(&self, name: &str, duration_s: f64, last: Option<&LastKey>) -> Option<ClipFall> {
        let named = FALL_CLIPS
            .iter()
            .find(|(fall, _)| *fall == name.trim())
            .map(|(_, head)| *head);
        let head = self.head.or(named)?;
        let stance = self
            .stance
            .clone()
            .unwrap_or_else(|| vec![FallStance::Stand]);
        let length = if duration_s > 0.0 {
            duration_s
        } else {
            OWN_DOWN_S
        };
        Some(ClipFall {
            stance,
            hit_from: self
                .hit_from
                .clone()
                .unwrap_or_else(|| vec![head.opposite()]),
            moving: self.moving,
            head,
            lies: self
                .lies
                .or(last.map(|key| key.lies))
                .unwrap_or(match head {
                    BodySide::Front => LiesOn::Prone,
                    _ => LiesOn::Supine,
                }),
            down_s: self
                .down_s
                .unwrap_or(length)
                .clamp(FALL_DOWN_MIN_S, FALL_DOWN_MAX_S),
            size: last.map(|key| key.size),
        })
    }
}

/// How long a fall of an unknown length takes to the ground, seconds.
const OWN_DOWN_S: f64 = 0.9;

fn one<T: serde::de::DeserializeOwned>(
    value: Option<&Value>,
    key: &str,
    allowed: &str,
) -> Result<Option<T>, String> {
    value
        .map(|v| {
            serde_json::from_value(v.clone())
                .map_err(|_| format!("`fall.{key}` is {v}, not one of {allowed}"))
        })
        .transpose()
}

fn list<T: serde::de::DeserializeOwned>(
    value: Option<&Value>,
    key: &str,
    allowed: &str,
) -> Result<Option<Vec<T>>, String> {
    match one::<Vec<T>>(value, key, allowed) {
        Ok(Some(list)) if list.is_empty() => {
            Err(format!("`fall.{key}` is empty; give some of {allowed}"))
        }
        Err(_) => Err(format!("`fall.{key}` is not a list of {allowed}")),
        read => read,
    }
}

/// How a body lies in the last key of a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LastKey {
    /// The box around it: across the body, sole to crown, back to chest, metres.
    pub size: [f64; 3],
    /// What it lies on.
    pub lies: LiesOn,
}

/// The box around the canonical joints of the last frame of `source`, with
/// [`LIMB_RADIUS_M`] about each: its length runs from between the feet to the head, its width
/// along the shoulders. `names` gives the canonical name of a joint of the file that has
/// another. `None` for a body without a head, feet and shoulders of those names.
pub fn last_key(source: &Source, names: &BTreeMap<String, String>) -> Option<LastKey> {
    let pose: &Pose = source.poses.last()?;
    let mut joints: Vec<(&str, DVec3)> = Vec::new();
    for (joint, at) in source.joints.iter().zip(&pose.position) {
        let name = names
            .get(&joint.name)
            .map_or(joint.name.as_str(), String::as_str);
        if crate::canonical::is_canonical(name) && name != crate::canonical::ROOT {
            joints.push((name, DVec3::from_array(*at)));
        }
    }
    let at = |name: &str| joints.iter().find(|(n, _)| *n == name).map(|(_, p)| *p);
    let (head, left, right) = (at("head")?, at("foot_l")?, at("foot_r")?);
    let up = (head - 0.5 * (left + right)).try_normalize()?;
    let across = at("upperarm_r")? - at("upperarm_l")?;
    let across = (across - up * across.dot(up)).try_normalize()?;
    let back = across.cross(up);
    let axes = [across, up, back];
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let crown = head + up * (CROWN_M - LIMB_RADIUS_M);
    for point in joints.iter().map(|(_, p)| *p).chain([crown]) {
        for ((axis, lo), hi) in axes.iter().zip(&mut lo).zip(&mut hi) {
            let v = point.dot(*axis);
            *lo = lo.min(v - LIMB_RADIUS_M);
            *hi = hi.max(v + LIMB_RADIUS_M);
        }
    }
    let mut size = [0.0; 3];
    for ((size, lo), hi) in size.iter_mut().zip(&lo).zip(&hi) {
        *size = hi - lo;
    }
    let whole = size
        .iter()
        .all(|v| (FALL_BOX_MIN_M..=FALL_BOX_MAX_M).contains(v));
    whole.then_some(LastKey {
        size,
        lies: if back.y < -ON_SIDE {
            LiesOn::Supine
        } else if back.y > ON_SIDE {
            LiesOn::Prone
        } else {
            LiesOn::Side
        },
    })
}

/// What `extras.gamecraft.fall` of the animation `index` of `root` says: nothing where the file
/// says nothing, and the sentence where it cannot be read.
fn said_of(root: &Value, index: usize) -> Result<FallSaid, String> {
    root.get("animations")
        .and_then(|a| a.get(index))
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("gamecraft"))
        .and_then(|g| g.get("fall"))
        .map_or(Ok(FallSaid::default()), FallSaid::from_json)
}

/// Says of each of `animations`, in the file's order, whether it is a fall
/// ([`AnimationSummary::fall`]); the sentences of what could not be read.
pub fn mark_falls(
    animations: &mut [AnimationSummary],
    root: &Value,
    document: &gltf::Document,
    buffers: &[Option<Vec<u8>>],
) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut names: Option<BTreeMap<String, String>> = None;
    for (index, animation) in animations.iter_mut().enumerate() {
        let said = match said_of(root, index) {
            Ok(said) => said,
            Err(why) => {
                wrong.push(format!("clip `{}`: {why}", animation.name));
                continue;
            }
        };
        if said
            .of_clip(&animation.name, animation.duration_s, None)
            .is_none()
        {
            continue;
        }
        let names = names.get_or_insert_with(|| own_to_canonical(root));
        let last = Source::from_gltf(document, buffers, index, FPS)
            .ok()
            .and_then(|source| last_key(&source, names));
        if last.is_none() {
            wrong.push(format!(
                "clip `{}` is a fall whose last key has no head, feet and shoulders of the \
                 canonical skeleton: its body is laid in the engine's own box",
                animation.name
            ));
        }
        if animation.duration_s > FALL_DOWN_MAX_S && said.down_s.is_none() {
            wrong.push(format!(
                "clip `{}` is a fall of {:.1} s: the body is on the ground after {FALL_DOWN_MAX_S} \
                 s at the latest; say when it is in `fall.down_s`",
                animation.name, animation.duration_s
            ));
        }
        animation.fall = said.of_clip(&animation.name, animation.duration_s, last.as_ref());
    }
    wrong
}

/// The canonical name of each joint the file's skins name otherwise ([`crate::skin::name_map`]).
fn own_to_canonical(root: &Value) -> BTreeMap<String, String> {
    let skins = root
        .get("skins")
        .and_then(|s| s.as_array())
        .map_or(0, Vec::len);
    (0..skins)
        .flat_map(|skin| crate::skin::name_map_of(root, skin))
        .map(|(canonical, own)| (own, canonical))
        .collect()
}

/// A clip of a model's file as the simulation takes it.
pub fn clip_of(animation: &AnimationSummary) -> ModelClip {
    ModelClip {
        name: animation.name.clone(),
        duration_s: animation.duration_s,
        loops: animation.looped,
        fall: animation.fall.clone().map(Box::new),
    }
}

/// The JSON of a fall in `asset.list`.
pub fn fall_json(fall: &ClipFall) -> Value {
    serde_json::json!({
        "stance": fall.stance,
        "hit_from": fall.hit_from,
        "moving": fall.moving,
        "head": fall.head,
        "lies": fall.lies,
        "down_s": fall.down_s,
        "size": fall.size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retarget::{Rest, SourceJoint};

    /// A body on its back or on its face, its feet at the origin and its head to +z.
    fn lying(chest_up: bool) -> Source {
        // Chest up with the head to +z, the right side is to +x.
        let right = if chest_up { 1.0 } else { -1.0 };
        let at = [
            ("head", [0.0, 0.1, 1.6]),
            ("foot_l", [-0.1 * right, 0.1, 0.0]),
            ("foot_r", [0.1 * right, 0.1, 0.0]),
            ("upperarm_l", [-0.2 * right, 0.1, 1.4]),
            ("upperarm_r", [0.2 * right, 0.1, 1.4]),
        ];
        let pose = Rest {
            position: at.iter().map(|(_, p)| *p).collect(),
            rotation: vec![[0.0, 0.0, 0.0, 1.0]; at.len()],
        };
        Source {
            name: "fall".into(),
            times: vec![0.0],
            joints: at
                .iter()
                .map(|(name, _)| SourceJoint {
                    name: (*name).to_string(),
                    parent: None,
                })
                .collect(),
            rest: pose.clone(),
            poses: vec![pose],
            conventional_facing_deg: 0.0,
            notes: Vec::new(),
        }
    }

    #[test]
    fn the_last_key_gives_the_box_and_what_the_body_lies_on() {
        for (chest_up, lies) in [(true, LiesOn::Supine), (false, LiesOn::Prone)] {
            let key = last_key(&lying(chest_up), &BTreeMap::new()).unwrap();
            assert_eq!(key.lies, lies);
            let want = [0.4 + 0.16, 1.6 + CROWN_M + LIMB_RADIUS_M, 0.16];
            for (has, want) in key.size.iter().zip(want) {
                assert!((has - want).abs() < 1e-9, "{:?}", key.size);
            }
        }
        let mut headless = lying(true);
        headless.joints[0].name = "hat".into();
        assert_eq!(last_key(&headless, &BTreeMap::new()), None);
        let names = BTreeMap::from([("hat".to_string(), "head".to_string())]);
        assert!(last_key(&headless, &names).is_some(), "by its own name");
    }

    #[test]
    fn a_name_is_a_fall_and_the_file_says_more() {
        let none = FallSaid::default();
        assert_eq!(none.of_clip("walk", 1.0, None), None);
        let back = none.of_clip("fall_back", 5.0, None).unwrap();
        assert_eq!(back.head, BodySide::Back);
        assert_eq!(back.hit_from, vec![BodySide::Front]);
        assert_eq!((back.lies, back.down_s), (LiesOn::Supine, FALL_DOWN_MAX_S));
        assert!(back.is_valid());
        let said = FallSaid::from_json(&serde_json::json!({
            "stance": ["crouch"], "hit_from": ["left", "front"], "moving": true,
            "head": "right", "lies": "side", "down_s": 0.7
        }))
        .unwrap();
        assert_eq!(FallSaid::from_json(&said.to_json()).unwrap(), said);
        let fall = said.of_clip("tumble", 2.0, None).unwrap();
        assert_eq!((fall.head, fall.down_s), (BodySide::Right, 0.7));
        assert_eq!(fall.stance, vec![FallStance::Crouch]);
    }

    #[test]
    fn what_cannot_be_read_names_the_key() {
        for (value, key) in [
            (serde_json::json!({"hed": "back"}), "`head`"),
            (serde_json::json!({"head": "up"}), "`fall.head`"),
            (serde_json::json!({"stance": []}), "`fall.stance`"),
            (serde_json::json!({"hit_from": "front"}), "`fall.hit_from`"),
            (serde_json::json!({"down_s": 9}), "`fall.down_s`"),
            (serde_json::json!({"moving": 1}), "`fall.moving`"),
            (serde_json::json!(3), "`fall`"),
        ] {
            let why = FallSaid::from_json(&value).unwrap_err();
            assert!(why.contains(key), "{value}: {why}");
        }
    }
}
