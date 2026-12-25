//! What an export writes, apart from its target: the marker that names the game
//! (`game.gamecraft.json`, read by the window, `apps/gamecraft/src/bundled.rs`), the game's
//! name, version and file names from its `pack.json`, `credits.txt` from `asset.credits`, and
//! the files of a bundle as one sorted tree ([`Tree`]) that a folder, a zip and an AppImage
//! are made of alike. A web export's marker names the fonts, the sounds and the languages the
//! export wrote beside the world file ([`marker_of_file`]); a native export needs none of them
//! in its marker: its packs keep their `assets/` and their `lang/` as a project's do.

use crate::export::zip::Entry;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The marker beside the program (natively) or beside the page (a web export).
pub const MARKER: &str = "game.gamecraft.json";
/// The folder a native bundle keeps the project's packs in.
pub const GAME_DIR: &str = "game";
/// The credits of the game's assets, beside the marker.
pub const CREDITS: &str = "credits.txt";
/// The world file of a web export: `<world>.gamecraft`.
pub fn world_file(world: &str) -> String {
    format!("{world}.gamecraft")
}

/// Most characters of a game's name in a file name.
const MAX_STEM_CHARS: usize = 100;

/// What the root pack's `pack.json` says of the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    /// The pack's id.
    pub id: String,
    /// The pack's name; the project folder's name when the manifest gives a blank one.
    pub name: String,
    /// The pack's version (`0.1.0` when it gives none).
    pub version: String,
}

impl Game {
    /// The game of the project in `project` (its folder's name is the fallback of `name`),
    /// from its manifest. The manifest's full rules are the engine's (the export opens the
    /// project with `gamecraft-cli` first); here only that there is an id and that the name
    /// and the version are text.
    pub fn of(manifest: &Value, project: &Path) -> Result<Game, String> {
        let shown = project.join("pack.json").display().to_string();
        let field = |key: &str| -> Result<Option<String>, String> {
            match manifest.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.clone())),
                Some(other) => Err(format!("`{shown}`: `{key}` is {other}; it is text")),
            }
        };
        let id = field("id")?
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| format!("`{shown}` has no `id`; a pack is known by its id"))?;
        let folder = project
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("game");
        let name = field("name")?
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| folder.to_string());
        let version = field("version")?
            .filter(|version| !version.trim().is_empty())
            .unwrap_or_else(|| "0.1.0".to_string());
        Ok(Game { id, name, version })
    }

    /// `<id>-<version>`, the stem of an export's file names, kept to what a file name holds
    /// (letters, digits, `.`, `-` and `_`), at most [`MAX_STEM_CHARS`] characters.
    pub fn stem(&self) -> String {
        let stem = format!("{}-{}", self.id, self.version);
        let mut kept: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '-'
                }
            })
            .take(MAX_STEM_CHARS)
            .collect();
        while kept.ends_with('.') {
            kept.pop();
        }
        kept
    }

    /// The id of the desktop entry and of the icon of the game's AppImage: the pack's id as a
    /// desktop entry name (ASCII letters, digits, `-` and `_`, starting with a letter), else
    /// `gamecraft`.
    pub fn desktop_id(&self) -> String {
        let mut id: String = self
            .id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        if !id.starts_with(|c: char| c.is_ascii_alphabetic()) {
            id = format!("game{id}");
        }
        if id.is_empty() {
            id = "gamecraft".to_string();
        }
        id
    }
}

/// The marker of a bundle that opens a project: the version key first, one key by line.
pub fn marker_of_project(game: &Game, project: &str, world: &str) -> String {
    format!(
        "{{\n  \"gamecraft_game\": 1,\n  \"name\": {},\n  \"project\": {},\n  \"world\": {},\n  \
         \"engine\": {}\n}}\n",
        quoted(&game.name),
        quoted(project),
        quoted(world),
        quoted(env!("CARGO_PKG_VERSION"))
    )
}

