//! The bone map: which joint of a motion file is which joint of the skeleton, found by name.
//!
//! A file names its joints as its software wrote them. A *scheme* is one such naming: the
//! canonical names, the ones of the BVH conversions of the CMU database, Mixamo's, VRM's, and
//! 3ds Max Biped's. A name is matched without its case and without its separators (`_`, `-`,
//! `.`, `:` and spaces), and a scheme may add a rule of its own (Mixamo's `mixamorig:`
//! prefix, Biped's `Bip01`, VRM's `J_Bip_C_`). A map given as data (`{"their name":
//! "canonical name"}`, the form of a `<model>.joints.json`) adds to the scheme and overrides
//! it. Whatever the file's joints are called that no rule knows stays unmapped and is said so
//! in the report; a joint of the body a clip must move that stays unmapped refuses the clip,
//! naming it.

use std::collections::BTreeMap;

use gamecraft_world::statemachine::nearest;

use super::Target;

/// The joints a locomotion clip moves: the root, the head, and a thigh, a calf and a foot on
/// each side. A motion file that maps none of its joints onto one of them is refused.
pub const REQUIRED: &[&str] = &[
    "pelvis", "head", "thigh_l", "calf_l", "foot_l", "thigh_r", "calf_r", "foot_r",
];

/// The naming schemes a motion file may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    /// GameCraft's own joint names.
    Canonical,
    /// The BVH conversions of the CMU Graphics Lab database (cgspeed): `Hips`, `LeftUpLeg`,
    /// `LeftLeg`, `LeftFoot`, `LeftToeBase`, `LowerBack`, `Spine`, `Spine1`.
    Cmu,
    /// Mixamo's FBX and BVH exports: `mixamorig:Hips`, `mixamorig:LeftUpLeg`, `Spine`,
    /// `Spine1`, `Spine2`.
    Mixamo,
    /// VRM 0.x (`J_Bip_C_Hips`, `J_Bip_L_UpperLeg`) and VRM 1.0 (`hips`, `leftUpperLeg`).
    Vrm,
    /// 3ds Max Biped: `Bip01 Pelvis`, `Bip01 L Thigh`, `Bip01 L Calf`, `Bip01 L Foot`.
    Biped,
}

impl Scheme {
    /// Every scheme, in the order they are tried when one is not given.
    pub const ALL: &'static [Scheme] = &[
        Scheme::Canonical,
        Scheme::Cmu,
        Scheme::Mixamo,
        Scheme::Vrm,
        Scheme::Biped,
    ];

    /// Its name, as a recipe and a command give it.
    pub fn name(self) -> &'static str {
        match self {
            Scheme::Canonical => "canonical",
            Scheme::Cmu => "cmu",
            Scheme::Mixamo => "mixamo",
            Scheme::Vrm => "vrm",
            Scheme::Biped => "biped",
        }
    }

    /// The scheme of a name; `None` for another word.
    pub fn parse(word: &str) -> Option<Scheme> {
        let word = word.trim();
        Scheme::ALL
            .iter()
            .copied()
            .find(|s| s.name().eq_ignore_ascii_case(word))
    }

    /// The names of the schemes, to offer in an error.
    pub fn names() -> String {
        Scheme::ALL
            .iter()
            .map(|s| s.name())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The canonical joint that `name` names under this scheme; `None` when the name is no
    /// joint the scheme knows.
    pub fn canonical(self, name: &str) -> Option<&'static str> {
        match self {
            Scheme::Canonical => crate::canonical::JOINTS
                .iter()
                .find(|(joint, _)| same_key(joint, name))
                .map(|(joint, _)| *joint),
            Scheme::Cmu => cmu_or_mixamo(name, false),
            Scheme::Mixamo => cmu_or_mixamo(name, true),
            Scheme::Vrm => vrm(name),
            Scheme::Biped => biped(name),
        }
    }
}

