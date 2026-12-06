//! The sounds of a chain of packs, layered, and where each file is read from
//! (`docs/design/projects.md`, *Layering*; `docs/design/sound.md`): a pack's own `sounds`,
//! then those of its dependencies in load order, a later pack's entry overriding an earlier
//! one's by id, as a prefab, a layer and an asset do; and every file they name is read from
//! the pack that has it last in load order, as a model is. A file no pack has is an error
//! naming the file, the field that names it, the pack and the packs searched.
//!
//! Pure: where a pack is, is a name the host gave; reading the file is the host's.

use crate::ProjectError;
use crate::manifest::{MAX_SOUND_ENTRIES, Sounds};
use crate::sound_events::{MAX_AMBIENCE_LAYERS, MAX_SOUND_EVENTS};
use std::collections::{BTreeMap, BTreeSet};

/// A pack of the catalog: its id and where it is, as the host named it (a folder path; empty
/// for a project made from a session, which is not on disk).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundPack {
    /// The pack's id.
    pub id: String,
    /// Where the pack is.
    pub location: String,
}

/// The sounds of the packs of a project, layered, and the pack each file is read from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundCatalog {
    /// The packs in load order, the root last.
    packs: Vec<SoundPack>,
    /// The `sounds` of every pack, layered ([`layer_sounds`]).
    sounds: Sounds,
    /// For each file the sounds name (its path inside `assets/`), the place in `packs` of the
    /// pack it is read from: the last in load order that has it.
    files: BTreeMap<String, usize>,
    /// For each ambience layer of `sounds`, the place in `packs` of the pack that declared it
    /// last.
    ambience_from: Vec<usize>,
}

/// `base` with `later` layered over it, as a pack is layered over its dependencies: an event, a
/// blast of a weapon, a crack of a calibre, the step, the impact and an ambience layer are
/// overridden by id (an event's or a layer's name, a blast's model, a crack's calibre; the
/// step and the impact by being named), whole, as a prefab is; a file's gain by its path; what
/// `later` does not name stays. The order is that of first appearance: the dependencies' entries
/// first, in their order, then those a later pack adds.
pub fn layer_sounds(base: &mut Sounds, later: &Sounds) {
    base.events.extend(later.events.clone());
    base.file_gain_db.extend(later.file_gain_db.clone());
    for blast in &later.blast {
        match base.blast.iter_mut().find(|b| b.model == blast.model) {
            Some(earlier) => *earlier = blast.clone(),
            None => base.blast.push(blast.clone()),
        }
    }
    for crack in &later.crack {
        match base
            .crack
            .iter_mut()
            .find(|c| c.diameter_mm == crack.diameter_mm)
        {
            Some(earlier) => *earlier = crack.clone(),
            None => base.crack.push(crack.clone()),
        }
    }
    if later.step.is_some() {
        base.step = later.step.clone();
    }
    if later.impact.is_some() {
        base.impact = later.impact.clone();
    }
    for layer in &later.ambience {
        match base.ambience.iter_mut().find(|l| l.name == layer.name) {
            Some(earlier) => *earlier = layer.clone(),
            None => base.ambience.push(layer.clone()),
        }
    }
}