/// The marker of a bundle that opens a world file (a web export). The fonts of the game's
/// interface are named too ([`Interface::fonts`]): the page fetches them beside the file; `sounds`,
/// the manifest the export wrote beside the file when the project's packs name any sound
/// (`project.export`'s `sounds.manifest`: the `sounds` of every pack, layered), which the page
/// reads the world's sounds from as from a pack; and `languages`, the tags of the language
/// files the export wrote beside the file (`project.export`'s `languages.files`,
/// `lang/<tag>.json`: the project's languages, every pack's texts layered), which the page
/// reads into the session (`docs/design/locale.md`, *A bundle*); and `hud` and `menus`, the
/// HUD profiles with the one a window starts with and the ids of the menus the export wrote
/// beside the file ([`Interface`]; `docs/design/hud.md`, *A bundle*); and `catalogs`, the manifest and the
/// catalogs of the packs it wrote there (`docs/design/projects.md`, *An export*). Left out
/// when there are none.
pub fn marker_of_file(
    game: &Game,
    file: &str,
    sounds: Option<&str>,
    languages: &[String],
    interface: &Interface,
) -> String {
    let fonts = match &interface.fonts {
        Some((body, Some(title))) => format!(
            ",\n  \"fonts\": {{\n    \"body\": {},\n    \"title\": {}\n  }}",
            quoted(body),
            quoted(title)
        ),
        Some((body, None)) => format!(",\n  \"fonts\": {{\n    \"body\": {}\n  }}", quoted(body)),
        None => String::new(),
    };
    let sounds = sounds
        .map(|manifest| format!(",\n  \"sounds\": {}", quoted(manifest)))
        .unwrap_or_default();
    let languages = if languages.is_empty() {
        String::new()
    } else {
        let tags: Vec<String> = languages
            .iter()
            .map(|tag| format!("    {}", quoted(tag)))
            .collect();
        format!(",\n  \"languages\": [\n{}\n  ]", tags.join(",\n"))
    };
    let list = |items: &[String], indent: &str| -> String {
        let rows: Vec<String> = items
            .iter()
            .map(|item| format!("{indent}  {}", quoted(item)))
            .collect();
        format!("[\n{}\n{indent}]", rows.join(",\n"))
    };
    let hud = if interface.profiles.is_empty() && interface.default.is_none() {
        String::new()
    } else {
        let default = interface
            .default
            .as_ref()
            .map(|id| format!(",\n    \"default\": {}", quoted(id)))
            .unwrap_or_default();
        let profiles = match interface.profiles.is_empty() {
            true => "[]".to_string(),
            false => list(&interface.profiles, "    "),
        };
        format!(",\n  \"hud\": {{\n    \"profiles\": {profiles}{default}\n  }}")
    };
    let menus = if interface.menus.is_empty() {
        String::new()
    } else {
        format!(",\n  \"menus\": {}", list(&interface.menus, "  "))
    };
    let catalogs = if interface.catalogs.is_empty() {
        String::new()
    } else {
        format!(",\n  \"catalogs\": {}", list(&interface.catalogs, "  "))
    };
    let measured = interface
        .measured
        .as_ref()
        .map(|path| format!(",\n  \"measured\": {}", quoted(path)))
        .unwrap_or_default();
    format!(
        "{{\n  \"gamecraft_game\": 1,\n  \"name\": {},\n  \"file\": {},\n  \"engine\": {}{fonts}{sounds}{languages}{hud}{menus}{catalogs}{measured}\n}}\n",
        quoted(&game.name),
        quoted(file),
        quoted(env!("CARGO_PKG_VERSION"))
    )
}

/// The interface `project.export` wrote beside the world file (its answer's `interface`): the
/// HUD profiles as the manifest beside the file names them (`hud/<id>.json`), the id of the
/// one a window starts with, and the ids of the menus (`menus/<id>.json`), sorted. What a web
/// export's marker names for the page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Interface {
    pub profiles: Vec<String>,
    pub default: Option<String>,
    pub menus: Vec<String>,
    /// The fonts of the interface, the body's and the titles' when it has one of its own: paths
    /// inside `assets/`, as `project.export` answers them (`fonts`).
    pub fonts: Option<(String, Option<String>)>,
    /// The manifest and the catalogs of the packs beside the world file (`catalogs`), sorted.
    pub catalogs: Vec<String>,
    /// The file with what was measured of the models named only in play (`measured`).
    pub measured: Option<String>,
}