/// The canonical names of a joint with a left and a right version, by the part of the body
/// they name under the CMU, Mixamo, VRM and Biped schemes.
const SIDED: &[(&str, &str, &str)] = &[
    ("thigh", "thigh_l", "thigh_r"),
    ("calf", "calf_l", "calf_r"),
    ("foot", "foot_l", "foot_r"),
    ("ball", "ball_l", "ball_r"),
    ("clavicle", "clavicle_l", "clavicle_r"),
    ("upperarm", "upperarm_l", "upperarm_r"),
    ("lowerarm", "lowerarm_l", "lowerarm_r"),
    ("hand", "hand_l", "hand_r"),
    ("thumb01", "thumb_01_l", "thumb_01_r"),
    ("thumb02", "thumb_02_l", "thumb_02_r"),
    ("thumb03", "thumb_03_l", "thumb_03_r"),
    ("index01", "index_01_l", "index_01_r"),
    ("index02", "index_02_l", "index_02_r"),
    ("index03", "index_03_l", "index_03_r"),
    ("middle01", "middle_01_l", "middle_01_r"),
    ("middle02", "middle_02_l", "middle_02_r"),
    ("middle03", "middle_03_l", "middle_03_r"),
    ("ring01", "ring_01_l", "ring_01_r"),
    ("ring02", "ring_02_l", "ring_02_r"),
    ("ring03", "ring_03_l", "ring_03_r"),
    ("pinky01", "pinky_01_l", "pinky_01_r"),
    ("pinky02", "pinky_02_l", "pinky_02_r"),
    ("pinky03", "pinky_03_l", "pinky_03_r"),
];

fn sided(part: &str, left: bool) -> Option<&'static str> {
    SIDED
        .iter()
        .find(|(p, _, _)| *p == part)
        .map(|(_, l, r)| if left { *l } else { *r })
}

/// A name without its case and separators: `LeftUpLeg`, `left_up_leg` and `LEFT-UP-LEG`
/// are one key.
fn key(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '_' | '-' | '.' | ':' | ' '))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Whether two names have one key, without building it.
fn same_key(a: &str, b: &str) -> bool {
    plain(a).eq(plain(b))
}

/// A name's letters without its separators, in lowercase.
fn plain(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars()
        .filter(|c| !matches!(c, '_' | '-' | '.' | ':' | ' '))
        .flat_map(|c| c.to_lowercase())
}

/// The CMU and the Mixamo names, which are one naming with another spine and a prefix.
fn cmu_or_mixamo(name: &str, mixamo: bool) -> Option<&'static str> {
    let key = key(name);
    let key = key.strip_prefix("mixamorig").unwrap_or(&key);
    let (left, rest) = if let Some(rest) = key.strip_prefix("left") {
        (true, rest)
    } else if let Some(rest) = key.strip_prefix("right") {
        (false, rest)
    } else {
        return match key {
            "hips" => Some("pelvis"),
            "neck" => Some("neck_01"),
            "neck1" => Some("neck_02"),
            "head" | "headend" | "headtop" => Some("head"),
            "lowerback" if !mixamo => Some("spine_01"),
            "spine" if mixamo => Some("spine_01"),
            "spine1" if mixamo => Some("spine_02"),
            "spine2" if mixamo => Some("spine_03"),
            "spine3" if mixamo => Some("spine_04"),
            "spine" => Some("spine_02"),
            "spine1" => Some("spine_03"),
            "spine2" => Some("spine_04"),
            "spine3" => Some("spine_05"),
            _ => None,
        };
    };
    let part = match rest {
        "upleg" => "thigh",
        "leg" => "calf",
        "foot" => "foot",
        "toebase" | "toebaseend" | "toeend" => "ball",
        "shoulder" => "clavicle",
        "arm" => "upperarm",
        "forearm" => "lowerarm",
        "hand" | "handend" => "hand",
        other => finger(other)?,
    };
    sided(part, left)
}

/// The part of a finger's name after the hand (`handthumb1`): the canonical finger's.
fn finger(rest: &str) -> Option<&'static str> {
    let rest = rest.strip_prefix("hand")?;
    let (finger, digit) = rest.split_at(rest.len().saturating_sub(1));
    let digit = digit.chars().next()?;
    if !matches!(digit, '1'..='3') {
        return None;
    }
    let finger = match finger {
        "thumb" => "thumb",
        "index" => "index",
        "middle" => "middle",
        "ring" => "ring",
        "pinky" => "pinky",
        _ => return None,
    };
    // `thumb1` is `thumb01`: the number as the scheme's two digits.
    Some(match (finger, digit) {
        ("thumb", '1') => "thumb01",
        ("thumb", '2') => "thumb02",
        ("thumb", '3') => "thumb03",
        ("index", '1') => "index01",
        ("index", '2') => "index02",
        ("index", '3') => "index03",
        ("middle", '1') => "middle01",
        ("middle", '2') => "middle02",
        ("middle", '3') => "middle03",
        ("ring", '1') => "ring01",
        ("ring", '2') => "ring02",
        ("ring", '3') => "ring03",
        ("pinky", '1') => "pinky01",
        ("pinky", '2') => "pinky02",
        ("pinky", '3') => "pinky03",
        _ => return None,
    })
}