impl SoundCatalog {
    /// The catalog of `packs` in load order (each its id, where it is and its `sounds`) with
    /// `assets` (each pack's asset paths inside `assets/`, as the licence gate lists them; as
    /// many lists as packs). Every file a pack's `sounds` names must be in that pack or in one
    /// it depends on (the packs before it in load order): one that is in none is an error
    /// naming the pack's `pack.json`, the file, the field that names it and the packs searched.
    /// What the packs name together is held to what one pack may (a host's bank holds the
    /// layered whole, as a window's bank holds one pack's): an error says so.
    pub fn layer(
        packs: &[SoundPackSounds<'_>],
        assets: &[Vec<String>],
    ) -> Result<SoundCatalog, ProjectError> {
        let mut sounds = Sounds::default();
        let mut seen = BTreeSet::new();
        let mut files = BTreeMap::new();
        let mut ambience_from = Vec::new();
        let mut searched: Vec<&str> = Vec::new();
        for (index, (pack, own)) in packs.iter().zip(assets).enumerate() {
            // A pack's own files first, then those of the packs it depends on.
            seen.extend(own.iter().cloned());
            searched.push(pack.id);
            for (path, field) in pack.sounds.references() {
                let inside = inside(path);
                if !seen.contains(inside) {
                    return Err(ProjectError::in_file(
                        &pack.file(),
                        format!(
                            "`{path}` ({field}) is in none of the packs: {}; add the file with \
                             its licence record to the pack `{}`, or to one it depends on",
                            searched.join(", "),
                            pack.id
                        ),
                    ));
                }
                files.insert(inside.to_owned(), index);
            }
            for layer in &pack.sounds.ambience {
                match sounds.ambience.iter().position(|l| l.name == layer.name) {
                    Some(at) => {
                        if let Some(from) = ambience_from.get_mut(at) {
                            *from = index;
                        }
                    }
                    None => ambience_from.push(index),
                }
            }
            layer_sounds(&mut sounds, pack.sounds);
        }
        for (what, count, most) in [
            (
                "ambience layers",
                sounds.ambience.len(),
                MAX_AMBIENCE_LAYERS,
            ),
            ("sound events", sounds.events.len(), MAX_SOUND_EVENTS),
            ("blasts", sounds.blast.len(), MAX_SOUND_ENTRIES),
            ("crack calibres", sounds.crack.len(), MAX_SOUND_ENTRIES),
        ] {
            if count > most {
                return Err(ProjectError::new(format!(
                    "the packs together name {count} {what}; a project's sounds name at most \
                     {most}, as one pack's do"
                )));
            }
        }
        Ok(SoundCatalog {
            packs: packs
                .iter()
                .map(|p| SoundPack {
                    id: p.id.to_owned(),
                    location: p.location.to_owned(),
                })
                .collect(),
            sounds,
            files,
            ambience_from,
        })
    }

    /// The `sounds` of every pack, layered.
    pub fn sounds(&self) -> &Sounds {
        &self.sounds
    }

    /// The packs in load order, the root last.
    pub fn packs(&self) -> &[SoundPack] {
        &self.packs
    }

    /// Whether no pack names a sound: nothing plays but a window's own.
    pub fn is_empty(&self) -> bool {
        self.sounds.is_empty()
    }

    /// Every file the sounds name, each once, with the pack it is read from.
    pub fn files(&self) -> impl Iterator<Item = (&str, &SoundPack)> {
        self.files
            .iter()
            .filter_map(|(path, index)| Some((path.as_str(), self.packs.get(*index)?)))
    }

    /// The pack the file `path` (under `assets/`) is read from: the last in load order that
    /// has it. The error names the file and the packs.
    pub fn source(&self, path: &str) -> Result<&SoundPack, String> {
        let inside = inside(path);
        self.files
            .get(inside)
            .and_then(|&index| self.packs.get(index))
            .ok_or_else(|| {
                format!(
                    "`{path}` is in none of the packs: {}",
                    self.packs
                        .iter()
                        .map(|p| p.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
    }

    /// The pack that declared the ambience layer `name` last, when a pack did.
    pub fn ambience_from(&self, name: &str) -> Option<&SoundPack> {
        self.sounds
            .ambience
            .iter()
            .position(|layer| layer.name == name)
            .and_then(|at| self.ambience_from.get(at))
            .and_then(|index| self.packs.get(*index))
    }

    /// What the catalog holds, as `project.info` says it: the names of the events and of the
    /// ambience layers (each with the pack that declared it), how many blast and crack entries
    /// there are, the step and the impact, how many files, and the packs.
    pub fn info(&self) -> serde_json::Value {
        let ambience: Vec<serde_json::Value> = self
            .sounds
            .ambience
            .iter()
            .map(|layer| {
                serde_json::json!({
                    "name": layer.name,
                    "pack": self.ambience_from(&layer.name).map(|p| p.id.as_str()),
                })
            })
            .collect();
        serde_json::json!({
            "events": self.sounds.events.keys().cloned().collect::<Vec<_>>(),
            "ambience": ambience,
            "blast": self.sounds.blast.len(),
            "crack": self.sounds.crack.len(),
            "step": self.sounds.step,
            "impact": self.sounds.impact,
            "files": self.files.len(),
            "packs": self.packs.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        })
    }
}

/// A path a manifest names (`assets/s/x.wav`) without the folder every asset is under: the
/// key of the asset catalog.
fn inside(path: &str) -> &str {
    path.strip_prefix("assets/").unwrap_or(path)
}

/// One pack's sounds as [`SoundCatalog::layer`] takes them: its id, where it is and its
/// manifest's `sounds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundPackSounds<'a> {
    /// The pack's id.
    pub id: &'a str,
    /// Where the pack is, as the host named it.
    pub location: &'a str,
    /// The pack's `sounds`.
    pub sounds: &'a Sounds,
}

impl SoundPackSounds<'_> {
    /// The pack's `pack.json`, as errors name it.
    fn file(&self) -> String {
        format!("{}/pack.json", self.location)
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn sounds(json: &str) -> Sounds {
        let manifest = crate::Manifest::parse(
            &format!(r#"{{"id": "x", "worlds": ["w"], "sounds": {json}}}"#),
            "pack.json",
        )
        .unwrap();
        manifest.sounds
    }

    fn pack<'a>(id: &'a str, location: &'a str, sounds: &'a Sounds) -> SoundPackSounds<'a> {
        SoundPackSounds {
            id,
            location,
            sounds,
        }
    }

    fn own(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn the_sounds_of_two_packs_layer_by_id_and_a_file_is_read_from_the_last_pack_that_has_it() {
        let map = sounds(
            r#"{"step": "assets/s/step_gravel.wav", "impact": "assets/s/impact.wav",
                "blast": [{"model": "assets/models/ak.glb", "near": "assets/s/ak_near.wav",
                           "middle": "assets/s/ak_mid.wav", "far": "assets/s/ak_far.wav"}],
                "events": {"rifle.shot": {"loudness_db": 160, "layers": [
                    {"name": "body", "files": ["assets/s/ak_body.wav"]}]}},
                "ambience": [
                    {"name": "wind", "files": ["assets/s/amb_wind.wav"],
                     "environment": ["open", "street"]},
                    {"name": "birds", "files": ["assets/s/amb_birds.wav"]}],
                "file_gain_db": {"assets/s/ak_body.wav": 1.5}}"#,
        );
        let scenario = sounds(
            r#"{"step": "assets/s/step_cobble.wav",
                "blast": [{"near": "assets/s/shot_near.wav", "middle": "assets/s/shot_mid.wav",
                           "far": "assets/s/shot_far.wav"}],
                "events": {"rifle.shot": {"loudness_db": 162, "layers": [
                    {"name": "body", "files": [{"file": "assets/s/ak_body.wav", "gain_db": 2}]}]},
                           "bell.ring": {"loudness_db": 95, "layers": [
                    {"name": "ring", "files": ["assets/s/bell.wav"]}]}},
                "ambience": [{"name": "wind", "files": ["assets/s/amb_wind_city.wav"],
                              "environment": ["open", "street"], "volume_db": -3}]}"#,
        );
        let packs = [
            pack("map", "/p/map", &map),
            pack("scenario", "/p/scenario", &scenario),
        ];
        let assets = [
            own(&[
                "s/step_gravel.wav",
                "s/impact.wav",
                "s/ak_near.wav",
                "s/ak_mid.wav",
                "s/ak_far.wav",
                "s/ak_body.wav",
                "s/amb_wind.wav",
                "s/amb_birds.wav",
            ]),
            own(&[
                "s/step_cobble.wav",
                "s/shot_near.wav",
                "s/shot_mid.wav",
                "s/shot_far.wav",
                "s/ak_body.wav",
                "s/bell.wav",
                "s/amb_wind_city.wav",
            ]),
        ];
        let catalog = SoundCatalog::layer(&packs, &assets).unwrap();
        let sounds = catalog.sounds();
        // The events: the dependency's rifle shot overridden whole by the scenario's, the
        // scenario's bell added; a dependency's gain for a file stays.
        assert_eq!(
            sounds.events.keys().collect::<Vec<_>>(),
            ["bell.ring", "rifle.shot"]
        );
        assert_eq!(sounds.events["rifle.shot"].loudness_db, 162.0);
        assert_eq!(sounds.file_gain_db("assets/s/bell.wav"), 0.0);
        assert_eq!(sounds.file_gain_db("assets/s/ak_body.wav"), 1.5);
        // The blasts: the named weapon's of the map, the default of the scenario.
        assert_eq!(sounds.blast.len(), 2);
        assert_eq!(
            sounds.blast[0].model.as_deref(),
            Some("assets/models/ak.glb")
        );
        assert_eq!(sounds.blast[1].near, "assets/s/shot_near.wav");
        // The step of the scenario, the impact of the map.
        assert_eq!(sounds.step.as_deref(), Some("assets/s/step_cobble.wav"));
        assert_eq!(sounds.impact.as_deref(), Some("assets/s/impact.wav"));
        // The ambience: the dependency's birds stay, its wind is the scenario's (quieter, its
        // own file), in the order of first appearance.
        let names: Vec<&str> = sounds.ambience.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["wind", "birds"]);
        assert_eq!(sounds.ambience[0].volume_db, -3.0);
        assert_eq!(sounds.ambience[0].files, ["assets/s/amb_wind_city.wav"]);
        // Every file once, and the pack each is read from: the scenario's where both have the
        // path (its `ak_body.wav` stands in for the map's), the map's where only it has it.
        let source = |path: &str| catalog.source(path).unwrap().id.as_str();
        assert_eq!(source("assets/s/ak_body.wav"), "scenario");
        assert_eq!(source("assets/s/amb_birds.wav"), "map");
        assert_eq!(source("assets/s/amb_wind.wav"), "map");
        assert_eq!(catalog.files().count(), 14);
        assert_eq!(catalog.packs()[1].location, "/p/scenario");
        // Which pack declared what.
        assert_eq!(catalog.ambience_from("wind").unwrap().id, "scenario");
        assert_eq!(catalog.ambience_from("birds").unwrap().id, "map");
        assert_eq!(catalog.ambience_from("nope"), None);
        let info = catalog.info();
        assert_eq!(
            info["ambience"],
            serde_json::json!([
                {"name": "wind", "pack": "scenario"},
                {"name": "birds", "pack": "map"}
            ])
        );
        assert_eq!(
            info["events"],
            serde_json::json!(["bell.ring", "rifle.shot"])
        );
        assert_eq!(info["files"], 14);
        assert_eq!(info["packs"], serde_json::json!(["map", "scenario"]));
        assert_eq!(info["step"], "assets/s/step_cobble.wav");
        // A file the sounds do not name: told, with the packs.
        let e = catalog.source("assets/s/nope.wav").unwrap_err();
        assert!(
            e.contains("`assets/s/nope.wav` is in none of the packs: map, scenario"),
            "{e}"
        );
        // Nothing named: empty.
        let none = SoundCatalog::layer(&[], &[]).unwrap();
        assert!(none.is_empty());
        assert_eq!(none.packs(), &[]);
    }

    #[test]
    fn a_file_no_pack_has_is_an_error_naming_the_file_the_field_and_the_packs_searched() {
        let map = sounds(r#"{"ambience": [{"name": "wind", "files": ["assets/s/amb_wind.wav"]}]}"#);
        let scenario = sounds(
            r#"{"ambience": [{"name": "rain", "files": ["assets/s/amb_rain.wav", "assets/s/amb_wind.wav"]}],
                "step": "assets/s/step_cobble.wav"}"#,
        );
        let packs = [
            pack("map", "/p/map", &map),
            pack("scenario", "/p/scenario", &scenario),
        ];
        let assets = [own(&["s/amb_wind.wav"]), own(&["s/step_cobble.wav"])];
        let e = SoundCatalog::layer(&packs, &assets)
            .unwrap_err()
            .to_string();
        assert!(e.contains("/p/scenario/pack.json"), "{e}");
        assert!(
            e.contains(
                "`assets/s/amb_rain.wav` (sounds.ambience[0].files[0]) is in none of the \
                 packs: map, scenario"
            ),
            "{e}"
        );
        // A dependency's file that only the root pack has is not found: a pack resolves its
        // references in itself and in what it depends on.
        let map = sounds(r#"{"step": "assets/s/step_cobble.wav"}"#);
        let scenario = sounds("{}");
        let packs = [
            pack("map", "/p/map", &map),
            pack("scenario", "/p/scenario", &scenario),
        ];
        let assets = [own(&[]), own(&["s/step_cobble.wav"])];
        let e = SoundCatalog::layer(&packs, &assets)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("`assets/s/step_cobble.wav` (sounds.step) is in none of the packs: map"),
            "{e}"
        );
    }

    #[test]
    fn every_file_that_plays_is_listed_with_its_field() {
        let s = sounds(
            r#"{"step": "assets/s/step.wav", "impact": "assets/s/impact.wav",
                "blast": [{"near": "assets/s/a.wav", "middle": "assets/s/b.wav", "far": "assets/s/c.wav"}],
                "crack": [{"samples": [{"miss_m": 1, "file": "assets/s/crack.wav"}]}],
                "events": {"e": {"loudness_db": 100, "layers": [{"name": "l", "files": [
                    "assets/s/x.wav", {"file": "assets/s/y.wav", "gain_db": 1}]}]}},
                "ambience": [{"name": "wind", "files": ["assets/s/w.wav"]}],
                "file_gain_db": {"assets/s/unused.wav": 2}}"#,
        );
        let refs = s.references();
        assert_eq!(
            refs,
            [
                ("assets/s/a.wav", "sounds.blast[0].near".to_owned()),
                ("assets/s/b.wav", "sounds.blast[0].middle".to_owned()),
                ("assets/s/c.wav", "sounds.blast[0].far".to_owned()),
                (
                    "assets/s/crack.wav",
                    "sounds.crack[0].samples[0].file".to_owned()
                ),
                ("assets/s/step.wav", "sounds.step".to_owned()),
                ("assets/s/impact.wav", "sounds.impact".to_owned()),
                (
                    "assets/s/x.wav",
                    "sounds.events.e.layers[0].files[0]".to_owned()
                ),
                (
                    "assets/s/y.wav",
                    "sounds.events.e.layers[0].files[1].file".to_owned()
                ),
                ("assets/s/w.wav", "sounds.ambience[0].files[0]".to_owned()),
            ]
        );
    }
}
