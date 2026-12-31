//! A bundled game: the game an export (`cargo xtask export`, `docs/releasing.md`,
//! *Exporting a game*) put beside the window, as a project folder or as a world file, named
//! by the marker `game.gamecraft.json`. The window that starts without a world opens it:
//! natively from the folder of its program (or the folder above it, where an AppImage keeps
//! it), in the page from the folder of the page, which the page's head says with a `<meta>`
//! ([`PAGE_META`]).
//!
//! The marker is a document of format `gamecraft_game` 1 (`docs/design/formats.md`):
//! `{"gamecraft_game": 1, "name", "world"?, "project" | "file", "engine"?, "fonts"?,
//! "sounds"?, "languages"?, "hud"?, "menus"?, "catalogs"?, "measured"?}`. `project` is a project folder, relative to the marker, opened with the world
//! `world` names (else its first); `file` is a `.gamecraft` world file beside the marker, with
//! its `assets/` folder, which is what the page in a browser opens. Exactly one of the two.
//! `fonts` ([`Fonts`]) names the interface's fonts beside the file (`assets/fonts/`), for a
//! bundle whose pack gives its screens a font (`docs/design/ui.md`, *Fonts*). `sounds` names
//! the manifest an export wrote beside the file (`pack.json`: the `sounds` of every pack of
//! the project, layered), which the page reads the world's sounds from as from a pack; left
//! out when nothing names a sound. `languages` names the language files an export wrote beside
//! the file (`lang/<tag>.json`: the project's languages, every pack's texts layered), which the
//! page reads into the session ([`language_tables`]) as the pack of a world file gives them to
//! a native host; left out when the project's packs give no language (`docs/design/locale.md`,
//! *A bundle*). `hud` names the HUD profiles an export wrote beside the file (`hud/<id>.json`)
//! and the one a window starts with, as a `pack.json` names them, and `menus` the ids of the
//! menus it wrote (`menus/<id>.json`): the project's, every pack's layered, which the page
//! reads into the session ([`interface`]); left out when the packs give none
//! (`docs/design/hud.md`, *A bundle*). `catalogs` names the other files of the pack the export
//! wrote beside the file, its `pack.json` first among them: the rounds, the kinds of road
//! marking, the effect presets, the state machines, the controls, the layout of the inventory
//! screen, the loading screens and the vector layers of the map sheets, which the page reads
//! ([`Catalogs`]; `docs/design/projects.md`, *An export*).

use gamecraft_project::locale::{self, LangFile, Table};
use gamecraft_world::format::Format;
use serde_json::{Map, Value};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

/// The marker's file name, beside the program natively and at the root of a web export.
pub const MARKER: &str = "game.gamecraft.json";

/// The `<meta>` in the head of a page that starts a bundled game: its content names the
/// marker beside the page ([`MARKER`], as a web export writes it). The window's own page has
/// none: it bundles no game and asks for nothing, since a request for a marker that is not
/// there is a 404 in the browser's console.
pub const PAGE_META: &str = "gamecraft-game";

/// The format of the marker (`docs/design/formats.md`): version 1, no older one.
pub const GAME_FORMAT: Format = Format {
    kind: "a game bundle",
    key: "gamecraft_game",
    current: 1,
    steps: &[],
};

/// Most characters in a game's name, in a path of the marker and in the engine's version.
const MAX_NAME_CHARS: usize = 200;
const MAX_PATH_CHARS: usize = 400;
/// Most languages a bundle's marker names: a pack gives at most 32 (`locale::MAX_LANGS`), and
/// a project's layered languages are a handful; the list sizes what the page fetches.
const MAX_BUNDLE_LANGS: usize = 128;
/// Most menus a bundle's marker names: a pack gives at most 16 (`menu::MAX_MENUS`), and the
/// packs of a project are layered by id; the list sizes what the page fetches.
const MAX_BUNDLE_MENUS: usize = 128;
/// Most catalog files a bundle's marker names: a pack's state machines, map sheets and loading
/// screens have caps of their own, and the rest is a file each.
const MAX_BUNDLE_CATALOGS: usize = 128;
/// The pack the files beside a bundle's world file stand for, as `hud.list` and `menu.list`
/// name it (a native host that opens the file names the manifest's pack the same).
pub const BUNDLE_PACK: &str = "export";

/// The game a marker names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    /// The game's name, for the window's title.
    pub name: String,
    /// A project folder, relative to the marker's folder, with `/` between its parts.
    pub project: Option<String>,
    /// The world of the project the window opens; `None` is the project's first.
    pub world: Option<String>,
    /// A `.gamecraft` world file, relative to the marker's folder.
    pub file: Option<String>,
    /// The version of the engine that made the bundle, as the marker writes it.
    pub engine: Option<String>,
    /// The fonts of the game's interface, beside a world file's `assets/` folder; `None`
    /// when its pack gives none (the engine's fonts) or the bundle is a project.
    pub fonts: Option<Fonts>,
    /// The manifest of the sounds beside a world file's `assets/` folder (`pack.json`, as an
    /// export writes it: the `sounds` of every pack of the project, layered), for the page in
    /// a browser; `None` when the packs name no sound or the bundle is a project.
    pub sounds: Option<String>,
    /// The languages beside a world file (`lang/<tag>.json`, as an export writes them: the
    /// project's languages, every pack's texts layered), their tags canonical and sorted, for
    /// the page in a browser ([`language_tables`]); empty when the packs give no language or
    /// the bundle is a project. A native host needs no marker for them: `file.open` reads the
    /// folder the world file finds.
    pub languages: Vec<String>,
    /// The HUD profiles beside a world file (`hud/<id>.json`, as an export writes them: the
    /// project's, layered by id) and the one a window starts with, as a `pack.json` names
    /// them, for the page in a browser ([`interface`]); `None` when the packs give none or
    /// the bundle is a project.
    pub hud: Option<gamecraft_project::hud::HudSpec>,
    /// The ids of the menus beside a world file (`menus/<id>.json`, the project's packs',
    /// layered by id), sorted, for the page in a browser; empty when the packs give none.
    pub menus: Vec<String>,
    /// The manifest and the catalogs beside a world file (`pack.json`, `ammo.json`,
    /// `graphs/<id>.json`, ...), sorted, for the page in a browser ([`Catalogs::read`]); empty
    /// when the packs give none or the bundle is a project.
    pub catalogs: Vec<String>,
    /// The file beside a world file with what the export measured of the models named only
    /// while the game is played ([`gamecraft_world::ModelMeasurements`]), for the page in a
    /// browser; `None` when there are none or the bundle is a project.
    pub measured: Option<String>,
}

/// The fonts of a bundled game's interface, as its marker names them: the body's and the
/// titles', by their paths inside a pack's `assets/` folder (`fonts/round.ttf`), where the
/// export copied them beside the world file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fonts {
    pub body: String,
    pub title: Option<String>,
}

