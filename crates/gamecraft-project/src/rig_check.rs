//! A skin checked against the canonical skeleton (`docs/design/skeleton.md`, *A rig checked
//! at import*): its joints matched to the canonical joints **by name**, after a joint map,
//! and what follows for a character that wears the model. One check for both readers: the
//! renderer's parse, which refuses or draws a character's model by it, and `model.check`,
//! whose verdict is this one ([`crate::model_check`]).
//!
//! The rules, in order:
//!
//! 1. **The joint map.** A joint's canonical name is what the map gives for its own name,
//!    else its own name when that is canonical. The map is the skin's own
//!    `extras.gamecraft.humanoid` (canonical name to the file's, [`crate::skin::name_map`])
//!    with the entries of a **joint map file** beside the model over it: a JSON object from
//!    the file's names to canonical names, `{"Hips": "pelvis", "Spine": "spine_01"}`, in
//!    `<model file>.joints.json` (`soldier.glb.joints.json`). An entry whose value is not a
//!    canonical name, or that names a joint twice, is a problem and is left out.
//! 2. **A canonical root.** A skin with neither `root` nor `pelvis` (after the map) cannot
//!    be matched: **refused**.
//! 3. **Weighted joints matched.** Of the joints that carry weight (a vertex uses them with a
//!    weight above 0), fewer than [`MATCHED_SHARE_MIN`] canonical: **refused**.
//! 4. **Extra joints.** A joint that is not canonical and carries no weight is ignored (a
//!    note). One that carries weight is a problem: its vertices follow its nearest canonical
//!    ancestor ([`RigCheck::follows`]); without one the skin is **refused**.
//! 5. **Parents.** A canonical joint whose nearest canonical ancestor in the file is not its
//!    canonical parent (or the nearest canonical ancestor of that parent the file has) is a
//!    problem: clips and gear made on the canonical skeleton bend it elsewhere.
//! 6. **The bind pose.** A joint whose inverse bind matrix is not the inverse of its rest
//!    transform (beyond [`crate::skin::IDENTITY_TOLERANCE`] per element) is a problem: the bind
//!    pose must be the rest pose.
//! 7. **Weights**, counted per mesh: vertices without weight (they go to joint 0), weights
//!    whose sum is further from 1 than [`crate::skin::WEIGHT_SUM_TOLERANCE`] (renormalised),
//!    more than four influences (the lightest dropped). Each is a problem.
//!
//! A canonical joint the skin lacks is listed, never a problem by itself: gear may use any
//! subset of the skeleton. Whether a body has its stance roles is the rig reader's to say
//! (`gamecraft-render`'s `rig.rs`).
//!
//! The verdict ([`Verdict`]): `refused` by rules 2 to 4, `drawn_with_problems` with any
//! problem, `ok` otherwise. A character wearing a refused model is drawn as the magenta box of
//! a model that cannot be drawn, with the reason; never drawn twisted.

use crate::canonical::{self, HIPS, ROOT};
use crate::skin::{self, IDENTITY_TOLERANCE, Skeleton, WEIGHT_SUM_TOLERANCE, is_identity};
use gamecraft_world::format::Format;
use gltf::Document;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// The least share of the joints that carry weight that must be canonical (after the map)
/// for a skin to be matched; below it the skin is refused.
pub const MATCHED_SHARE_MIN: f64 = 0.5;
/// The file a joint map is read from, beside the model: the model's file name with this
/// after it (`soldier.glb.joints.json`).
pub const JOINT_MAP_SUFFIX: &str = ".joints.json";
/// The key that holds the format version of a joint map.
pub const JOINT_MAP_KEY: &str = "gamecraft_joint_map";
/// Most entries a joint map may have.
pub const MAX_JOINT_MAP_ENTRIES: usize = 1024;
/// Most characters of a name in a joint map.
const MAX_JOINT_NAME: usize = 128;
/// Most names one sentence names; the rest it counts.
const MAX_NAMED: usize = 8;
/// Most node levels walked up to find a canonical ancestor.
const MAX_ANCESTORS: usize = crate::model::MAX_NODE_DEPTH;

