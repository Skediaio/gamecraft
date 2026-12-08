//! The canonical humanoid skeleton as data (`docs/design/skeleton.md`, *The joints*): the 74
//! joints in palette order, parents first, each with its parent and where it stands in the
//! rest pose. What the rig check at import ([`crate::rig_check`]) matches a skin against, by
//! name, and what a motion clip is retargeted onto when no model is named
//! ([`crate::retarget`]). The table is `tools/characters/canonical-humanoid.json`'s names,
//! parents and rest positions; a test holds the two together.

/// The canonical joints in palette order: the name and the index of the parent (`None` for
/// the root).
pub const JOINTS: [(&str, Option<usize>); 74] = [
    ("root", None),
    ("pelvis", Some(0)),
    ("spine_01", Some(1)),
    ("spine_02", Some(2)),
    ("spine_03", Some(3)),
    ("spine_04", Some(4)),
    ("spine_05", Some(5)),
    ("neck_01", Some(6)),
    ("neck_02", Some(7)),
    ("neck_03", Some(8)),
    ("head", Some(9)),
    ("eyes", Some(10)),
    ("clavicle_l", Some(6)),
    ("upperarm_l", Some(12)),
    ("upperarm_twist_01_l", Some(13)),
    ("lowerarm_l", Some(13)),
    ("lowerarm_twist_01_l", Some(15)),
    ("hand_l", Some(15)),
    ("thumb_01_l", Some(17)),
    ("thumb_02_l", Some(18)),
    ("thumb_03_l", Some(19)),
    ("index_metacarpal_l", Some(17)),
    ("index_01_l", Some(21)),
    ("index_02_l", Some(22)),
    ("index_03_l", Some(23)),
    ("middle_metacarpal_l", Some(17)),
    ("middle_01_l", Some(25)),
    ("middle_02_l", Some(26)),
    ("middle_03_l", Some(27)),
    ("ring_metacarpal_l", Some(17)),
    ("ring_01_l", Some(29)),
    ("ring_02_l", Some(30)),
    ("ring_03_l", Some(31)),
    ("pinky_metacarpal_l", Some(17)),
    ("pinky_01_l", Some(33)),
    ("pinky_02_l", Some(34)),
    ("pinky_03_l", Some(35)),
    ("clavicle_r", Some(6)),
    ("upperarm_r", Some(37)),
    ("upperarm_twist_01_r", Some(38)),
    ("lowerarm_r", Some(38)),
    ("lowerarm_twist_01_r", Some(40)),
    ("hand_r", Some(40)),
    ("thumb_01_r", Some(42)),
    ("thumb_02_r", Some(43)),
    ("thumb_03_r", Some(44)),
    ("index_metacarpal_r", Some(42)),
    ("index_01_r", Some(46)),
    ("index_02_r", Some(47)),
    ("index_03_r", Some(48)),
    ("middle_metacarpal_r", Some(42)),
    ("middle_01_r", Some(50)),
    ("middle_02_r", Some(51)),
    ("middle_03_r", Some(52)),
    ("ring_metacarpal_r", Some(42)),
    ("ring_01_r", Some(54)),
    ("ring_02_r", Some(55)),
    ("ring_03_r", Some(56)),
    ("pinky_metacarpal_r", Some(42)),
    ("pinky_01_r", Some(58)),
    ("pinky_02_r", Some(59)),
    ("pinky_03_r", Some(60)),
    ("thigh_l", Some(1)),
    ("thigh_twist_01_l", Some(62)),
    ("calf_l", Some(62)),
    ("calf_twist_01_l", Some(64)),
    ("foot_l", Some(64)),
    ("ball_l", Some(66)),
    ("thigh_r", Some(1)),
    ("thigh_twist_01_r", Some(68)),
    ("calf_r", Some(68)),
    ("calf_twist_01_r", Some(70)),
    ("foot_r", Some(70)),
    ("ball_r", Some(72)),
];

/// The canonical root: the joint on the ground at the origin that carries no weight.
pub const ROOT: &str = "root";
/// The canonical hips (`pelvis`), the first joint that carries weight: a skin that has
/// neither it nor [`ROOT`] has no canonical root and cannot be matched.
pub const HIPS: &str = "pelvis";

/// The index of the canonical joint `name`; `None` for a name the skeleton does not have.
pub fn index_of(name: &str) -> Option<usize> {
    JOINTS.iter().position(|(n, _)| *n == name)
}

/// The parent of the canonical joint `name`; `None` for the root or a name the skeleton does
/// not have.
pub fn parent_of(name: &str) -> Option<&'static str> {
    let (_, parent) = JOINTS.get(index_of(name)?)?;
    JOINTS.get((*parent)?).map(|(n, _)| *n)
}

/// Whether `name` is a canonical joint.
pub fn is_canonical(name: &str) -> bool {
    index_of(name).is_some()
}