impl Fonts {
    /// The marker's `fonts`, written as xtask writes it.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("body".into(), Value::from(self.body.clone()));
        if let Some(title) = &self.title {
            map.insert("title".into(), Value::from(title.clone()));
        }
        Value::Object(map)
    }

    /// The paths of the fonts as the renderer is told them ([`crate::Game::set_bundle_fonts`]).
    pub fn paths(&self) -> (String, Option<String>) {
        (self.body.clone(), self.title.clone())
    }
}

impl Game {
    /// Reads the marker from `text`; `file` names it in errors. A document of another format
    /// version is refused whole, as every document is, and so is one that names no game, or
    /// two.
    pub fn parse(text: &str, file: &str) -> Result<Game, String> {
        let mut value: Value = serde_json::from_str(text)
            .map_err(|e| format!("{file}: not valid JSON: {e}; a game bundle is a JSON object"))?;
        let Some(map) = value.as_object_mut() else {
            return Err(format!(
                "{file}: a game bundle is a JSON object, not {value}"
            ));
        };
        GAME_FORMAT.read(map).map_err(|e| format!("{file}: {e}"))?;
        let unknown = |key: &str| -> String {
            format!(
                "{file}: unknown key `{key}`; a game bundle holds gamecraft_game, name, project \
                 or file, world, engine, fonts, sounds, languages, hud, menus, catalogs \
                 and measured (GameCraft {})",
                gamecraft_world::format::ENGINE_VERSION
            )
        };
        let game = Game {
            // `required` makes it `Some`: a blank or missing name was refused above.
            name: text_field(map, file, "name", true)?.unwrap_or_default(),
            project: text_field(map, file, "project", false)?,
            world: text_field(map, file, "world", false)?,
            file: text_field(map, file, "file", false)?,
            engine: text_field(map, file, "engine", false)?,
            fonts: fonts_field(map, file)?,
            sounds: text_field(map, file, "sounds", false)?,
            languages: languages_field(map, file)?,
            hud: hud_field(map, file)?,
            menus: menus_field(map, file)?,
            catalogs: catalogs_field(map, file)?,
            measured: text_field(map, file, "measured", false)?,
        };
        for key in map.keys() {
            if !matches!(
                key.as_str(),
                "gamecraft_game"
                    | "name"
                    | "project"
                    | "world"
                    | "file"
                    | "engine"
                    | "fonts"
                    | "sounds"
                    | "languages"
                    | "hud"
                    | "menus"
                    | "catalogs"
                    | "measured"
            ) {
                return Err(unknown(key));
            }
        }
        match (&game.project, &game.file) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{file}: the bundle names both a project and a file; it opens one game"
                ));
            }
            (None, None) => {
                return Err(format!(
                    "{file}: the bundle names neither a project nor a file; one of the two is \
                     missing"
                ));
            }
            _ => {}
        }
        if let Some(project) = &game.project {
            plain_path(project, file, "project")?;
        }
        if let Some(world) = &game.world {
            if game.project.is_none() {
                return Err(format!(
                    "{file}: `world` {world:?} goes with a project; a file is one world"
                ));
            }
            if !gamecraft_project::is_plain_name(world) {
                return Err(format!(
                    "{file}: `world` {world:?} is not a plain name: 1 to 64 ASCII letters, \
                     digits, `-` and `_`"
                ));
            }
        }
        if let Some(file_path) = &game.file {
            plain_path(file_path, file, "file")?;
            if !file_path.ends_with(".gamecraft") {
                return Err(format!(
                    "{file}: `file` {file_path:?} is not a world file; it ends in .gamecraft"
                ));
            }
        }
        if game.fonts.is_some() && game.file.is_none() {
            return Err(format!(
                "{file}: `fonts` goes with a `file`, whose assets/ folder holds them"
            ));
        }
        if let Some(manifest) = &game.sounds {
            plain_path(manifest, file, "sounds")?;
            if !manifest.ends_with(".json") {
                return Err(format!(
                    "{file}: `sounds` {manifest:?} is not a manifest; it ends in .json, as \
                     the pack.json an export writes beside the world file"
                ));
            }
            if game.file.is_none() {
                return Err(format!(
                    "{file}: `sounds` goes with a `file`, beside which the manifest lies"
                ));
            }
        }
        if !game.languages.is_empty() && game.file.is_none() {
            return Err(format!(
                "{file}: `languages` goes with a `file`, beside which lang/ holds them"
            ));
        }
        if (game.hud.is_some() || !game.menus.is_empty()) && game.file.is_none() {
            return Err(format!(
                "{file}: `hud` and `menus` go with a `file`, beside which hud/ and menus/ hold \
                 them; a project's packs keep their own"
            ));
        }
        if !game.catalogs.is_empty() && game.file.is_none() {
            return Err(format!(
                "{file}: `catalogs` goes with a `file`, beside which they lie"
            ));
        }
        if let Some(measured) = &game.measured {
            plain_path(measured, file, "measured")?;
            if game.file.is_none() {
                return Err(format!(
                    "{file}: `measured` goes with a `file`, beside which it lies"
                ));
            }
        }
        Ok(game)
    }

    /// The fonts of the game's interface, as its marker names them.
    pub fn fonts(&self) -> Option<(String, Option<String>)> {
        self.fonts.as_ref().map(Fonts::paths)
    }

    /// The manifest of the world's sounds beside the file, as its marker names it: relative
    /// to the marker's folder (`pack.json`).
    pub fn sounds(&self) -> Option<&str> {
        self.sounds.as_deref()
    }

    /// The marker's document, as xtask writes it: the version key first.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("gamecraft_game".into(), Value::from(1));
        map.insert("name".into(), Value::from(self.name.clone()));
        if let Some(project) = &self.project {
            map.insert("project".into(), Value::from(project.clone()));
            if let Some(world) = &self.world {
                map.insert("world".into(), Value::from(world.clone()));
            }
        }
        if let Some(file) = &self.file {
            map.insert("file".into(), Value::from(file.clone()));
        }
        if let Some(engine) = &self.engine {
            map.insert("engine".into(), Value::from(engine.clone()));
        }
        if let Some(fonts) = &self.fonts {
            map.insert("fonts".into(), fonts.to_value());
        }
        if let Some(sounds) = &self.sounds {
            map.insert("sounds".into(), Value::from(sounds.clone()));
        }
        if !self.languages.is_empty() {
            map.insert(
                "languages".into(),
                Value::Array(
                    self.languages
                        .iter()
                        .map(|tag| Value::from(tag.clone()))
                        .collect(),
                ),
            );
        }
        if let Some(hud) = &self.hud {
            map.insert("hud".into(), hud.to_value());
        }
        if !self.menus.is_empty() {
            map.insert(
                "menus".into(),
                Value::Array(
                    self.menus
                        .iter()
                        .map(|id| Value::from(id.clone()))
                        .collect(),
                ),
            );
        }
        if !self.catalogs.is_empty() {
            map.insert("catalogs".into(), Value::from(self.catalogs.clone()));
        }
        if let Some(measured) = &self.measured {
            map.insert("measured".into(), Value::from(measured.clone()));
        }
        Value::Object(map)
    }
}