/// What a model is for a character that wears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Drawn as the file says.
    Ok,
    /// Drawn, with what is wrong said in `problems`.
    DrawnWithProblems,
    /// Not drawn: the magenta box of a model that cannot be drawn, with the reason.
    Refused,
}

impl Verdict {
    /// The name `model.check` gives it.
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Ok => "ok",
            Verdict::DrawnWithProblems => "drawn_with_problems",
            Verdict::Refused => "refused",
        }
    }
}

/// An extra joint that carries weight, and the canonical joint its vertices follow.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ExtraJoint {
    /// Its name in the file.
    pub joint: String,
    /// The nearest canonical ancestor (by canonical name); `None` when it has none.
    pub follows: Option<String>,
}

/// A canonical joint under another parent than the canonical one.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WrongParent {
    /// The joint, by its canonical name.
    pub joint: String,
    /// Its nearest canonical ancestor in the file; `None` when it has none.
    pub parent: Option<String>,
    /// Its canonical parent (or that parent's nearest canonical ancestor the file has).
    pub canonical_parent: String,
}

/// The weights of one skinned mesh, counted.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeshWeights {
    /// The mesh, by the name of the node that shows it (else its mesh's, else `node <i>`).
    pub mesh: String,
    /// Its vertices.
    pub vertices: usize,
    /// Vertices without any weight.
    pub unweighted: usize,
    /// Vertices whose weights do not sum to 1.
    pub off_sum: usize,
    /// Vertices with more than four influences.
    pub over_four: usize,
}

/// One skin checked against the canonical skeleton.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RigCheck {
    /// Its index in the file.
    pub skin: usize,
    /// Its name in the file.
    pub name: Option<String>,
    /// How many joints it has.
    pub joints: usize,
    /// The map that was applied: the file's name to the canonical one, for every joint
    /// whose canonical name is not its own.
    pub mapped: BTreeMap<String, String>,
    /// The canonical joints the skin does not have, in palette order.
    pub missing: Vec<String>,
    /// Joints that are not canonical and carry no weight: ignored.
    pub extra: Vec<String>,
    /// Joints that are not canonical and carry weight.
    pub extra_weighted: Vec<ExtraJoint>,
    /// Canonical joints under another parent.
    pub wrong_parent: Vec<WrongParent>,
    /// Joints (by their name in the file) whose inverse bind matrix is not the inverse of
    /// their rest transform.
    pub bind_off: Vec<String>,
    /// How many joints carry weight, and how many of those are canonical.
    pub weighted: usize,
    /// How many of [`RigCheck::weighted`] are canonical.
    pub weighted_matched: usize,
    /// The weights of each of its meshes.
    pub meshes: Vec<MeshWeights>,
    /// Per joint, in palette order: its canonical name, `None` for an extra joint.
    #[serde(skip)]
    pub canonical: Vec<Option<String>>,
    /// Per joint, in palette order: the canonical joint its vertices follow on a wearer
    /// (itself when canonical, else its nearest canonical ancestor), `None` for none.
    #[serde(skip)]
    pub follows: Vec<Option<String>>,
    /// What it is for a character.
    pub verdict: Verdict,
    /// What is wrong, one sentence each, naming the file, the joint or mesh and the fix.
    pub problems: Vec<String>,
    /// What is worth knowing and changes nothing (extra joints ignored, canonical joints it
    /// does not have).
    pub notes: Vec<String>,
}

/// The joint map's format (`gamecraft_joint_map`): its version key, the version this engine
/// reads, and the steps from older versions (there are none). The file is a bare object of
/// entries, so the key sits beside them; a file without it is version 1. The engine never
/// writes the file: a pack brings it beside a model.
pub const JOINT_MAP_FORMAT: Format = Format {
    kind: "a joint map",
    key: JOINT_MAP_KEY,
    current: 1,
    steps: &[],
};