/// VRM's names: `J_Bip_C_Hips` to `J_Bip_L_UpperLeg`, and VRM 1.0's `hips`,
/// `leftUpperLeg`. The fingers of VRM 0.x are not mapped.
fn vrm(name: &str) -> Option<&'static str> {
    let key = key(name);
    let key = key.strip_prefix("jbip").unwrap_or(&key);
    let (side, rest) = if let Some(rest) = key.strip_prefix("left") {
        ("l", rest)
    } else if let Some(rest) = key.strip_prefix("right") {
        ("r", rest)
    } else if let Some(rest) = key.strip_prefix('l') {
        ("l", rest)
    } else if let Some(rest) = key.strip_prefix('r') {
        ("r", rest)
    } else if let Some(rest) = key.strip_prefix('c') {
        ("c", rest)
    } else {
        ("", key)
    };
    match (side, rest) {
        (_, "hips") => Some("pelvis"),
        (_, "spine") => Some("spine_01"),
        (_, "chest") => Some("spine_02"),
        (_, "upperchest") => Some("spine_03"),
        (_, "neck") => Some("neck_01"),
        (_, "head") => Some("head"),
        ("l" | "r", part) => {
            let part = match part {
                "shoulder" => "clavicle",
                "upperarm" => "upperarm",
                "lowerarm" => "lowerarm",
                "hand" => "hand",
                "upperleg" => "thigh",
                "lowerleg" => "calf",
                "foot" => "foot",
                "toes" => "ball",
                _ => return None,
            };
            sided(part, side == "l")
        }
        _ => None,
    }
}

/// Biped's names: `Bip01 Pelvis`, `Bip01 L Thigh`, `Bip01 Spine1`, `Bip01 L Toe0Nub`.
fn biped(name: &str) -> Option<&'static str> {
    let key = key(name);
    let stripped = key.strip_prefix("bip").map(|rest| {
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        rest.get(digits..).unwrap_or(rest)
    });
    let key = stripped.unwrap_or(&key);
    let (left, rest) = if let Some(rest) = key.strip_prefix("left") {
        (true, rest)
    } else if let Some(rest) = key.strip_prefix("right") {
        (false, rest)
    } else if let Some(rest) = key.strip_prefix('l') {
        (true, rest)
    } else if let Some(rest) = key.strip_prefix('r') {
        (false, rest)
    } else {
        return match key {
            "pelvis" => Some("pelvis"),
            "spine" => Some("spine_01"),
            "spine1" => Some("spine_02"),
            "spine2" => Some("spine_03"),
            "neck" => Some("neck_01"),
            "head" | "headnub" => Some("head"),
            _ => None,
        };
    };
    let part = match rest {
        "thigh" => "thigh",
        "calf" => "calf",
        "foot" => "foot",
        "toe0" | "toe0nub" => "ball",
        "clavicle" => "clavicle",
        "upperarm" => "upperarm",
        "forearm" => "lowerarm",
        "hand" | "handfingers" => "hand",
        _ => return None,
    };
    sided(part, left)
}

/// Which joint of a motion file is which of the skeleton: for every joint of the file, the
/// joint of the skeleton it is mapped to, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoneMap {
    /// For each joint of the file, in the file's order: the joint of the skeleton.
    pub to_target: Vec<Option<usize>>,
}

/// A map and how it was found, for the report of a retargeting.
#[derive(Debug)]
pub struct Mapping {
    /// The scheme the names were read with.
    pub scheme: Scheme,
    /// The map.
    pub bones: BoneMap,
    /// The canonical joints the file names that this skeleton has not (its fingers, usually).
    pub not_in_skeleton: Vec<String>,
}