impl Interface {
    /// Every file of it, relative to the world file's folder.
    pub fn files(&self) -> Vec<String> {
        self.profiles
            .iter()
            .cloned()
            .chain(self.menus.iter().map(|id| format!("menus/{id}.json")))
            .chain(self.catalogs.iter().cloned())
            .chain(self.measured.clone())
            .collect()
    }
}

/// The interface, the fonts and the catalogs of `project.export`'s answer ([`Interface`]); none
/// of those that are null. A file that is not `hud/<name>.json` or `menus/<id>.json` is an error naming it: the
/// answer and this code disagree on where a bundle keeps its interface
/// (`docs/design/hud.md`, *A bundle*).
pub fn interface_of(exported: &Value) -> Result<Interface, String> {
    let texts = |part: &str, key: &str| -> Vec<String> {
        exported
            .get(part)
            .and_then(|answer| answer.get(key))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let inside = |file: &str, dir: &str| -> Result<String, String> {
        file.strip_prefix(dir)
            .and_then(|rest| rest.strip_suffix(".json"))
            .filter(|name| !name.is_empty() && !name.contains('/'))
            .map(str::to_string)
            .ok_or_else(|| {
                format!(
                    "project.export names the interface file `{file}`; a bundle keeps its HUD \
                     profiles as hud/<id>.json and its menus as menus/<id>.json beside the world \
                     file (docs/design/hud.md, A bundle); update xtask/src/export/bundle.rs"
                )
            })
    };
    let mut profiles = texts("interface", "profiles");
    for file in &profiles {
        inside(file, "hud/")?;
    }
    profiles.sort();
    let mut menus = Vec::new();
    for file in texts("interface", "menus") {
        menus.push(inside(&file, "menus/")?);
    }
    menus.sort();
    let text = |part: &str, key: &str| -> Option<String> {
        let text = exported.get(part)?.get(key)?.as_str()?;
        Some(text.to_string())
    };
    // The answer names a font by its file beside the world file, the marker inside `assets/`.
    let font = |key: &str| text("fonts", key).map(|path| path.replacen("assets/", "", 1));
    let mut catalogs = texts("catalogs", "files");
    catalogs.extend(text("catalogs", "manifest"));
    catalogs.sort();
    Ok(Interface {
        profiles,
        default: text("interface", "default"),
        menus,
        fonts: font("body").map(|body| (body, font("title"))),
        catalogs,
        measured: exported
            .get("measured")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// The tags of the language files `project.export` wrote beside the world file
/// (`languages.files`: `lang/<tag>.json`), sorted: what a web export's marker names. A file
/// that is not `lang/<tag>.json` is an error naming it: the answer and this code disagree on
/// where a bundle keeps its languages (`docs/design/locale.md`, *A bundle*).
pub fn language_tags(files: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        let Some(tag) = file
            .strip_prefix("lang/")
            .and_then(|rest| rest.strip_suffix(".json"))
            .filter(|tag| !tag.is_empty() && !tag.contains('/'))
        else {
            return Err(format!(
                "project.export names the language file `{file}`; a bundle keeps its languages \
                 as lang/<tag>.json beside the world file (docs/design/locale.md, A bundle); \
                 update xtask/src/export/bundle.rs"
            ));
        };
        out.push(tag.to_string());
    }
    out.sort();
    Ok(out)
}

/// `text` as a JSON string.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

/// A pack as `credits.txt` names it.
pub struct PackCredit<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub name: &'a str,
    pub license: Option<&'a str>,
    pub authors: Vec<String>,
}

/// `credits.txt`: the game, the engine, the credit lines of its CC-BY and OFL assets (the
/// `text` of `asset.credits`), its packs with their licences and authors, and every asset
/// under another licence as its record names it (`other` of `asset.credits`), since a game
/// shows what those licences ask.
pub fn credits(game: &Game, packs: &[PackCredit<'_>], text: &str, other: &[&Value]) -> String {
    let mut out = String::new();
    out.push_str(&format!("{} {}\n", game.name, game.version));
    out.push_str(&format!(
        "Made with GameCraft {}.\n",
        env!("CARGO_PKG_VERSION")
    ));
    out.push_str("\nCredits\n\n");
    if text.trim().is_empty() {
        out.push_str(
            "Every asset of this game is under CC0 or the engine's own; none asks for a credit.\n",
        );
    } else {
        out.push_str(text.trim_end_matches('\n'));
        out.push('\n');
    }
    if !other.is_empty() {
        out.push_str("\nAssets under other licences (show what each licence asks)\n\n");
        for asset in other {
            let field = |key: &str| -> String {
                asset
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            out.push_str(&format!(
                "- {}: {} — {} — {} — {}\n",
                field("path"),
                field("title"),
                field("author"),
                field("license"),
                field("source_url")
            ));
            let changes = field("changes");
            if !changes.is_empty() {
                out.push_str(&format!("  Changes: {changes}\n"));
            }
        }
    }
    out.push_str("\nPacks\n\n");
    for pack in packs {
        let mut line = format!("- {} {}: {}", pack.id, pack.version, pack.name);
        if let Some(license) = pack.license {
            line.push_str(&format!(" ({license})"));
        }
        if !pack.authors.is_empty() {
            line.push_str(&format!(" — {}", pack.authors.join(", ")));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// The files of a bundle: a path (`/` between its parts) to its bytes, in path order. Every
/// target writes the same tree ([`Tree::write_to`] into a folder, `export::zip` into an
/// archive, `appimage` into an AppDir), so the same project gives the same bytes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Tree {
    files: BTreeMap<String, Vec<u8>>,
}

impl Tree {
    pub fn new() -> Tree {
        Tree::default()
    }

    /// Adds a file; the error names the path when it is not plain and relative, or when the
    /// tree holds it already.
    pub fn insert(
        &mut self,
        path: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<(), String> {
        let path = path.into();
        let plain = "a plain relative path, with `/` between its parts";
        if path.is_empty()
            || path.starts_with('/')
            || path.ends_with('/')
            || path.contains('\\')
            || path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err(format!("`{path}` is not {plain}"));
        }
        if self.files.contains_key(&path) {
            return Err(format!("the bundle holds `{path}` already"));
        }
        self.files.insert(path, bytes.into());
        Ok(())
    }

    /// The file at `path`, when the tree holds it.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }

    /// How many files.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Every file, in path order.
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.files.iter().map(|(name, data)| Entry {
            name: name.clone(),
            data: data.clone(),
        })
    }

    /// Every path, in order.
    #[cfg(test)]
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> + '_ {
        self.files.keys().map(String::as_str)
    }

    /// Writes the tree into `dir`, which must not hold a file yet (an export writes into a
    /// folder of its own): each file read-only, each folder made as needed, in path order.
    pub fn write_to(&self, dir: &Path) -> Result<(), String> {
        if dir.exists()
            && std::fs::read_dir(dir)
                .map(|mut d| d.next().is_some())
                .unwrap_or(true)
        {
            return Err(format!(
                "`{}` holds files already; an export is written into a new or empty folder",
                dir.display()
            ));
        }
        for entry in self.entries() {
            let path = dir.join(&entry.name);
            let folder = path
                .parent()
                .ok_or_else(|| format!("`{}` has no folder", entry.name))?;
            crate::appimage::create_dir_all(folder)?;
            crate::appimage::write_file(&path, &entry.data)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_is_named_from_its_manifest_with_the_folder_as_the_fallback() {
        let manifest: Value = serde_json::from_str(
            r#"{"gamecraft_pack": 1, "id": "skirmish", "name": "Skirmish", "version": "0.2.0"}"#,
        )
        .unwrap();
        let game = Game::of(&manifest, Path::new("/p/skirmish-project")).unwrap();
        assert_eq!(
            game,
            Game {
                id: "skirmish".into(),
                name: "Skirmish".into(),
                version: "0.2.0".into(),
            }
        );
        assert_eq!(game.stem(), "skirmish-0.2.0");
        assert_eq!(game.desktop_id(), "skirmish");
        let bare: Value = serde_json::from_str(r#"{"id": "my.game"}"#).unwrap();
        let game = Game::of(&bare, Path::new("/p/Lantern Drift")).unwrap();
        assert_eq!(game.name, "Lantern Drift");
        assert_eq!(game.version, "0.1.0");
        assert_eq!(game.stem(), "my.game-0.1.0");
        assert_eq!(game.desktop_id(), "mygame", "dots go");
        let blank: Value = serde_json::from_str(r#"{"id": "x", "name": " "}"#).unwrap();
        assert_eq!(Game::of(&blank, Path::new("/p/x")).unwrap().name, "x");
        let number: Value = serde_json::from_str(r#"{"id": "x", "name": 3}"#).unwrap();
        assert!(
            Game::of(&number, Path::new("/p/x"))
                .unwrap_err()
                .contains("`name` is 3")
        );
        let none: Value = serde_json::from_str("{}").unwrap();
        assert!(
            Game::of(&none, Path::new("/p/x"))
                .unwrap_err()
                .contains("has no `id`")
        );
    }

    #[test]
    fn the_marker_is_written_as_the_window_reads_it() {
        let game = Game {
            id: "skirmish".into(),
            name: "The \"Skirmish\"".into(),
            version: "0.1.0".into(),
        };
        let marker = marker_of_project(&game, "game/skirmish-night", "village");
        assert_eq!(
            marker,
            format!(
                "{{\n  \"gamecraft_game\": 1,\n  \"name\": \"The \\\"Skirmish\\\"\",\n  \
                 \"project\": \"game/skirmish-night\",\n  \"world\": \"village\",\n  \
                 \"engine\": \"{}\"\n}}\n",
                env!("CARGO_PKG_VERSION")
            )
        );
        let value: Value = serde_json::from_str(&marker).unwrap();
        assert_eq!(value["gamecraft_game"], 1);
        assert_eq!(value["project"], "game/skirmish-night");
        let marker = marker_of_file(&game, "village.gamecraft", None, &[], &Interface::default());
        assert!(
            marker.contains("\"file\": \"village.gamecraft\""),
            "{marker}"
        );
        assert!(!marker.contains("project"), "{marker}");
        assert!(!marker.contains("fonts"), "{marker}");
        assert!(!marker.contains("sounds"), "{marker}");
        assert!(!marker.contains("languages"), "{marker}");
        assert_eq!(world_file("village"), "village.gamecraft");
        // The sounds of a project whose packs name any: the manifest beside the file.
        let marker = marker_of_file(
            &game,
            "village.gamecraft",
            Some("pack.json"),
            &[],
            &Interface::default(),
        );
        let value: Value = serde_json::from_str(&marker).unwrap();
        assert_eq!(value["sounds"], "pack.json");
        assert_eq!(value["gamecraft_game"], 1);
        assert!(value.get("languages").is_none(), "{marker}");
    }

    /// The languages of a project whose packs give any: the files beside its world file, their
    /// tags in the marker for the page, sorted, each a file the export wrote.
    #[test]
    fn the_marker_names_the_languages_of_the_project_and_only_files_beside_the_world_file() {
        let manifest: Value = serde_json::from_str(r#"{"id": "g", "name": "Game"}"#).unwrap();
        let game = Game::of(&manifest, Path::new("/p/g")).unwrap();
        let tags =
            language_tags(&["lang/nl-BE.json".to_string(), "lang/en.json".to_string()]).unwrap();
        assert_eq!(tags, ["en", "nl-BE"], "sorted");
        let marker = marker_of_file(
            &game,
            "village.gamecraft",
            Some("pack.json"),
            &tags,
            &Interface::default(),
        );
        assert!(
            marker.contains(
                "\"sounds\": \"pack.json\",\n  \"languages\": [\n    \"en\",\n    \"nl-BE\"\n  ]\n}"
            ),
            "{marker}"
        );
        let value: Value = serde_json::from_str(&marker).unwrap();
        assert_eq!(value["languages"], serde_json::json!(["en", "nl-BE"]));
        assert_eq!(value["sounds"], "pack.json");
        // A file the export did not name as lang/<tag>.json: the two disagree, an error says so.
        assert_eq!(language_tags(&[]).unwrap(), Vec::<String>::new());
        for (file, said) in [
            ("en.json", "`en.json`"),
            ("lang/nested/en.json", "`lang/nested/en.json`"),
            ("lang/en.txt", "`lang/en.txt`"),
            ("lang/.json", "`lang/.json`"),
        ] {
            let e = language_tags(&[file.to_string()]).unwrap_err();
            assert!(e.contains(said), "{e}");
            assert!(e.contains("lang/<tag>.json beside the world file"), "{e}");
        }
    }

    /// The answer names the fonts by their files, whatever the manifest calls them; the marker
    /// by their paths inside `assets/`, which is what the page reads.
    #[test]
    fn the_marker_names_the_fonts_and_the_catalogs_the_export_answers() {
        let manifest: Value = serde_json::from_str(
            r#"{"id": "g", "name": "Game", "fonts": {"body": "round", "title": "round-bold"}}"#,
        )
        .unwrap();
        let game = Game::of(&manifest, Path::new("/p/g")).unwrap();
        let mut exported = serde_json::json!({
            "fonts": {"body": "assets/fonts/round.ttf", "title": "assets/fonts/round-bold.ttf"},
            "catalogs": {"manifest": "pack.json", "files": ["graphs/limp.json", "ammo.json"],
                "written": []},
            "measured": "measured.bin",
        });
        let marker = |exported: &Value| -> Value {
            let beside = interface_of(exported).unwrap();
            let marker = marker_of_file(&game, "village.gamecraft", None, &[], &beside);
            serde_json::from_str(&marker).unwrap()
        };
        let value = marker(&exported);
        assert_eq!(
            value["fonts"],
            serde_json::json!({"body": "fonts/round.ttf", "title": "fonts/round-bold.ttf"})
        );
        let catalogs = ["ammo.json", "graphs/limp.json", "pack.json"];
        assert_eq!(value["catalogs"], serde_json::json!(catalogs));
        assert_eq!(value["measured"], "measured.bin");
        // Each is a file the export is checked to have written.
        let files = interface_of(&exported).unwrap().files();
        assert_eq!(files[..3], catalogs);
        assert_eq!(files[3..], ["measured.bin"]);
        // One font only: the titles' are the body's. No catalogs: not named.
        exported["fonts"]["title"] = Value::Null;
        exported["catalogs"] = Value::Null;
        let value = marker(&exported);
        assert_eq!(
            value["fonts"],
            serde_json::json!({"body": "fonts/round.ttf"})
        );
        assert!(value.get("catalogs").is_none(), "{value}");
    }

    #[test]
    fn the_credits_name_the_game_the_engine_the_assets_and_the_packs() {
        let game = Game {
            id: "g".into(),
            name: "Game".into(),
            version: "0.3.0".into(),
        };
        let packs = [PackCredit {
            id: "g",
            version: "0.3.0",
            name: "Game",
            license: Some("MIT"),
            authors: vec!["A".to_string(), "B".to_string()],
        }];
        let other = serde_json::json!([
            {"path": "models/rifle.glb", "title": "Rifle", "author": "X", "license": "GPL-3.0-only",
             "source_url": "https://example.invalid/r", "changes": "scaled"}
        ]);
        let others = [&other[0]];
        let text = credits(
            &game,
            &packs,
            "Crate by Y — CC-BY-4.0 — https://example.invalid/c\n",
            &others,
        );
        assert_eq!(
            text,
            format!(
                "Game 0.3.0\nMade with GameCraft {}.\n\nCredits\n\nCrate by Y — CC-BY-4.0 — \
                 https://example.invalid/c\n\nAssets under other licences (show what each \
                 licence asks)\n\n- models/rifle.glb: Rifle — X — GPL-3.0-only — \
                 https://example.invalid/r\n  Changes: scaled\n\nPacks\n\n- g 0.3.0: Game \
                 (MIT) — A, B\n",
                env!("CARGO_PKG_VERSION")
            )
        );
        let plain = credits(&game, &packs, "", &[]);
        assert!(
            plain.contains("Every asset of this game is under CC0"),
            "{plain}"
        );
        assert!(!plain.contains("other licences"), "{plain}");
    }

    #[test]
    fn a_tree_is_sorted_refuses_a_bad_path_and_writes_itself_once() {
        let mut tree = Tree::new();
        tree.insert("credits.txt", b"c".to_vec()).unwrap();
        tree.insert("game/a/pack.json", b"{}".to_vec()).unwrap();
        tree.insert("game.gamecraft.json", b"{}".to_vec()).unwrap();
        assert_eq!(
            tree.paths().collect::<Vec<_>>(),
            ["credits.txt", "game.gamecraft.json", "game/a/pack.json"],
            "byte order: `.` (0x2E) sorts before `/` (0x2F)"
        );
        assert_eq!(tree.len(), 3);
        assert_eq!(tree.get("credits.txt"), Some(b"c".as_slice()));
        assert!(tree.get("nope").is_none());
        let e = tree.insert("credits.txt", b"x".to_vec()).unwrap_err();
        assert!(e.contains("already"), "{e}");
        for bad in ["", "/a", "a/", "a/../b", "a//b", "a\\b"] {
            let e = tree.insert(bad, Vec::new()).unwrap_err();
            assert!(e.contains("is not a plain relative path"), "{bad}: {e}");
        }
        let dir = std::env::temp_dir().join(format!("xtask-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        tree.write_to(&dir).unwrap();
        assert_eq!(std::fs::read(dir.join("game/a/pack.json")).unwrap(), b"{}");
        let e = tree.write_to(&dir).unwrap_err();
        assert!(e.contains("holds files already"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The interface of a project whose packs give a HUD profile and menus: the files beside
    /// its world file, named in the marker for the page as a `pack.json` names its `hud`.
    #[test]
    fn the_marker_names_the_hud_and_the_menus_the_export_wrote_beside_the_world_file() {
        let manifest: Value = serde_json::from_str(r#"{"id": "g", "name": "Game"}"#).unwrap();
        let game = Game::of(&manifest, Path::new("/p/g")).unwrap();
        let exported: Value = serde_json::from_str(
            r#"{"interface": {"manifest": "pack.json", "profiles": ["hud/hearthward.json"],
                "default": "hearthward", "menus": ["menus/won.json", "menus/lost.json"],
                "written": []}}"#,
        )
        .unwrap();
        let interface = interface_of(&exported).unwrap();
        assert_eq!(interface.profiles, ["hud/hearthward.json"]);
        assert_eq!(interface.default.as_deref(), Some("hearthward"));
        assert_eq!(interface.menus, ["lost", "won"], "ids, sorted");
        assert_eq!(
            interface.files(),
            ["hud/hearthward.json", "menus/lost.json", "menus/won.json"]
        );
        let marker = marker_of_file(&game, "village.gamecraft", None, &[], &interface);
        assert!(
            marker.ends_with(
                "  \"hud\": {\n    \"profiles\": [\n      \"hud/hearthward.json\"\n    ],\n    \"default\": \"hearthward\"\n  },\n  \"menus\": [\n    \"lost\",\n    \"won\"\n  ]\n}\n"
            ),
            "{marker}"
        );
        let value: Value = serde_json::from_str(&marker).unwrap();
        assert_eq!(
            value["hud"],
            serde_json::json!({"profiles": ["hud/hearthward.json"], "default": "hearthward"})
        );
        assert_eq!(value["menus"], serde_json::json!(["lost", "won"]));
        // Menus alone: no `hud`.
        let menus_only = Interface {
            menus: vec!["won".into()],
            ..Interface::default()
        };
        let marker = marker_of_file(&game, "village.gamecraft", None, &[], &menus_only);
        let value: Value = serde_json::from_str(&marker).unwrap();
        assert!(value.get("hud").is_none(), "{marker}");
        assert_eq!(value["menus"], serde_json::json!(["won"]));
        // None, and an answer that names a file elsewhere.
        assert_eq!(
            interface_of(&serde_json::json!({"interface": null})).unwrap(),
            Interface::default()
        );
        let marker = marker_of_file(&game, "village.gamecraft", None, &[], &Interface::default());
        assert!(
            !marker.contains("hud") && !marker.contains("menus"),
            "{marker}"
        );
        for bad in [
            serde_json::json!({"interface": {"profiles": ["ui/x.json"], "menus": []}}),
            serde_json::json!({"interface": {"profiles": [], "menus": ["menus/a/b.json"]}}),
        ] {
            let error = interface_of(&bad).unwrap_err();
            assert!(error.contains("docs/design/hud.md"), "{error}");
        }
    }
}