/// Reads a joint map file ([`JOINT_MAP_SUFFIX`]): a JSON object from the file's joint names
/// to canonical names, and first its format version ([`JOINT_MAP_FORMAT`]: a file without the
/// key is version 1, a newer one is refused whole, naming both versions and the engine).
/// `Err` names what is wrong; an entry whose value is not a canonical name is left out with a
/// sentence in `problems`.
pub fn read_joint_map(
    bytes: &[u8],
    problems: &mut Vec<String>,
) -> Result<BTreeMap<String, String>, String> {
    let bad = |why: &str| format!("the joint map is not one: {why}");
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("the joint map is not JSON: {e}"))?;
    let Value::Object(mut map) = value else {
        return Err(
            "the joint map is not a JSON object; give {\"their_name\": \"canonical_name\", ...}"
                .into(),
        );
    };
    JOINT_MAP_FORMAT
        .read(&mut map)
        .map_err(|e| bad(&e.to_string()))?;
    map.remove(JOINT_MAP_KEY);
    if map.len() > MAX_JOINT_MAP_ENTRIES {
        return Err(format!(
            "the joint map has {} entries, more than the {MAX_JOINT_MAP_ENTRIES} it may have",
            map.len()
        ));
    }
    let mut out = BTreeMap::new();
    for (theirs, canonical) in map {
        let Some(canonical) = canonical.as_str() else {
            problems.push(format!(
                "the joint map gives `{}` a value that is not a name; give a canonical joint \
                 name such as \"pelvis\"",
                clip(&theirs)
            ));
            continue;
        };
        if theirs.len() > MAX_JOINT_NAME || !canonical::is_canonical(canonical) {
            problems.push(format!(
                "the joint map maps `{}` to `{}`, which is not a joint of the canonical \
                 skeleton (docs/design/skeleton.md, *The joints*); the entry is left out",
                clip(&theirs),
                clip(canonical)
            ));
            continue;
        }
        out.insert(theirs.clone(), canonical.to_string());
    }
    Ok(out)
}

/// A name cut to [`MAX_JOINT_NAME`] characters for a sentence.
fn clip(name: &str) -> String {
    name.chars().take(MAX_JOINT_NAME).collect()
}