/// The marker's `hud`: absent or `null` is none; else what a `pack.json` writes as its `hud`
/// (`{"profiles": ["hud/<id>.json"], "default": "<id>"}`), read by the same rules.
fn hud_field(
    map: &Map<String, Value>,
    file: &str,
) -> Result<Option<gamecraft_project::hud::HudSpec>, String> {
    match map.get("hud") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => gamecraft_project::hud::HudSpec::from_value(value)
            .map(Some)
            .map_err(|why| format!("{file}: {why}")),
    }
}

/// The marker's `menus`: absent, `null` or empty is none; else a list of menu ids (plain
/// names, each once, at most [`MAX_BUNDLE_MENUS`]), sorted.
fn menus_field(map: &Map<String, Value>, file: &str) -> Result<Vec<String>, String> {
    let items = match map.get("menus") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(value) => {
            return Err(format!(
                "{file}: `menus` is {value}; it is a list of menu ids, or left out"
            ));
        }
    };
    if items.len() > MAX_BUNDLE_MENUS {
        return Err(format!(
            "{file}: `menus` lists {} menus; a bundle names at most {MAX_BUNDLE_MENUS}",
            items.len()
        ));
    }
    let mut out: Vec<String> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let Some(id) = item
            .as_str()
            .filter(|id| gamecraft_project::is_plain_name(id))
        else {
            return Err(format!(
                "{file}: `menus[{index}]` is {item}; it is a menu's id: 1 to 64 ASCII letters, \
                 digits, `-` and `_`"
            ));
        };
        if out.iter().any(|seen| seen == id) {
            return Err(format!(
                "{file}: `menus` lists {id:?} twice; a menu is one file"
            ));
        }
        out.push(id.to_string());
    }
    out.sort();
    Ok(out)
}

/// The interface of a bundled game, for the session
/// (`gamecraft_engine::Session::set_hud_catalog` and `set_menus`): `profiles` are the paths
/// the marker's `hud` names with the text of each file as it was fetched, `default` the id of
/// the profile a window starts with, `menus` the marker's ids with the text of each
/// `menus/<id>.json`. Each is read as a pack's file is, an error naming the file and what is
/// wrong; the default must be a profile. A menu file that cannot be read leaves the engine's
/// menu in place, said in the catalog's `problems`, as for a project. The profiles and
/// the menus are the pack [`BUNDLE_PACK`]'s, the menus over the engine's own.
pub fn interface(
    profiles: &[(String, String)],
    default: Option<&str>,
    menus: &[(String, String)],
) -> Result<
    (
        gamecraft_project::hud::HudCatalog,
        gamecraft_project::menu::Catalog,
    ),
    String,
> {
    use std::sync::Arc;
    let mut parsed: Vec<Arc<gamecraft_project::hud::Profile>> = Vec::new();
    for (path, text) in profiles {
        let profile =
            gamecraft_project::hud::Profile::parse(text, path).map_err(|e| e.to_string())?;
        if parsed.iter().any(|seen| seen.id == profile.id) {
            return Err(format!(
                "{path}: the profile id {:?} is already used by another file of the bundle",
                profile.id
            ));
        }
        parsed.push(Arc::new(profile));
    }
    let mut hud = gamecraft_project::hud::HudCatalog::default();
    hud.add_pack(BUNDLE_PACK, &parsed, default);
    hud.check_default(MARKER).map_err(|e| e.to_string())?;
    let mut given: Vec<Arc<gamecraft_project::menu::Menu>> = Vec::new();
    for (id, text) in menus {
        let path = gamecraft_project::menu::menu_path(id);
        let menu = gamecraft_project::menu::Menu::of_file(text, &path, id, given.len());
        if given.iter().any(|seen| seen.id == menu.id) {
            return Err(format!(
                "{path} is named twice in the bundle's menus; a menu is one file"
            ));
        }
        given.push(Arc::new(menu));
    }
    let catalog =
        gamecraft_project::menu::Catalog::of_packs(&[(BUNDLE_PACK, given.as_slice())]).linked();
    Ok((hud, catalog))
}

/// The marker's `catalogs`: absent, `null` or empty is none; else a list of `.json` files
/// beside the world file, each once, at most [`MAX_BUNDLE_CATALOGS`], `pack.json` among them.
/// Sorted.
fn catalogs_field(map: &Map<String, Value>, file: &str) -> Result<Vec<String>, String> {
    let items = match map.get("catalogs") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(value) => {
            return Err(format!(
                "{file}: `catalogs` is {value}; it is a list of files, or left out"
            ));
        }
    };
    if items.len() > MAX_BUNDLE_CATALOGS {
        return Err(format!(
            "{file}: `catalogs` lists {} files; a bundle names at most {MAX_BUNDLE_CATALOGS}",
            items.len()
        ));
    }
    let mut out = std::collections::BTreeSet::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("catalogs[{index}]");
        let Some(path) = item.as_str().filter(|path| path.ends_with(".json")) else {
            return Err(format!(
                "{file}: `{at}` is {item}; it is a .json file beside the world file, as \
                 \"ammo.json\""
            ));
        };
        plain_path(path, file, &at)?;
        if !out.insert(path.to_string()) {
            return Err(format!("{file}: `catalogs` lists {path:?} twice"));
        }
    }
    if !(out.is_empty() || out.contains("pack.json")) {
        return Err(format!(
            "{file}: `catalogs` does not list \"pack.json\", the manifest of the pack they are of"
        ));
    }
    Ok(out.into_iter().collect())
}

/// What the manifest and the catalogs beside a bundled game's world file give its page: what
/// `file.open` reads of the same folder for a native host.
#[derive(Clone, Debug, PartialEq)]
pub struct Catalogs {
    /// The catalogs of the pack.
    pub read: gamecraft_project::Bundled,
    /// Its controls (`controls.json`), nothing without the file.
    pub controls: gamecraft_engine::controls::Layer,
}

impl Catalogs {
    /// Reads `files`, the marker's paths with the text of each as it was fetched. An error
    /// names the file and what is wrong.
    pub fn read(files: Vec<(String, String)>) -> Result<Catalogs, String> {
        use gamecraft_engine::controls::{CONTROLS_FILE, Layer};
        let files: std::collections::BTreeMap<String, String> = files.into_iter().collect();
        let controls = match files.get(CONTROLS_FILE) {
            Some(text) => Layer::parse(text).map_err(|why| format!("{CONTROLS_FILE}: {why}"))?,
            None => Layer::new(),
        };
        let read =
            gamecraft_project::Bundled::read(BUNDLE_PACK, files).map_err(|why| why.to_string())?;
        Ok(Catalogs { read, controls })
    }

    /// Hands `world` what its components name by id, before its files are listed and it is
    /// played.
    pub fn give(&self, world: &mut gamecraft_world::World) {
        self.read.catalogs.give(&self.read.presets, world);
    }
}