/// Maps the joints of a file onto a skeleton by name.
///
/// `scheme` is the naming to read the file with; without one, the scheme that maps the most
/// joints is taken. `map` is a map as data, the file's names to the skeleton's, and it
/// overrides the scheme. A map entry that names no joint of the file or of the skeleton is an
/// error that names the nearest valid name; so is a file that maps no joint onto one of
/// [`REQUIRED`].
pub fn map_bones(
    source: &[String],
    target: &Target,
    scheme: Option<Scheme>,
    map: &BTreeMap<String, String>,
) -> Result<Mapping, String> {
    let names: Vec<&str> = target.joints.iter().map(|j| j.name.as_str()).collect();
    for (their, canonical) in map {
        if target.index(canonical).is_none() {
            return Err(nearest(canonical, &names).map_or_else(
                || {
                    format!(
                        "`map`: `{their}` is mapped to `{canonical}`, which is not a joint of \
                         the skeleton"
                    )
                },
                |near| {
                    format!(
                        "`map`: `{their}` is mapped to `{canonical}`, which is not a joint of \
                         the skeleton; the nearest is `{near}`"
                    )
                },
            ));
        }
        let source_names: Vec<&str> = source.iter().map(String::as_str).collect();
        if !source.iter().any(|name| name == their) {
            return Err(nearest(their, &source_names).map_or_else(
                || format!("`map`: `{their}` names no joint of the file"),
                |near| {
                    format!("`map`: `{their}` names no joint of the file; the nearest is `{near}`")
                },
            ));
        }
    }
    let scheme = match scheme {
        Some(scheme) => scheme,
        None => Scheme::ALL
            .iter()
            .rev()
            .copied()
            .max_by_key(|scheme| {
                source
                    .iter()
                    .filter(|name| {
                        scheme
                            .canonical(name)
                            .is_some_and(|canonical| target.index(canonical).is_some())
                    })
                    .count()
            })
            .unwrap_or(Scheme::Canonical),
    };
    let mut bones = BoneMap {
        to_target: vec![None; source.len()],
    };
    let mut not_in_skeleton = Vec::new();
    for (j, name) in source.iter().enumerate() {
        let canonical = match map.get(name) {
            Some(canonical) => Some(canonical.as_str()),
            None => scheme.canonical(name),
        };
        let Some(canonical) = canonical else { continue };
        match target.index(canonical) {
            Some(i) => {
                if let Some(slot) = bones.to_target.get_mut(j) {
                    *slot = Some(i);
                }
            }
            None => {
                if !not_in_skeleton.iter().any(|n| n == canonical) {
                    not_in_skeleton.push(canonical.to_string());
                }
            }
        }
    }
    for required in REQUIRED {
        let Some(i) = target.index(required) else {
            return Err(format!(
                "the skeleton has no joint `{required}`, so it cannot take a motion clip"
            ));
        };
        if !bones.to_target.iter().any(|t| *t == Some(i)) {
            let source_names: Vec<&str> = source.iter().map(String::as_str).collect();
            let near = nearest(required, &source_names)
                .map(|n| format!("; the nearest name in the file is `{n}`"))
                .unwrap_or_default();
            // The file's joints no rule knows, so the sentence offers them for a map.
            let unknown: Vec<String> = source
                .iter()
                .enumerate()
                .filter(|(j, name)| {
                    bones.to_target.get(*j).copied().flatten().is_none()
                        && !map.contains_key(*name)
                        && scheme.canonical(name).is_none()
                })
                .map(|(_, name)| name.clone())
                .take(12)
                .collect();
            let unknown = if unknown.is_empty() {
                String::new()
            } else {
                format!(
                    ". The file's joints no rule knows are {}",
                    super::list_names(&unknown)
                )
            };
            return Err(format!(
                "`{required}`: no joint of the file is that joint under the `{}` names{near}{unknown}. \
                 Give `map` as {{\"<the name in the file>\": \"{required}\"}}, or another \
                 `scheme` ({})",
                scheme.name(),
                Scheme::names()
            ));
        }
    }
    Ok(Mapping {
        scheme,
        bones,
        not_in_skeleton,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical(name: &str) -> Option<&'static str> {
        Scheme::Cmu.canonical(name)
    }

    #[test]
    fn the_cmu_names_find_their_joints() {
        for (their, ours) in [
            ("Hips", "pelvis"),
            ("LowerBack", "spine_01"),
            ("Spine", "spine_02"),
            ("Spine1", "spine_03"),
            ("Neck", "neck_01"),
            ("Neck1", "neck_02"),
            ("Head", "head"),
            ("LeftShoulder", "clavicle_l"),
            ("LeftArm", "upperarm_l"),
            ("LeftForeArm", "lowerarm_l"),
            ("LeftHand", "hand_l"),
            ("LeftHand_End", "hand_l"),
            ("LeftUpLeg", "thigh_l"),
            ("LeftLeg", "calf_l"),
            ("LeftFoot", "foot_l"),
            ("LeftToeBase", "ball_l"),
            ("LeftToeBase_End", "ball_l"),
            ("RightFoot", "foot_r"),
            ("lowerback", "spine_01"),
            ("LEFT_UP_LEG", "thigh_l"),
            ("LeftHandIndex2", "index_02_l"),
            ("LeftHandPinky3", "pinky_03_l"),
        ] {
            assert_eq!(canonical(their), Some(ours), "{their}");
        }
        assert_eq!(canonical("LHipJoint"), None);
        assert_eq!(canonical("Skeleton_torso_joint_1"), None);
    }

    #[test]
    fn mixamo_vrm_and_biped_find_their_joints() {
        for (scheme, their, ours) in [
            (Scheme::Mixamo, "mixamorig:Hips", "pelvis"),
            (Scheme::Mixamo, "mixamorig:LeftUpLeg", "thigh_l"),
            (Scheme::Mixamo, "mixamorig:Spine", "spine_01"),
            (Scheme::Mixamo, "mixamorig:Spine2", "spine_03"),
            (Scheme::Mixamo, "mixamorig:LeftToe_End", "ball_l"),
            (Scheme::Mixamo, "mixamorigHips", "pelvis"),
            (Scheme::Vrm, "J_Bip_C_Hips", "pelvis"),
            (Scheme::Vrm, "J_Bip_C_Chest", "spine_02"),
            (Scheme::Vrm, "J_Bip_L_UpperLeg", "thigh_l"),
            (Scheme::Vrm, "J_Bip_R_LowerLeg", "calf_r"),
            (Scheme::Vrm, "J_Bip_L_Toes", "ball_l"),
            (Scheme::Vrm, "J_Bip_L_UpperArm", "upperarm_l"),
            (Scheme::Vrm, "hips", "pelvis"),
            (Scheme::Vrm, "leftUpperLeg", "thigh_l"),
            (Scheme::Vrm, "rightLowerArm", "lowerarm_r"),
            (Scheme::Vrm, "upperChest", "spine_03"),
            (Scheme::Biped, "Bip01 Pelvis", "pelvis"),
            (Scheme::Biped, "Bip01 Spine1", "spine_02"),
            (Scheme::Biped, "Bip01 L Thigh", "thigh_l"),
            (Scheme::Biped, "Bip01 L Calf", "calf_l"),
            (Scheme::Biped, "Bip01 R Foot", "foot_r"),
            (Scheme::Biped, "Bip02 L Toe0Nub", "ball_l"),
            (Scheme::Biped, "Bip01 L Clavicle", "clavicle_l"),
            (Scheme::Canonical, "thigh_twist_01_l", "thigh_twist_01_l"),
            (Scheme::Canonical, "Head", "head"),
        ] {
            assert_eq!(scheme.canonical(their), Some(ours), "{their}");
        }
        assert_eq!(Scheme::parse("CMU"), Some(Scheme::Cmu));
        assert_eq!(Scheme::parse("nope"), None);
        assert_eq!(Scheme::names(), "canonical, cmu, mixamo, vrm, biped");
    }

    #[test]
    fn the_best_scheme_is_chosen_and_a_bad_map_is_refused_by_name() {
        let target = Target::canonical();
        let cmu: Vec<String> = ["Hips", "LeftUpLeg", "LeftLeg", "LeftFoot", "LeftToeBase"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // Only three of the required joints: refused, and the message names what is missing.
        let err = map_bones(&cmu, &target, None, &BTreeMap::new()).unwrap_err();
        assert!(err.contains("`head`"), "{err}");
        let full: Vec<String> = [
            "Hips",
            "Head",
            "LeftUpLeg",
            "LeftLeg",
            "LeftFoot",
            "RightUpLeg",
            "RightLeg",
            "RightFoot",
            "LeftHipJoint",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mapping = map_bones(&full, &target, None, &BTreeMap::new()).expect("it maps");
        assert_eq!(mapping.scheme, Scheme::Cmu);
        assert_eq!(
            mapping.bones.to_target[0],
            Some(target.index("pelvis").unwrap())
        );
        assert_eq!(
            mapping.bones.to_target[8], None,
            "the hip joint is no joint of the body"
        );
        let mut map = BTreeMap::new();
        map.insert("LeftFoot".to_string(), "footy".to_string());
        let err = map_bones(&full, &target, None, &map).unwrap_err();
        assert!(
            err.contains("`footy`") && err.contains("the nearest is `"),
            "{err}"
        );
        let mut map = BTreeMap::new();
        map.insert("LeftFeet".to_string(), "foot_l".to_string());
        let err = map_bones(&full, &target, None, &map).unwrap_err();
        assert!(
            err.contains("`LeftFeet`") && err.contains("`LeftFoot`"),
            "{err}"
        );
        // The same file under a wrong name maps by data.
        let mut renamed = full.clone();
        let at = renamed.iter().position(|n| n == "Head").unwrap();
        renamed[at] = "Noggin".to_string();
        let mut map = BTreeMap::new();
        map.insert("Noggin".to_string(), "head".to_string());
        assert!(map_bones(&renamed, &target, None, &map).is_ok());
    }
}