/// Checks every skin of `document` that `skeleton` read ([`crate::skin::read`]) against the
/// canonical skeleton, with the skin's own name map from the file's JSON `json` and the joint
/// map file's entries `joint_map` over it. `file` names the model in the sentences. A skin
/// the reader refused is a problem of its own (its primitives are drawn rigid).
pub fn check(
    document: &Document,
    skeleton: &Skeleton,
    json: &[u8],
    joint_map: &BTreeMap<String, String>,
    file: &str,
) -> Vec<RigCheck> {
    let nodes: Vec<gltf::Node<'_>> = document.nodes().collect();
    let name_of = |node: usize| -> String {
        nodes
            .get(node)
            .and_then(|n| n.name())
            .filter(|n| !n.is_empty())
            .map_or_else(|| format!("node {node}"), str::to_string)
    };
    let mut out = Vec::new();
    for skin in &skeleton.skins {
        let names: Vec<String> = skin.joints.iter().map(|&n| name_of(n)).collect();
        let label = format!(
            "{file}: skin {}{}",
            skin.index,
            skin.name
                .as_deref()
                .map(|n| format!(" (`{n}`)"))
                .unwrap_or_default()
        );
        let mut problems = Vec::new();
        let mut notes = Vec::new();
        // The map: the file's own (canonical to its name), inverted, under the map file.
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        for (canonical, own) in skin::name_map(json, skin.index) {
            if canonical::is_canonical(&canonical) {
                map.insert(own, canonical);
            } else {
                problems.push(format!(
                    "{label}: its `extras.gamecraft.humanoid` names `{canonical}`, which is not \
                     a canonical joint; use the names of docs/design/skeleton.md"
                ));
            }
        }
        for (theirs, canonical) in joint_map {
            map.insert(theirs.clone(), canonical.clone());
        }
        // The canonical name of each joint; a canonical name taken twice keeps the first.
        let mut taken: BTreeMap<String, String> = BTreeMap::new();
        let mut canonical: Vec<Option<String>> = Vec::with_capacity(names.len());
        for name in &names {
            let wanted = map
                .get(name)
                .cloned()
                .or_else(|| canonical::is_canonical(name).then(|| name.clone()));
            match wanted {
                Some(c) => {
                    if let Some(first) = taken.get(&c) {
                        problems.push(format!(
                            "{label}: the joints `{first}` and `{name}` are both `{c}` (by name \
                             or by the joint map); the first counts and `{name}` is an extra \
                             joint; rename one or fix the map"
                        ));
                        canonical.push(None);
                    } else {
                        taken.insert(c.clone(), name.clone());
                        canonical.push(Some(c));
                    }
                }
                None => canonical.push(None),
            }
        }
        let mapped: BTreeMap<String, String> = names
            .iter()
            .zip(&canonical)
            .filter_map(|(n, c)| {
                c.as_ref()
                    .filter(|c| *c != n)
                    .map(|c| (n.clone(), c.clone()))
            })
            .collect();
        let missing: Vec<String> = canonical::JOINTS
            .iter()
            .map(|(n, _)| (*n).to_string())
            .filter(|n| !taken.contains_key(n))
            .collect();
        // Rows of the palette by node, for walking up the tree.
        let row_of: BTreeMap<usize, usize> = skin
            .joints
            .iter()
            .enumerate()
            .map(|(row, &node)| (node, row))
            .collect();
        // The nearest canonical ancestor of a node, above it (not the node itself).
        let canonical_above = |node: usize| -> Option<String> {
            let mut at = skeleton.parent_of(node);
            for _ in 0..MAX_ANCESTORS {
                let k = at?;
                if let Some(c) = row_of
                    .get(&k)
                    .and_then(|&row| canonical.get(row))
                    .and_then(Option::as_ref)
                {
                    return Some(c.clone());
                }
                at = skeleton.parent_of(k);
            }
            None
        };
        let weighted_rows = skeleton.weighted_joints(skin.index);
        let weighted = weighted_rows.len();
        let weighted_matched = weighted_rows
            .iter()
            .filter(|&&row| canonical.get(row).is_some_and(Option::is_some))
            .count();
        let mut extra = Vec::new();
        let mut extra_weighted = Vec::new();
        let mut follows: Vec<Option<String>> = Vec::with_capacity(names.len());
        for (row, (&node, name)) in skin.joints.iter().zip(&names).enumerate() {
            match canonical.get(row).cloned().flatten() {
                Some(c) => follows.push(Some(c)),
                None => {
                    let above = canonical_above(node);
                    if weighted_rows.contains(&row) {
                        extra_weighted.push(ExtraJoint {
                            joint: name.clone(),
                            follows: above.clone(),
                        });
                    } else {
                        extra.push(name.clone());
                    }
                    follows.push(above);
                }
            }
        }
        // The parents.
        let mut wrong_parent = Vec::new();
        for (row, &node) in skin.joints.iter().enumerate() {
            let Some(c) = canonical.get(row).cloned().flatten() else {
                continue;
            };
            let Some(expected) = expected_parent(&c, &taken) else {
                continue;
            };
            let found = canonical_above(node);
            if found.as_deref() != Some(expected.as_str()) {
                wrong_parent.push(WrongParent {
                    joint: c,
                    parent: found,
                    canonical_parent: expected,
                });
            }
        }
        // The bind pose.
        let bind_off: Vec<String> = skin
            .bind
            .iter()
            .zip(&names)
            .filter(|(m, _)| !is_identity(m))
            .map(|(_, n)| n.clone())
            .collect();
        // The weights, per mesh.
        let mut meshes = Vec::new();
        for (node, _, of, vertices) in skeleton.primitives() {
            if of != skin.index {
                continue;
            }
            let mesh = nodes
                .get(node)
                .and_then(|n| n.name().or_else(|| n.mesh().and_then(|m| m.name())))
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("node {node}"), str::to_string);
            match meshes
                .iter_mut()
                .find(|m: &&mut MeshWeights| m.mesh == mesh)
            {
                Some(m) => {
                    m.vertices = m.vertices.saturating_add(vertices.joints.len());
                    m.unweighted = m.unweighted.saturating_add(vertices.unweighted);
                    m.off_sum = m.off_sum.saturating_add(vertices.off_sum);
                    m.over_four = m.over_four.saturating_add(vertices.over_four);
                }
                None => meshes.push(MeshWeights {
                    mesh,
                    vertices: vertices.joints.len(),
                    unweighted: vertices.unweighted,
                    off_sum: vertices.off_sum,
                    over_four: vertices.over_four,
                }),
            }
        }

        // The verdict and the sentences.
        let mut refused = Vec::new();
        if !taken.contains_key(ROOT) && !taken.contains_key(HIPS) {
            refused.push(format!(
                "{label} has no canonical root: no joint is `{ROOT}` or `{HIPS}`, by name or by \
                 a joint map; name the joints as docs/design/skeleton.md does, or put a joint \
                 map beside the model (`<file>{JOINT_MAP_SUFFIX}`, \
                 {{\"their_name\": \"canonical_name\"}})"
            ));
        }
        let share = if weighted == 0 {
            1.0
        } else {
            weighted_matched as f64 / weighted as f64
        };
        if share < MATCHED_SHARE_MIN {
            refused.push(format!(
                "{label}: only {weighted_matched} of the {weighted} joints that carry weight are \
                 canonical, fewer than {:.0} %; rename them to the canonical names or give a \
                 joint map (`<file>{JOINT_MAP_SUFFIX}`)",
                MATCHED_SHARE_MIN * 100.0
            ));
        }
        let orphans: Vec<&str> = extra_weighted
            .iter()
            .filter(|e| e.follows.is_none())
            .map(|e| e.joint.as_str())
            .collect();
        if !orphans.is_empty() {
            refused.push(format!(
                "{label}: the joints {} carry weight, are not canonical and have no canonical \
                 joint above them to follow; parent them under a canonical joint, map them, or \
                 move their weights to canonical joints",
                listed(&orphans)
            ));
        }
        let followed: Vec<String> = extra_weighted
            .iter()
            .filter_map(|e| {
                e.follows
                    .as_ref()
                    .map(|f| format!("`{}` (follows `{f}`)", e.joint))
            })
            .collect();
        if !followed.is_empty() {
            problems.push(format!(
                "{label}: {} joint{} that {} not canonical carr{} weight: {}; on a wearer {} \
                 vertices follow the nearest canonical joint above, rigidly; move the weights to \
                 canonical joints or map the joints",
                followed.len(),
                if followed.len() == 1 { "" } else { "s" },
                if followed.len() == 1 { "is" } else { "are" },
                if followed.len() == 1 { "ies" } else { "y" },
                cut(&followed),
                if followed.len() == 1 { "its" } else { "their" }
            ));
        }
        for wrong in &wrong_parent {
            problems.push(format!(
                "{label}: the joint `{}` is under `{}` where the canonical skeleton has it under \
                 `{}`; clips and gear made on the canonical skeleton bend it elsewhere; parent it \
                 as docs/design/skeleton.md does",
                wrong.joint,
                wrong.parent.as_deref().unwrap_or("nothing canonical"),
                wrong.canonical_parent
            ));
        }
        if !bind_off.is_empty() {
            let named: Vec<String> = bind_off.iter().map(|n| format!("`{n}`")).collect();
            problems.push(format!(
                "{label}: the inverse bind matrices of {} joint{} ({}) are not the inverse of \
                 their rest transforms (beyond {IDENTITY_TOLERANCE} per element), so the bind \
                 pose is not the rest pose; export with the armature in its rest pose and its \
                 transforms applied",
                bind_off.len(),
                if bind_off.len() == 1 { "" } else { "s" },
                cut(&named)
            ));
        }
        for m in &meshes {
            if m.unweighted > 0 {
                problems.push(format!(
                    "{label}: mesh `{}` has {} of its {} vertices without any weight; they stay \
                     with joint 0 whatever the pose; weight them (normalise all, then clean)",
                    m.mesh, m.unweighted, m.vertices
                ));
            }
            if m.off_sum > 0 {
                problems.push(format!(
                    "{label}: mesh `{}` has {} of its {} vertices whose weights do not sum to 1 \
                     (beyond {WEIGHT_SUM_TOLERANCE}); they are renormalised; normalise the \
                     weights before export",
                    m.mesh, m.off_sum, m.vertices
                ));
            }
            if m.over_four > 0 {
                problems.push(format!(
                    "{label}: mesh `{}` has {} of its {} vertices with more than four \
                     influences; the lightest are dropped; limit the influences to four before \
                     export",
                    m.mesh, m.over_four, m.vertices
                ));
            }
        }
        if !extra.is_empty() {
            let named: Vec<String> = extra.iter().map(|n| format!("`{n}`")).collect();
            notes.push(format!(
                "{label}: {} joint{} that {} not canonical and carr{} no weight {} ignored: {}",
                extra.len(),
                if extra.len() == 1 { "" } else { "s" },
                if extra.len() == 1 { "is" } else { "are" },
                if extra.len() == 1 { "ies" } else { "y" },
                if extra.len() == 1 { "is" } else { "are" },
                cut(&named)
            ));
        }
        if !missing.is_empty() && refused.is_empty() {
            let named: Vec<String> = missing.iter().map(|n| format!("`{n}`")).collect();
            notes.push(format!(
                "{label} has {} of the {} canonical joints; it lacks {}",
                canonical::JOINTS.len().saturating_sub(missing.len()),
                canonical::JOINTS.len(),
                cut(&named)
            ));
        }
        let verdict = if !refused.is_empty() {
            Verdict::Refused
        } else if !problems.is_empty() {
            Verdict::DrawnWithProblems
        } else {
            Verdict::Ok
        };
        refused.extend(problems);
        out.push(RigCheck {
            skin: skin.index,
            name: skin.name.clone(),
            joints: skin.joints.len(),
            mapped,
            missing,
            extra,
            extra_weighted,
            wrong_parent,
            bind_off,
            weighted,
            weighted_matched,
            meshes,
            canonical,
            follows,
            verdict,
            problems: refused,
            notes,
        });
    }
    out
}