/// The marker's `languages`: absent, `null` or empty is none; else a list of language tags,
/// each valid and canonical (`nl-BE`: the name of its file, `lang/nl-BE.json`), none twice,
/// at most [`MAX_BUNDLE_LANGS`]. The tags are given sorted.
fn languages_field(map: &Map<String, Value>, file: &str) -> Result<Vec<String>, String> {
    let Some(value) = map.get("languages") else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(list) = value.as_array() else {
        return Err(format!(
            "{file}: `languages` is {value}; it is a list of language tags, or left out"
        ));
    };
    if list.len() > MAX_BUNDLE_LANGS {
        return Err(format!(
            "{file}: `languages` lists {} tags; a bundle names at most {MAX_BUNDLE_LANGS}",
            list.len()
        ));
    }
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    for (index, item) in list.iter().enumerate() {
        let Some(tag) = item.as_str() else {
            return Err(format!(
                "{file}: `languages[{index}]` is {item}; it is a language tag, as \"nl-BE\""
            ));
        };
        if !locale::is_language_tag(tag) {
            return Err(format!(
                "{file}: `languages[{index}]` is {tag:?}; it is a language tag, as \"nl-BE\""
            ));
        }
        let canonical = locale::canonical_tag(tag);
        if canonical != tag {
            return Err(format!(
                "{file}: `languages[{index}]` is {tag:?}; it is not in the form its file is \
                 named by: write it {canonical:?}"
            ));
        }
        if out.iter().any(|seen| seen == tag) {
            return Err(format!(
                "{file}: `languages` lists {tag:?} twice; a language is one file"
            ));
        }
        out.push(tag.to_string());
    }
    out.sort();
    Ok(out)
}

/// The texts of the language files a bundle names beside its world file, for the session
/// (`gamecraft_engine::Session::set_locale_tables`, one layer over the engine's own):
/// `files` are the marker's tags with the text of each `lang/<tag>.json` as it was fetched.
/// Each is read as a pack's language file is ([`LangFile::parse`], an error naming the file and
/// what is wrong), and a file that says it is another language than the one it is named for
/// is refused, as is a tag given twice. The tables by tag.
pub fn language_tables(
    files: &[(String, String)],
) -> Result<std::collections::BTreeMap<String, Table>, String> {
    let mut out: std::collections::BTreeMap<String, Table> = std::collections::BTreeMap::new();
    for (tag, text) in files {
        let file = locale::language_file(tag);
        let parsed = LangFile::parse(text, &file).map_err(|e| e.to_string())?;
        if parsed.lang != *tag {
            return Err(format!(
                "{file} says it is the language `{}`; the bundle names it `{tag}`",
                parsed.lang
            ));
        }
        if out.contains_key(tag) {
            return Err(format!(
                "{file} is named twice in the bundle's languages; a language is one file"
            ));
        }
        out.insert(tag.clone(), parsed.messages);
    }
    Ok(out)
}

/// The marker's `fonts`: absent or `null` is `None`; else an object whose `body` is a font
/// file's path inside `assets/` (`fonts/<name>.ttf` or `.otf`) and whose `title` is one too,
/// or left out (the body's font is the titles').
fn fonts_field(map: &Map<String, Value>, file: &str) -> Result<Option<Fonts>, String> {
    let Some(value) = map.get("fonts") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(object) = value.as_object() else {
        return Err(format!(
            "{file}: `fonts` is {value}; it is an object with `body` and `title`, or left out"
        ));
    };
    let font = |key: &str, required: bool| -> Result<Option<String>, String> {
        match object.get(key) {
            None | Some(Value::Null) if !required => Ok(None),
            None | Some(Value::Null) => Err(format!(
                "{file}: `fonts` has no `body`; it names the font file of the body's words"
            )),
            Some(Value::String(path)) if gamecraft_project::is_font_path(path) => {
                Ok(Some(path.clone()))
            }
            Some(Value::String(path)) => Err(format!(
                "{file}: `fonts.{key}` {path:?} is not a font file of a pack: a .ttf or .otf \
                 under fonts/, like \"fonts/round.ttf\""
            )),
            Some(other) => Err(format!(
                "{file}: `fonts.{key}` is {other}; it is a path, or left out"
            )),
        }
    };
    let body = font("body", true)?;
    let title = font("title", false)?;
    for key in object.keys() {
        if !matches!(key.as_str(), "body" | "title") {
            return Err(format!(
                "{file}: `fonts` has an unknown key `{key}`; it holds body and title"
            ));
        }
    }
    // `required` makes it `Some`.
    Ok(body.map(|body| Fonts { body, title }))
}

/// The text of a key of the marker: absent or `null` is `None`; a string of at most its
/// cap, not blank when `required`.
fn text_field(
    map: &Map<String, Value>,
    file: &str,
    key: &str,
    required: bool,
) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) if !required => Ok(None),
        None | Some(Value::Null) => Err(format!("{file}: `{key}` is missing; a game has a name")),
        Some(Value::String(text)) => {
            let cap = if key == "name" {
                MAX_NAME_CHARS
            } else {
                MAX_PATH_CHARS
            };
            if text.chars().count() > cap {
                return Err(format!(
                    "{file}: `{key}` is longer than {cap} characters; a game's is shorter"
                ));
            }
            if required && text.trim().is_empty() {
                return Err(format!("{file}: `name` is blank; a game has a name"));
            }
            Ok(Some(text.clone()))
        }
        Some(other) => Err(format!(
            "{file}: `{key}` is {other}; it is text, or left out"
        )),
    }
}

/// Whether `path` is a plain relative path: no leading `/`, no `..`, no `.` part, no empty
/// part and no backslash.
fn plain_path(path: &str, file: &str, key: &str) -> Result<(), String> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.ends_with('/')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!(
            "{file}: `{key}` {path:?} is not a plain relative path inside the bundle; it is \
             given from the marker's folder, without a leading slash, `..`, `.` or an empty part"
        ));
    }
    Ok(())
}

/// The marker at `path`, read; `Ok(None)` when there is none. A marker that is there and
/// cannot be read or parsed is an error naming it: a bundle that is broken is told, never
/// skipped as if it were not a bundle.
#[cfg(not(target_arch = "wasm32"))]
pub fn read(path: &Path) -> Result<Option<Game>, String> {
    let shown = path.display().to_string();
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{shown}: the game bundle cannot be read: {e}")),
        Ok(meta) => {
            if !meta.is_file() {
                return Err(format!("{shown}: the game bundle is not a file"));
            }
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("{shown}: the game bundle cannot be read: {e}"))?;
            Game::parse(&text, &shown).map(Some)
        }
    }
}

/// How many folders up from the running program a marker is looked for: the program's own
/// folder (a zip or a folder export), and the two above it (an AppImage keeps the program in
/// `usr/bin` and the game at the root of its AppDir, two folders up).
#[cfg(not(target_arch = "wasm32"))]
const MARKER_SEARCH_DEPTH: usize = 3;

