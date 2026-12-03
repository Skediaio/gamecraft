//! The canonical humanoid skeleton as data (`docs/design/skeleton.md`, *The joints*): the 74
//! joints in palette order, parents first, each with its parent. What the rig check at import
//! ([`crate::rig_check`]) matches a skin against, by name. The table is
//! `tools/characters/canonical-humanoid.json`'s names and parents; a test holds the two
//! together.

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
}