/// Where each canonical joint stands in the rest pose, metres, model space (Y up, the body
/// facing -Z, the soles on y = 0): the table's `rest`, in palette order, the mannequin's own.
/// A motion clip is scaled to it by the legs and put on it when no model is named.
pub const REST: [[f64; 3]; 74] = [
    [0.0, 0.0, 0.0],
    [0.0, 0.96057, 0.0],
    [0.0, 0.96057, 0.0],
    [0.0, 1.052149, 0.031717],
    [0.0, 1.128112, 0.022589],
    [0.0, 1.198505, 0.032162],
    [0.0, 1.325627, 0.05682],
    [0.0, 1.54337, -0.010507],
    [-0.00019, 1.564747, -0.014559],
    [-0.002968, 1.60632, -0.029707],
    [0.0, 1.643682, -0.045637],
    [0.0, 1.686361, -0.13001],
    [-0.023141, 1.465845, -0.020455],
    [-0.197611, 1.436654, -0.016328],
    [-0.244136, 1.372872, -0.018668],
    [-0.381334, 1.226298, -0.018738],
    [-0.450269, 1.164048, -0.117086],
    [-0.519328, 1.093411, -0.213307],
    [-0.520601, 1.086121, -0.264715],
    [-0.496889, 1.077261, -0.289121],
    [-0.482692, 1.062758, -0.325676],
    [-0.531615, 1.075954, -0.244795],
    [-0.550725, 1.050804, -0.323955],
    [-0.554538, 1.034545, -0.348443],
    [-0.553984, 1.016647, -0.368108],
    [-0.531615, 1.075954, -0.244795],
    [-0.56929, 1.037184, -0.304392],
    [-0.577722, 1.008642, -0.329006],
    [-0.580848, 0.985122, -0.349498],
    [-0.544923, 1.058038, -0.233647],
    [-0.578118, 1.027813, -0.284948],
    [-0.588873, 1.000602, -0.302224],
    [-0.593901, 0.97735, -0.317789],
    [-0.544923, 1.058038, -0.233647],
    [-0.579868, 1.017004, -0.26297],
    [-0.586708, 0.995627, -0.272655],
    [-0.588682, 0.979458, -0.279857],
    [0.023141, 1.465845, -0.020455],
    [0.197611, 1.436654, -0.016328],
    [0.244136, 1.372872, -0.018668],
    [0.381334, 1.226298, -0.018738],
    [0.450269, 1.164048, -0.117086],
    [0.519328, 1.093411, -0.213307],
    [0.520601, 1.086121, -0.264715],
    [0.496889, 1.077261, -0.289121],
    [0.482692, 1.062758, -0.325676],
    [0.531615, 1.075954, -0.244795],
    [0.550725, 1.050804, -0.323955],
    [0.554538, 1.034545, -0.348443],
    [0.553984, 1.016647, -0.368108],
    [0.531615, 1.075954, -0.244795],
    [0.56929, 1.037184, -0.304392],
    [0.577722, 1.008642, -0.329006],
    [0.580848, 0.985122, -0.349498],
    [0.544923, 1.058038, -0.233647],
    [0.578118, 1.027813, -0.284948],
    [0.588873, 1.000602, -0.302224],
    [0.593901, 0.97735, -0.317789],
    [0.544923, 1.058038, -0.233647],
    [0.579868, 1.017004, -0.26297],
    [0.586708, 0.995627, -0.272655],
    [0.588682, 0.979458, -0.279857],
    [-0.119728, 0.956143, 0.010965],
    [-0.126638, 0.859361, -0.014498],
    [-0.154801, 0.532865, -0.024428],
    [-0.181072, 0.303798, -0.01605],
    [-0.208214, 0.079088, -0.004216],
    [-0.220846, 0.029993, -0.15592],
    [0.119728, 0.956143, 0.010965],
    [0.126638, 0.859361, -0.014498],
    [0.154801, 0.532865, -0.024428],
    [0.181072, 0.303798, -0.01605],
    [0.208214, 0.079088, -0.004216],
    [0.220846, 0.029993, -0.15592],
];

/// The joint a canonical bone runs to: the child its direction is measured along when a
/// clip's rest pose is aligned to the body's ([`crate::retarget`]). A chain's own child: the
/// spine upwards, a limb to its next joint, a foot to its ball. `None` for a joint that ends
/// a chain (the hands, the head, the balls, the twist joints, the root and the eyes).
pub fn tip_of(name: &str) -> Option<&'static str> {
    TIPS.iter()
        .find(|(from, _)| *from == name)
        .map(|(_, to)| *to)
}

const TIPS: &[(&str, &str)] = &[
    ("pelvis", "spine_01"),
    ("spine_01", "spine_02"),
    ("spine_02", "spine_03"),
    ("spine_03", "spine_04"),
    ("spine_04", "spine_05"),
    ("spine_05", "neck_01"),
    ("neck_01", "neck_02"),
    ("neck_02", "neck_03"),
    ("neck_03", "head"),
    ("clavicle_l", "upperarm_l"),
    ("upperarm_l", "lowerarm_l"),
    ("lowerarm_l", "hand_l"),
    ("clavicle_r", "upperarm_r"),
    ("upperarm_r", "lowerarm_r"),
    ("lowerarm_r", "hand_r"),
    ("thigh_l", "calf_l"),
    ("calf_l", "foot_l"),
    ("foot_l", "ball_l"),
    ("thigh_r", "calf_r"),
    ("calf_r", "foot_r"),
    ("foot_r", "ball_r"),
];