/// The game bundled beside the program: the marker in the folder of the running program, else
/// in a folder above it, up to the root of an AppImage's AppDir ([`MARKER_SEARCH_DEPTH`]).
/// `Ok(None)` when there is none; `Err` when a marker is there and is broken.
#[cfg(not(target_arch = "wasm32"))]
pub fn beside_program() -> Result<Option<(PathBuf, Game)>, String> {
    let Ok(exe) = std::env::current_exe() else {
        return Ok(None);
    };
    let Some(folder) = exe.parent() else {
        return Ok(None);
    };
    beside_folder(folder)
}

/// The marker nearest to `folder`: in it, else in the folders above it, up to
/// [`MARKER_SEARCH_DEPTH`] folders in all; the first one found wins, a broken one is an error.
#[cfg(not(target_arch = "wasm32"))]
pub fn beside_folder(folder: &Path) -> Result<Option<(PathBuf, Game)>, String> {
    for dir in folder.ancestors().take(MARKER_SEARCH_DEPTH) {
        let path = dir.join(MARKER);
        if let Some(game) = read(&path)? {
            return Ok(Some((path, game)));
        }
    }
    Ok(None)
}

/// Where the page is, as a URL: its folder, with a `/` at the end (`""` when the page is the
/// root); the marker and the world file of a web export are relative to it.
#[cfg(target_arch = "wasm32")]
pub fn page_folder() -> String {
    let path = web_sys::window()
        .and_then(|w| w.location().pathname().ok())
        .unwrap_or_default();
    match path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/"),
        None => String::new(),
    }
}

