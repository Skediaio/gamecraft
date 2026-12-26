//! What a window shows of a game while the rest of its project is read
//! (`docs/design/hud.md`, *The window opens first*): the world's name, the loading screens, the
//! languages and the fonts, known from each pack's `pack.json`, `loading/`, `lang/` and
//! `world.json` alone. What is wrong with a file is left out here and said by the open of the
//! project, which reads every file. Pure: no files, no clock.

use crate::fields::{merge, parse_world};
use crate::fonts::FontSpec;
use crate::locale::Table;
use crate::pack::PackSource;
use crate::paths::world_path;
use crate::project::chosen_world;
use crate::{Manifest, ProjectError, dependency_order, loading};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The cover of a project ([`Cover::of`]).
#[derive(Clone, Debug, Default)]
pub struct Cover {
    /// The name of the world that opens; `None` when its file does not say.
    pub title: Option<String>,
    /// The packs' loading screens under the engine's own.
    pub loading: loading::Catalog,
    /// The language files of the packs, in load order
    /// ([`crate::PacksLayered::locale`]).
    pub locale: Vec<BTreeMap<String, Table>>,
    /// The interface's fonts, and the id of the pack that names them.
    pub fonts: Option<(String, FontSpec)>,
    /// The packs in load order, dependencies first and the root last.
    pub packs: Vec<String>,
}

impl Cover {
    /// The cover of the project whose root pack is `root`, for the world `world` names or the
    /// one that opens without a name ([`crate::Project::opening`]). A pack that cannot be used
    /// is an error; anything else that is wrong is left out.
    pub fn of(
        root: &str,
        packs: &BTreeMap<String, PackSource>,
        world: Option<&str>,
    ) -> Result<Cover, ProjectError> {
        // The manifests alone: the vector sheets of a pack's maps are not among its small files.
        let mut manifests: BTreeMap<String, Manifest> = BTreeMap::new();
        for (id, source) in packs {
            let file = format!("{}/pack.json", source.location);
            let text = source.files.get("pack.json").map_or("", String::as_str);
            manifests.insert(id.clone(), Manifest::parse(text, &file)?);
        }
        let order = dependency_order(root, &manifests)?;
        let mut cover = Cover {
            loading: loading::Catalog::engine(),
            ..Cover::default()
        };
        for id in &order {
            let (Some(source), Some(manifest)) = (packs.get(id), manifests.get(id)) else {
                continue;
            };
            cover
                .loading
                .add_pack(id, &crate::bundle::loading_files(source));
            let tables = crate::locale::pack_tables(&source.files, &source.location);
            cover.locale.push(tables.unwrap_or_default());
            if let Some(fonts) = manifest.fonts.as_ref().filter(|f| f.validate().is_ok()) {
                cover.fonts = Some((id.clone(), fonts.clone()));
            }
        }
        // The world's name merges in load order, as its other fields do.
        if let Ok(world) = chosen_world(root, &order, &manifests, world) {
            let path = world_path(&world);
            let mut fields: Map<String, Value> = Map::new();
            for source in order.iter().filter_map(|id| packs.get(id)) {
                if let Some(text) = source.files.get(&path)
                    && let Ok(given) = parse_world(text, &path)
                {
                    merge(&mut fields, &given);
                }
            }
            let name = fields.get("name").and_then(Value::as_str);
            cover.title = name.map(str::to_owned);
        }
        cover.packs = order;
        Ok(cover)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(files: &[(&str, &str)]) -> PackSource {
        PackSource {
            location: "p".into(),
            files: files
                .iter()
                .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
                .collect(),
            assets: BTreeMap::new(),
            binary: BTreeMap::new(),
        }
    }

    const SCREEN: &str = r#"{"gamecraft_loading": 1, "id": "default",
        "background": {"color": [1, 0, 0, 1], "image": "ui/front.png"}, "widgets": []}"#;

    /// The small files alone say what the window shows, whatever is wrong with the rest and
    /// without what the manifest names besides (a map's vector sheet).
    #[test]
    fn the_small_files_say_the_name_the_screen_the_words_and_the_fonts() {
        let base = pack(&[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "base", "name": "Base", "fonts": {"body": "round"}}"#,
            ),
            ("loading/default.json", SCREEN),
            (
                "lang/en.json",
                r#"{"gamecraft_lang": 1, "lang": "en", "messages": {"a.b": "Hello"}}"#,
            ),
        ]);
        let game = pack(&[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "game", "name": "Game", "worlds": ["one", "two"],
                    "depends": [{"id": "base"}],
                    "maps": [{"name": "survey", "vector": "maps/survey.json", "grid":
                        {"origin_m": [0, 0], "square_m": 100, "figures": 6}}]}"#,
            ),
            ("worlds/one/world.json", r#"{"name": "First", "seed": 1}"#),
            ("worlds/two/world.json", r#"{"name": "Second", "seed": 1}"#),
            ("lang/en.json", "not a language file"),
        ]);
        let packs = BTreeMap::from([("base".to_owned(), base), ("game".to_owned(), game)]);
        let cover = Cover::of("game", &packs, None).unwrap();
        assert_eq!(cover.title.as_deref(), Some("First"));
        assert_eq!(cover.packs, ["base", "game"]);
        assert_eq!(cover.loading.chosen(None).images(), ["ui/front.png"]);
        assert_eq!(cover.locale.len(), 2);
        let (named_by, fonts) = cover.fonts.unwrap();
        assert_eq!((named_by.as_str(), fonts.body.as_str()), ("base", "round"));
        let second = Cover::of("game", &packs, Some("two")).unwrap();
        assert_eq!(second.title.as_deref(), Some("Second"));
        // A world no pack has is the open's to refuse: the cover has no name for it.
        assert_eq!(Cover::of("game", &packs, Some("x")).unwrap().title, None);
    }
}