/// The canonical parent of `joint`, or the nearest canonical ancestor of it that `taken`
/// (the canonical joints the file has) holds; `None` for the root, or when the file has none
/// of its ancestors.
fn expected_parent(joint: &str, taken: &BTreeMap<String, String>) -> Option<String> {
    let mut at = canonical::parent_of(joint);
    for _ in 0..canonical::JOINTS.len() {
        let p = at?;
        if taken.contains_key(p) {
            return Some(p.to_string());
        }
        at = canonical::parent_of(p);
    }
    None
}

/// Names in backticks joined by commas.
fn listed(names: &[&str]) -> String {
    let named: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
    cut(&named)
}

/// The first [`MAX_NAMED`] items joined by commas, the rest counted.
fn cut(items: &[String]) -> String {
    let shown: Vec<&str> = items.iter().take(MAX_NAMED).map(String::as_str).collect();
    let more = items.len().saturating_sub(MAX_NAMED);
    if more > 0 {
        format!("{}, and {more} more", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

/// The worst verdict of `checks`; `ok` for none.
pub fn verdict_of(checks: &[RigCheck]) -> Verdict {
    checks
        .iter()
        .map(|c| c.verdict)
        .max()
        .unwrap_or(Verdict::Ok)
}

/// The skins the reader refused, as problems: their primitives are drawn rigid, so a
/// character wearing the model has them stand still.
pub fn refused_skins(skeleton: &Skeleton, file: &str) -> Vec<String> {
    skeleton
        .refused
        .values()
        .map(|why| format!("{file}: {why}"))
        .collect()
}

/// The canonical names a check gives, as the rig reader takes a map: from the canonical name
/// to the file's own, for every joint whose canonical name is not its own.
pub fn canonical_to_own(check: &RigCheck) -> BTreeMap<String, String> {
    check
        .mapped
        .iter()
        .map(|(own, canonical)| (canonical.clone(), own.clone()))
        .collect()
}