/// The marker of the game bundled in the page's folder, as the page's head names it: the
/// content of its `<meta name="gamecraft-game">`, a path relative to the page. `None` when the
/// page names none: the window's own page, which bundles no game. What the name is worth is
/// told by the fetch (`web::load_world`): a marker that is not there is a broken bundle.
#[cfg(target_arch = "wasm32")]
pub fn page_marker() -> Option<String> {
    web_sys::window()?
        .document()?
        .query_selector(&format!("meta[name=\"{PAGE_META}\"]"))
        .ok()??
        .get_attribute("content")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    /// A marker as xtask writes it: one key by line, the version first.
    const PROJECT: &str = "\
{
  \"gamecraft_game\": 1,
  \"name\": \"Skirmish\",
  \"project\": \"game/skirmish\",
  \"world\": \"village\",
  \"engine\": \"0.1.0\"
}
";
    const FILE: &str = "\
{
  \"gamecraft_game\": 1,
  \"name\": \"Skirmish\",
  \"file\": \"skirmish.gamecraft\",
  \"engine\": \"0.1.0\"
}
";

    #[test]
    fn a_project_bundle_and_a_file_bundle_are_read() {
        let game = Game::parse(PROJECT, "game.gamecraft.json").unwrap();
        assert_eq!(
            game,
            Game {
                name: "Skirmish".into(),
                project: Some("game/skirmish".into()),
                world: Some("village".into()),
                file: None,
                engine: Some("0.1.0".into()),
                fonts: None,
                sounds: None,
                languages: Vec::new(),
                hud: None,
                menus: Vec::new(),
                catalogs: Vec::new(),
                measured: None,
            }
        );
        let game = Game::parse(FILE, "game.gamecraft.json").unwrap();
        assert_eq!(game.file.as_deref(), Some("skirmish.gamecraft"));
        assert_eq!(game.project, None);
        assert_eq!(game.world, None);
        // Without the key the document is version 1, and `engine` and `world` may be left out.
        let game = Game::parse("{\"name\": \"Lantern\", \"project\": \"game\"}", "m").unwrap();
        assert_eq!(game.project.as_deref(), Some("game"));
        assert_eq!(game.world, None);
        assert_eq!(game.engine, None);
        // What was read is what is written again.
        let again = Game::parse(&game.to_value().to_string(), "m").unwrap();
        assert_eq!(again, game);
    }

    #[test]
    fn the_fonts_of_a_bundle_are_font_files_beside_its_world_file() {
        let both = Game::parse(
            "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": {\"body\": \
             \"fonts/round.ttf\", \"title\": \"fonts/round-bold.otf\"}}",
            "m",
        )
        .unwrap();
        assert_eq!(
            both.fonts(),
            Some((
                "fonts/round.ttf".to_string(),
                Some("fonts/round-bold.otf".to_string())
            ))
        );
        // What was read is what is written again.
        let again = Game::parse(&both.to_value().to_string(), "m").unwrap();
        assert_eq!(again, both);
        let one = Game::parse(
            "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": {\"body\": \
             \"fonts/round.ttf\"}}",
            "m",
        )
        .unwrap();
        assert_eq!(one.fonts(), Some(("fonts/round.ttf".to_string(), None)));
        assert!(!one.to_value().to_string().contains("title"));
        let none = Game::parse(
            "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": null}",
            "m",
        )
        .unwrap();
        assert_eq!(none.fonts(), None);
        let cases: [(&str, &str); 6] = [
            (
                "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": {\"title\": \
                 \"fonts/b.ttf\"}}",
                "has no `body`",
            ),
            (
                "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": {\"body\": \
                 \"models/crate.glb\"}}",
                "is not a font file of a pack",
            ),
            (
                "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": {\"body\": 3}}",
                "`fonts.body` is 3",
            ),
            (
                "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": {\"body\": \
                 \"fonts/round.ttf\", \"weight\": 2}}",
                "unknown key `weight`",
            ),
            (
                "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"fonts\": \"round\"}",
                "it is an object",
            ),
            (
                "{\"name\": \"A\", \"project\": \"g\", \"fonts\": {\"body\": \
                 \"fonts/round.ttf\"}}",
                "goes with a `file`",
            ),
        ];
        for (text, said) in cases {
            let e = Game::parse(text, "m").expect_err(text);
            assert!(e.starts_with("m"), "{text}: {e}");
            assert!(e.contains(said), "{text}: {e}");
        }
    }

    #[test]
    fn a_marker_names_the_sounds_beside_its_world_file_or_leaves_them_out() {
        let quiet = Game::parse(
            r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft"}"#,
            "game.gamecraft.json",
        )
        .unwrap();
        assert_eq!(quiet.sounds(), None);
        assert!(
            !quiet.to_value().as_object().unwrap().contains_key("sounds"),
            "left out, not null"
        );
        // The manifest an export wrote beside the file: named for the page, and written
        // back as it was read.
        let loud = Game::parse(
            r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "sounds": "pack.json"}"#,
            "game.gamecraft.json",
        )
        .unwrap();
        assert_eq!(loud.sounds(), Some("pack.json"));
        let written = loud.to_value();
        assert_eq!(written["sounds"], "pack.json");
        assert_eq!(
            Game::parse(&written.to_string(), "game.gamecraft.json").unwrap(),
            loud
        );
        for (bad, said) in [
            (
                r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "sounds": "s.txt"}"#,
                "it ends in .json",
            ),
            (
                r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "sounds": "/p.json"}"#,
                "not a plain relative path",
            ),
            (
                r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "sounds": 3}"#,
                "it is text, or left out",
            ),
            (
                r#"{"gamecraft_game": 1, "name": "G", "project": "game", "sounds": "p.json"}"#,
                "`sounds` goes with a `file`",
            ),
            (
                r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "voice": 1}"#,
                "fonts, sounds, languages, hud, menus, catalogs",
            ),
        ] {
            let e = Game::parse(bad, "game.gamecraft.json").unwrap_err();
            assert!(e.contains(said), "{bad}: {e}");
        }
    }

    #[test]
    fn a_marker_names_the_catalogs_beside_its_world_file_or_leaves_them_out() {
        let marker = |catalogs: Value| {
            serde_json::json!({"gamecraft_game": 1, "name": "G", "file": "w.gamecraft",
                "catalogs": catalogs})
            .to_string()
        };
        for none in [serde_json::json!([]), Value::Null] {
            let game = Game::parse(&marker(none), "m").unwrap();
            assert!(game.catalogs.is_empty());
            assert!(game.to_value().get("catalogs").is_none(), "left out");
        }
        let listed = serde_json::json!(["pack.json", "graphs/limp.json", "ammo.json"]);
        let game = Game::parse(&marker(listed), "m").unwrap();
        assert_eq!(
            game.catalogs,
            ["ammo.json", "graphs/limp.json", "pack.json"]
        );
        let again = Game::parse(&game.to_value().to_string(), "m").unwrap();
        assert_eq!(again, game);
        for (bad, said) in [
            (serde_json::json!("pack.json"), "it is a list of files"),
            (serde_json::json!(["pack.json", 3]), "`catalogs[1]` is 3"),
            (
                serde_json::json!(["pack.json", "a.txt"]),
                "it is a .json file",
            ),
            (
                serde_json::json!(["pack.json", "../a.json"]),
                "not a plain relative path",
            ),
            (serde_json::json!(["pack.json", "pack.json"]), "twice"),
            (
                serde_json::json!(["ammo.json"]),
                "does not list \"pack.json\"",
            ),
            (
                Value::from(vec!["a.json"; MAX_BUNDLE_CATALOGS + 1]),
                "names at most",
            ),
        ] {
            let e = Game::parse(&marker(bad.clone()), "m").unwrap_err();
            assert!(e.contains(said), "{bad}: {e}");
        }
        let project = r#"{"name": "G", "project": "g", "catalogs": ["pack.json"]}"#;
        let e = Game::parse(project, "m").unwrap_err();
        assert!(e.contains("`catalogs` goes with a `file`"), "{e}");
    }

    #[test]
    fn a_marker_names_the_measurements_beside_its_world_file() {
        let text = r#"{"name": "G", "file": "w.gamecraft", "measured": "measured.bin"}"#;
        let game = Game::parse(text, "m").unwrap();
        assert_eq!(game.measured.as_deref(), Some("measured.bin"));
        assert_eq!(Game::parse(&game.to_value().to_string(), "m"), Ok(game));
        for bad in [
            r#"{"name": "G", "file": "w.gamecraft", "measured": "../m.bin"}"#,
            r#"{"name": "G", "project": "g", "measured": "m.bin"}"#,
        ] {
            let e = Game::parse(bad, "m").unwrap_err();
            assert!(e.contains("`measured`"), "{e}");
        }
    }

    /// The page hands its game what the files beside the world file give, as `file.open` does
    /// for a native host; a file that cannot be read is an error naming it.
    #[test]
    fn the_catalogs_of_a_bundle_reach_the_game_of_its_page() {
        let text = |path: &str, value: Value| (path.to_string(), value.to_string());
        let files = vec![
            text(
                "pack.json",
                serde_json::json!({"gamecraft_pack": 1, "id": "export", "maps": [
                    {"name": "plan", "vector": "maps/plan.json",
                     "grid": {"origin_m": [0, 0], "square_m": 10, "figures": 4}}]}),
            ),
            text(
                "maps/plan.json",
                serde_json::json!({"extent_m": [[0, 0], [64, 64]], "features": [
                    {"kind": "point", "at": [3, 3], "image": "maps/mark.png", "size_px": 8}]}),
            ),
            text(
                "markings.json",
                serde_json::json!({"markings": [{"id": "bus-lane", "color": [0.9, 0.3, 0.1]}]}),
            ),
            text(
                "effects.json",
                serde_json::json!({"presets": [{"id": "embers", "preset": "smoke"}]}),
            ),
            text(
                "materials.json",
                serde_json::json!({"materials": {"canvas": {"resistance_mpa": 5}}}),
            ),
            text(
                "loading/default.json",
                serde_json::json!({"gamecraft_loading": 1, "id": "default",
                    "background": {"image": "ui/loading.png"},
                    "widgets": [{"kind": "text", "anchor": "center", "size": 0.05,
                        "bind": "loading.title"}]}),
            ),
            text(
                "controls.json",
                serde_json::json!({"gamecraft_controls": 1, "actions": [
                    {"name": "ring", "kind": "button", "label": "Ring", "group": "own",
                     "bindings": [{"input": "KeyB"}]}]}),
            ),
        ];
        let catalogs = Catalogs::read(files.clone()).unwrap();
        assert_eq!(catalogs.read.loading.problems, Vec::<String>::new());
        let images: Vec<String> = catalogs.read.images().into_iter().collect();
        assert_eq!(images, ["maps/mark.png", "ui/loading.png"]);
        let mut world = gamecraft_world::World::new("w", 1);
        catalogs.give(&mut world);
        assert!(world.marking_kind("bus-lane").is_some());
        let mut game = crate::game::Game::open(world, &crate::game::Start::default()).unwrap();
        game.set_bundle_catalogs(catalogs);
        assert!(game.host().maps().contains_key("plan"));
        assert!(game.host().controls().known("ring").is_some());
        assert_eq!(game.session().loading_images(), ["ui/loading.png"]);
        let document = game.session().document();
        assert!(document.marking_kind("bus-lane").is_some());
        assert!(document.effect_preset("embers").is_some());
        let mut broken = files;
        broken.push(("ammo.json".into(), "{".into()));
        let e = Catalogs::read(broken).unwrap_err();
        assert!(e.contains("ammo.json"), "{e}");
    }

    #[test]
    fn a_marker_names_the_languages_beside_its_world_file_or_leaves_them_out() {
        let quiet = Game::parse(
            r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft"}"#,
            "game.gamecraft.json",
        )
        .unwrap();
        assert!(quiet.languages.is_empty());
        assert!(
            !quiet
                .to_value()
                .as_object()
                .unwrap()
                .contains_key("languages"),
            "left out, not an empty list"
        );
        let none = Game::parse(
            r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "languages": null}"#,
            "m",
        )
        .unwrap();
        assert!(none.languages.is_empty());
        // The files an export wrote beside its own world file: named for the page, sorted,
        // and written back as they were read.
        let loud = Game::parse(
            r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "languages": ["nl-BE", "en"]}"#,
            "game.gamecraft.json",
        )
        .unwrap();
        assert_eq!(loud.languages, ["en", "nl-BE"]);
        let written = loud.to_value();
        assert_eq!(written["languages"], serde_json::json!(["en", "nl-BE"]));
        assert_eq!(
            Game::parse(&written.to_string(), "game.gamecraft.json").unwrap(),
            loud
        );
        let three = Game::parse(
            r#"{"name": "G", "file": "w.gamecraft", "languages": ["fr", "de", "en"]}"#,
            "m",
        )
        .unwrap();
        assert_eq!(three.languages, ["de", "en", "fr"], "sorted");
        for (bad, said) in [
            (
                r#"{"name": "G", "file": "w.gamecraft", "languages": "en"}"#,
                "it is a list of language tags",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "languages": [3]}"#,
                "`languages[0]` is 3",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "languages": ["dutch language"]}"#,
                "`languages[0]` is \"dutch language\"",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "languages": ["nl-be"]}"#,
                "write it \"nl-BE\"",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "languages": ["en", "en"]}"#,
                "lists \"en\" twice",
            ),
            (
                r#"{"name": "G", "project": "game", "languages": ["en"]}"#,
                "`languages` goes with a `file`",
            ),
        ] {
            let e = Game::parse(bad, "m").expect_err(bad);
            assert!(e.contains(said), "{bad}: {e}");
        }
        // More tags than a bundle names.
        let many = format!(
            "{{\"name\": \"G\", \"file\": \"w.gamecraft\", \"languages\": {}}}",
            serde_json::to_string(&vec!["en"; MAX_BUNDLE_LANGS + 1]).unwrap()
        );
        let e = Game::parse(&many, "m").expect_err(&many);
        assert!(e.contains("names at most 128"), "{e}");
    }

    #[test]
    fn the_language_files_of_a_bundle_are_read_into_tables_for_the_session() {
        let en = r#"{"gamecraft_lang": 1, "lang": "en", "messages": {"pack.word": "Word"}}"#;
        let nl = r#"{"gamecraft_lang": 1, "lang": "nl-BE", "messages": {"pack.word": "Woord", "hud.dead": "JE BENT DOOD"}}"#;
        let tables = language_tables(&[
            ("en".to_string(), en.to_string()),
            ("nl-BE".to_string(), nl.to_string()),
        ])
        .unwrap();
        assert_eq!(
            tables,
            [
                (
                    "en".to_string(),
                    [("pack.word".to_string(), "Word".to_string())].into()
                ),
                (
                    "nl-BE".to_string(),
                    [
                        ("hud.dead".to_string(), "JE BENT DOOD".to_string()),
                        ("pack.word".to_string(), "Woord".to_string())
                    ]
                    .into()
                )
            ]
            .into()
        );
        assert!(language_tables(&[]).unwrap().is_empty());
        // A file of another language than the one it is named for, a tag twice, a file that
        // is not a language file: each refused, naming the file.
        let e = language_tables(&[("fr".to_string(), en.to_string())]).unwrap_err();
        assert!(e.contains("lang/fr.json"), "{e}");
        assert!(e.contains("the language `en`"), "{e}");
        let e = language_tables(&[
            ("en".to_string(), en.to_string()),
            ("en".to_string(), en.to_string()),
        ])
        .unwrap_err();
        assert!(e.contains("named twice"), "{e}");
        let e = language_tables(&[("en".to_string(), "{".to_string())]).unwrap_err();
        assert!(e.contains("lang/en.json"), "{e}");
        assert!(e.contains("not valid JSON"), "{e}");
    }

    #[test]
    fn a_broken_bundle_is_an_error_that_names_the_file_and_the_key() {
        let cases: [(&str, &str, &str); 12] = [
            ("{", "m", "not valid JSON"),
            ("[1]", "m", "a JSON object"),
            ("{\"gamecraft_game\": 2}", "m", "is 2"),
            ("{}", "m", "`name` is missing"),
            ("{\"name\": \"  \"}", "m", "`name` is blank"),
            ("{\"name\": 3}", "m", "`name` is 3"),
            (
                "{\"name\": \"A\", \"project\": \"a\", \"file\": \"b.gamecraft\"}",
                "m",
                "both",
            ),
            ("{\"name\": \"A\"}", "m", "neither"),
            (
                "{\"name\": \"A\", \"project\": \"../out\"}",
                "m",
                "`project` \"../out\"",
            ),
            (
                "{\"name\": \"A\", \"file\": \"w.txt\"}",
                "m",
                "ends in .gamecraft",
            ),
            (
                "{\"name\": \"A\", \"file\": \"w.gamecraft\", \"world\": \"v\"}",
                "m",
                "goes with a project",
            ),
            (
                "{\"name\": \"A\", \"project\": \"g\", \"colour\": \"red\"}",
                "m",
                "unknown key `colour`",
            ),
        ];
        for (text, file, said) in cases {
            let e = Game::parse(text, file).expect_err(text);
            assert!(e.starts_with(file), "{text}: {e}");
            assert!(e.contains(said), "{text}: {e}");
        }
        let e = Game::parse("{\"name\": \"A\", \"project\": \"/abs\"}", "m").unwrap_err();
        assert!(e.contains("`project` \"/abs\""), "{e}");
        let e = Game::parse("{\"name\": \"A\", \"project\": \"a//b\"}", "m").unwrap_err();
        assert!(e.contains("`project` \"a//b\""), "{e}");
        let e = Game::parse(
            "{\"name\": \"A\", \"project\": \"g\", \"world\": \"bad world\"}",
            "m",
        )
        .unwrap_err();
        assert!(e.contains("`world` \"bad world\""), "{e}");
        let long = format!("{{\"name\": \"{}\"}}", "n".repeat(201));
        assert!(
            Game::parse(&long, "m")
                .unwrap_err()
                .contains("longer than 200")
        );
    }

    /// An AppImage keeps the program in `usr/bin` and the marker at the root of its AppDir:
    /// the window started by `AppRun` without arguments finds the game two folders up, and a
    /// marker beside the program still wins over one above it.
    #[test]
    fn the_marker_at_the_root_of_an_appimage_is_found_from_usr_bin() {
        let root = std::env::temp_dir().join(format!("gamecraft-appdir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("usr").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(beside_folder(&bin).unwrap(), None);
        std::fs::write(root.join(MARKER), PROJECT).unwrap();
        let (path, game) = beside_folder(&bin).unwrap().unwrap();
        assert_eq!(path, root.join(MARKER));
        assert_eq!(game.name, "Skirmish");
        std::fs::write(bin.join(MARKER), PROJECT.replace("Skirmish", "Beside")).unwrap();
        let (path, game) = beside_folder(&bin).unwrap().unwrap();
        assert_eq!(path, bin.join(MARKER));
        assert_eq!(game.name, "Beside");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_marker_is_read_from_disk_and_a_missing_one_is_none() {
        let dir = std::env::temp_dir().join(format!("gamecraft-bundled-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir.join(MARKER)).unwrap(), None);
        std::fs::write(dir.join(MARKER), PROJECT).unwrap();
        let game = read(&dir.join(MARKER)).unwrap().unwrap();
        assert_eq!(game.name, "Skirmish");
        std::fs::write(dir.join(MARKER), "{\"gamecraft_game\": 1}").unwrap();
        let e = read(&dir.join(MARKER)).unwrap_err();
        assert!(e.contains("game.gamecraft.json"), "{e}");
        assert!(e.contains("`name` is missing"), "{e}");
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let e = read(&dir.join("folder")).unwrap_err();
        assert!(e.contains("not a file"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn beside_the_program_the_folder_above_is_looked_at_too() {
        // The program of this test is the test binary: no bundle beside it, or in the folder
        // above it.
        assert_eq!(beside_program().unwrap(), None);
    }

    /// Files by name (a path or an id) with their text.
    type Files = Vec<(String, String)>;

    /// The files of Hearthward's interface, as an export writes them beside its world file.
    fn hearthward() -> (Files, Files) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hearthward/project");
        let read = |path: &str| std::fs::read_to_string(dir.join(path)).unwrap();
        (
            vec![(
                "hud/hearthward.json".to_string(),
                read("hud/hearthward.json"),
            )],
            ["lost", "start", "won"]
                .iter()
                .map(|id| (id.to_string(), read(&format!("menus/{id}.json"))))
                .collect(),
        )
    }

    #[test]
    fn a_marker_names_the_hud_and_the_menus_beside_its_world_file_or_leaves_them_out() {
        let plain = Game::parse(
            r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft", "hud": null, "menus": []}"#,
            "game.gamecraft.json",
        )
        .unwrap();
        assert_eq!((plain.hud.clone(), plain.menus.len()), (None, 0));
        let written = plain.to_value();
        assert!(written.get("hud").is_none() && written.get("menus").is_none());
        let own = Game::parse(
            r#"{"gamecraft_game": 1, "name": "G", "file": "w.gamecraft",
                "hud": {"profiles": ["hud/hearthward.json"], "default": "hearthward"},
                "menus": ["won", "lost", "start"]}"#,
            "game.gamecraft.json",
        )
        .unwrap();
        let hud = own.hud.clone().unwrap();
        assert_eq!(hud.profiles, ["hud/hearthward.json"]);
        assert_eq!(hud.default.as_deref(), Some("hearthward"));
        assert_eq!(own.menus, ["lost", "start", "won"], "sorted");
        let written = own.to_value();
        assert_eq!(
            written["hud"],
            serde_json::json!({"profiles": ["hud/hearthward.json"], "default": "hearthward"})
        );
        assert_eq!(
            Game::parse(&written.to_string(), "game.gamecraft.json").unwrap(),
            own
        );
        for (bad, said) in [
            (
                r#"{"name": "G", "file": "w.gamecraft", "hud": {"profiles": ["../x.json"]}}"#,
                "hud.profiles[0]",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "hud": 3}"#,
                "hud must be an object",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "menus": "won"}"#,
                "`menus` is \"won\"",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "menus": ["a/b"]}"#,
                "`menus[0]` is \"a/b\"",
            ),
            (
                r#"{"name": "G", "file": "w.gamecraft", "menus": ["won", "won"]}"#,
                "lists \"won\" twice",
            ),
            (
                r#"{"name": "G", "project": "game", "menus": ["won"]}"#,
                "go with a `file`",
            ),
        ] {
            let bad = bad.replacen('{', "{\"gamecraft_game\": 1, ", 1);
            let error = Game::parse(&bad, "game.gamecraft.json").unwrap_err();
            assert!(error.contains(said), "{bad}: {error}");
        }
        let many: Vec<String> = (0..=MAX_BUNDLE_MENUS)
            .map(|i| format!("\"m{i}\""))
            .collect();
        let error = Game::parse(
            &format!(
                "{{\"gamecraft_game\": 1, \"name\": \"G\", \"file\": \"w.gamecraft\", \"menus\": [{}]}}",
                many.join(",")
            ),
            "game.gamecraft.json",
        )
        .unwrap_err();
        assert!(error.contains("at most 128"), "{error}");
    }

    #[test]
    fn the_files_beside_a_bundle_s_world_file_are_its_hud_and_its_menus() {
        let (profiles, menus) = hearthward();
        let (hud, catalog) = interface(&profiles, Some("hearthward"), &menus).unwrap();
        assert_eq!(hud.default.as_deref(), Some("hearthward"));
        assert_eq!(hud.profiles.len(), 1);
        assert_eq!(hud.profiles[0].profile.id, "hearthward");
        assert_eq!(hud.profiles[0].pack.as_deref(), Some(BUNDLE_PACK));
        // The game's start menu stands in for the engine's, in its place; its end menus come
        // after the engine's own.
        for id in ["start", "won", "lost"] {
            assert_eq!(
                catalog.get(id).unwrap().pack.as_deref(),
                Some(BUNDLE_PACK),
                "{id}"
            );
        }
        assert_eq!(catalog.get("pause").unwrap().pack, None, "the engine's own");
        // Nothing named: the engine's own, as a new world's.
        let (hud, catalog) = interface(&[], None, &[]).unwrap();
        assert!(hud.profiles.is_empty() && hud.default.is_none());
        assert_eq!(catalog, gamecraft_project::menu::Catalog::engine());
        // What is wrong is said with the file: a default that is no profile, a file that is
        // not a profile, a file given twice.
        for (profiles, default, menus, said) in [
            (
                profiles.clone(),
                Some("other"),
                menus.clone(),
                "hud.default",
            ),
            (
                vec![("hud/x.json".to_string(), "{".to_string())],
                None,
                Vec::new(),
                "hud/x.json",
            ),
            (
                Vec::new(),
                None,
                vec![menus[0].clone(), menus[0].clone()],
                "named twice",
            ),
            (
                vec![
                    profiles[0].clone(),
                    ("hud/again.json".to_string(), profiles[0].1.clone()),
                ],
                None,
                Vec::new(),
                "already used",
            ),
        ] {
            let error = interface(&profiles, default, &menus).unwrap_err();
            assert!(error.contains(said), "{error}");
        }
        // A broken menu file never stops the page (2026-12-22): the engine's stays, and is said.
        let broken = [
            ("lost".to_string(), menus[2].1.clone()),
            ("start".to_string(), "{".to_string()),
        ];
        let (_, catalog) = interface(&[], None, &broken).unwrap();
        assert!(catalog.get("lost").is_none());
        assert_eq!(catalog.get("start").unwrap().pack, None);
        let said = catalog.problems.join("\n");
        assert!(
            said.contains("menus/lost.json") && said.contains("menus/start.json"),
            "{said}"
        );
    }
}