/// The thigh and the shin of the canonical body, metres: the leg a clip is scaled by
/// ([`crate::retarget`]).
pub const THIGH_M: f64 = 0.426;
pub const SHIN_M: f64 = 0.457;

#[cfg(test)]
mod tests {
    use super::*;

    /// The table is the JSON file's, name for name and parent for parent.
    #[test]
    fn the_table_is_the_json_file() {
        #[allow(clippy::disallowed_methods)]
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/characters/canonical-humanoid.json"),
        )
        .expect("the canonical skeleton's JSON is in the repository");
        let root: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
        let joints = root["joints"].as_array().expect("it has joints");
        assert_eq!(joints.len(), JOINTS.len());
        for (row, (name, parent)) in joints.iter().zip(JOINTS.iter()) {
            assert_eq!(row["name"].as_str(), Some(*name));
            let wanted = row["parent"].as_str();
            assert_eq!(parent.and_then(|p| JOINTS.get(p)).map(|(n, _)| *n), wanted);
        }
        assert_eq!(parent_of("calf_l"), Some("thigh_l"));
        assert_eq!(parent_of(ROOT), None);
        assert!(is_canonical(HIPS) && !is_canonical("Hips"));
    }

    /// Every canonical joint lies in exactly one of the sixteen body regions of the worn
    /// gear's table (`gamecraft_world::gear::REGIONS`), the one the JSON file names for it,
    /// and no region names a joint the skeleton does not have: what a garment's `hides` hides
    /// of a body and of the layers under it is found by it
    /// (`docs/design/skeleton.md`, *Body regions*).
    #[test]
    fn every_joint_is_in_the_region_the_json_file_names() {
        #[allow(clippy::disallowed_methods)]
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/characters/canonical-humanoid.json"),
        )
        .expect("the canonical skeleton's JSON is in the repository");
        let root: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
        let regions = gamecraft_world::gear::REGIONS;
        assert_eq!(regions.len(), 16);
        for (name, _) in JOINTS {
            let in_table: Vec<&str> = regions
                .iter()
                .filter(|r| r.joints.contains(&name))
                .map(|r| r.name)
                .collect();
            assert_eq!(in_table.len(), 1, "{name} is in {in_table:?}");
            assert_eq!(
                gamecraft_world::gear::region_of_joint(name).map(|i| regions[usize::from(i)].name),
                Some(in_table[0])
            );
        }
        for row in root["joints"].as_array().expect("it has joints") {
            let name = row["name"].as_str().expect("a name");
            let said = row["region"].as_str().expect("a region");
            assert_eq!(
                gamecraft_world::gear::region_of_joint(name).map(|i| regions[usize::from(i)].name),
                Some(said),
                "{name}"
            );
        }
        for r in regions {
            assert!(r.joints.iter().all(|j| is_canonical(j)), "{}", r.name);
        }
        // Sixteen regions fit the set's bits.
        assert!(
            gamecraft_world::gear::Regions::all_named(regions.iter().map(|r| r.name))
                .names()
                .eq(regions.iter().map(|r| r.name))
        );
    }

    /// The rest positions are the JSON file's, to a micrometre, and every tip is a child of
    /// its joint in the table.
    #[test]
    fn the_rest_pose_is_the_json_file_s() {
        #[allow(clippy::disallowed_methods)]
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/characters/canonical-humanoid.json"),
        )
        .expect("the canonical skeleton's JSON is in the repository");
        let root: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
        for (row, rest) in root["joints"]
            .as_array()
            .expect("it has joints")
            .iter()
            .zip(REST)
        {
            let said: Vec<f64> = row["rest"]
                .as_array()
                .expect("a rest position")
                .iter()
                .map(|v| v.as_f64().expect("a number"))
                .collect();
            assert!(
                said.iter().zip(rest).all(|(a, b)| (a - b).abs() < 1e-6),
                "{}: {said:?} against {rest:?}",
                row["name"]
            );
        }
        for (from, to) in TIPS {
            assert_eq!(parent_of(to), Some(*from), "{from} -> {to}");
        }
        assert_eq!(tip_of("head"), None);
        assert_eq!(tip_of("foot_l"), Some("ball_l"));
        let apart = |a: usize, b: usize| {
            let d = [
                REST[a][0] - REST[b][0],
                REST[a][1] - REST[b][1],
                REST[a][2] - REST[b][2],
            ];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        };
        assert!((apart(62, 64) - THIGH_M).abs() < 1e-3, "{}", apart(62, 64));
        assert!((apart(64, 66) - SHIN_M).abs() < 1e-3, "{}", apart(64, 66));
    }
}
