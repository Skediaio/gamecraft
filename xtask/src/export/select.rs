//! The files an export copies: the packs a world is layered from, in the order they load,
//! and of each pack the files the engine reads for that world (`docs/design/projects.md`).
//!
//! [`packs`] walks a project's dependencies as `project.open` does (a dependency's `path`
//! relative to the pack that names it, else `packs/<id>` in the project; a dependency outside
//! the read root is refused, naming the manifest), [`files`] lists what is copied of a pack,
//! and [`common_ancestor`] says from which folder a bundle mirrors the packs so that every
//! relative path between them keeps resolving. [`wanted`] is the rule, apart from any file
//! system, so its tests need none.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// Most packs one project loads, itself and its dependencies together (as the engine).
pub const MAX_PACKS: usize = 64;
/// Largest `pack.json` read here, bytes: the engine's own cap is a safety net of the same
/// kind.
const MAX_MANIFEST_BYTES: u64 = 16 << 20;
/// Deepest folder walked under a pack: the engine lists 16 under `assets/` alone.
const MAX_DEPTH: usize = 32;

/// The folders of a world that are derived and rebuilt (the tile cache, the far levels):
/// never copied.
const CACHES: [[&str; 2]; 2] = [["terrain", "cache"], ["far-levels", "cache"]];

/// The files every pack may have besides its manifest, prefabs, worlds and assets: the
/// ammunition catalog, the kinds of road marking, the effect presets, the materials, the controls
/// and the layout of the inventory screen (`docs/design/projects.md`).
const PACK_FILES: [&str; 6] = [
    "ammo.json",
    "markings.json",
    "effects.json",
    "materials.json",
    "controls.json",
    "ui/inventory.json",
];

/// The folders of a pack that hold its JSON files by name: the language files
/// (`lang/<bcp47>.json`, `docs/design/locale.md`), the menus (`menus/<id>.json`,
/// `docs/design/ui.md`), the state machine graphs (`graphs/<id>.json`,
/// `docs/design/state-machines.md`) and the loading screens (`loading/<id>.json`,
/// `docs/design/hud.md`). Until 2026-12-05 an export left them home, so a bundled
/// game opened on the engine's start menu with the keys of its words for text (the Courier
/// example).
const PACK_DIRS: [&str; 4] = ["lang", "menus", "graphs", "loading"];

/// The folder a dependency is looked up in: `path` relative to the folder of the pack that
/// names it, else `packs/<id>` in the project; in both without `.` and `..`
/// ([`super::normalized`]): the folder of a pack is what `canonicalize` answered, which on
/// Windows is a verbatim path (`\\?\D:\...`), and the file system refuses `..` behind that
/// prefix where on Unix it resolves it.
fn dependency_dir(dir: &Path, project: &Path, dep_id: &str, path: Option<&str>) -> PathBuf {
    super::normalized(&match path {
        Some(path) => dir.join(path),
        None => project.join("packs").join(dep_id),
    })
}

/// One pack of a project: its id, its folder and its manifest.
#[derive(Debug, Clone)]
pub struct Pack {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Value,
}

/// The packs of the project in `project`, in load order (every dependency before the packs
/// that depend on it, the project last), each once. A dependency is looked up as
/// `project.open` does: at `path` relative to the pack that names it, else at `packs/<id>`
/// in the project; it must lie inside `read_root` (the folder that holds the project, as
/// the host reads it). An error names the file: the manifest that names a missing pack, the
/// pack that is not one, the dependency outside the read root.
pub fn packs(project: &Path, read_root: &Path) -> Result<Vec<Pack>, String> {
    let root = manifest(project)?;
    let mut order: Vec<Pack> = Vec::new();
    // Post-order over `depends`, the dependencies in the order each manifest lists them.
    fn visit(
        id_dir: (String, PathBuf, Value),
        project: &Path,
        read_root: &Path,
        seen: &mut BTreeSet<String>,
        order: &mut Vec<Pack>,
    ) -> Result<(), String> {
        let (id, dir, manifest) = id_dir;
        if !seen.insert(id.clone()) {
            return Ok(());
        }
        if order.len() >= MAX_PACKS {
            return Err(format!(
                "a project loads at most {MAX_PACKS} packs; `{}` is one too many",
                dir.join("pack.json").display()
            ));
        }
        let shown = format!("{}/pack.json", dir.display());
        let depends = match manifest.get("depends") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(list)) => list.clone(),
            Some(other) => {
                return Err(format!(
                    "`{shown}`: `depends` is {other}; it is a list of {{\"id\", \"path\"?}}"
                ));
            }
        };
        for (index, dep) in depends.iter().enumerate() {
            let Some(map) = dep.as_object() else {
                return Err(format!(
                    "`{shown}`: depends[{index}] is {dep}; it is an object {{\"id\", \"path\"?}}"
                ));
            };
            let Some(dep_id) = map.get("id").and_then(Value::as_str) else {
                return Err(format!(
                    "`{shown}`: depends[{index}] has no `id`; a dependency names the pack it \
                     needs"
                ));
            };
            if seen.contains(dep_id) {
                continue;
            }
            let path = match map.get("path") {
                None | Some(Value::Null) => None,
                Some(Value::String(path)) => Some(path.as_str()),
                Some(other) => {
                    return Err(format!(
                        "`{shown}`: depends[{index}].path is {other}; it is a folder relative to \
                         the pack, or left out for packs/{dep_id}"
                    ));
                }
            };
            let wanted = dependency_dir(&dir, project, dep_id, path);
            let real = std::fs::canonicalize(&wanted).map_err(|e| {
                format!(
                    "`{shown}`: depends[{index}] names the pack `{dep_id}` at `{}`, which is not \
                     there ({e}); give its folder in `path`, or put it in packs/{dep_id}",
                    wanted.display()
                )
            })?;
            if !real.starts_with(read_root) {
                return Err(format!(
                    "`{shown}`: depends[{index}] names the pack `{dep_id}` at `{}`, outside the \
                     folder that holds the project (`{}`); an export reads what project.open reads",
                    real.display(),
                    read_root.display()
                ));
            }
            if !real.join("pack.json").is_file() {
                return Err(format!(
                    "`{}/pack.json` is not there: the pack `{dep_id}` that `{shown}` depends on is \
                     not a pack",
                    real.display()
                ));
            }
            let dep_manifest = manifest_of(&real)?;
            let dep_dir_id = text_of(&dep_manifest, "id")
                .map(str::to_string)
                .unwrap_or_default();
            visit(
                (dep_dir_id, real, dep_manifest),
                project,
                read_root,
                seen,
                order,
            )?;
        }
        order.push(Pack { id, dir, manifest });
        Ok(())
    }
    let root_id = text_of(&root, "id")
        .ok_or_else(|| {
            format!(
                "`{}/pack.json` has no `id`; a pack is known by its id",
                project.display()
            )
        })?
        .to_string();
    let mut seen = BTreeSet::new();
    visit(
        (root_id, project.to_path_buf(), root),
        project,
        read_root,
        &mut seen,
        &mut order,
    )?;
    Ok(order)
}

/// A string field of a JSON value.
fn text_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// The manifest of the pack in `dir` (`pack.json`): a JSON object whose `gamecraft_pack`,
/// when written, is 1. The full rules are the engine's, which the export asks through
/// `gamecraft-cli` before it copies anything.
pub fn manifest(dir: &Path) -> Result<Value, String> {
    manifest_of(dir)
}

fn manifest_of(dir: &Path) -> Result<Value, String> {
    let path = dir.join("pack.json");
    let shown = path.display().to_string();
    let meta = std::fs::symlink_metadata(&path).map_err(|e| {
        format!(
            "`{shown}` cannot be read: {e}. A pack is a folder with a pack.json \
             ({{\"gamecraft_pack\": 1, \"id\": ..., \"name\": ...}})."
        )
    })?;
    if !meta.is_file() {
        return Err(format!("`{shown}` is not a file"));
    }
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "`{shown}` is {} MB; a pack.json is a small file",
            meta.len() / 1_000_000
        ));
    }
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("`{shown}` cannot be read: {e}"))?;
    let mut value: Value =
        serde_json::from_str(&text).map_err(|e| format!("`{shown}` is not valid JSON: {e}"))?;
    let Some(map) = value.as_object_mut() else {
        return Err(format!("`{shown}` is not an object; a pack.json is one"));
    };
    if let Some(version) = map.get("gamecraft_pack")
        && version != &Value::from(1)
    {
        return Err(format!(
            "`{shown}`: gamecraft_pack (the format version of the pack manifest) is {version}; \
             this engine reads version 1 only (GameCraft {}), so a newer engine wrote the file: \
             update GameCraft to read it",
            env!("CARGO_PKG_VERSION")
        ));
    }
    Ok(value)
}

/// The files the manifest of a pack names beside its worlds and assets: the HUD profiles
/// (`hud.profiles`) and the vector sheets of its maps (`maps[i].vector`, a path or an object
/// with a `path`), each a plain path relative to the pack. An error names the manifest.
pub fn named_files(manifest: &Value, shown: &str) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    let mut add = |path: &str, field: &str| -> Result<(), String> {
        let plain = "a plain path relative to the pack's folder, like hud/sparse.json";
        if path.is_empty()
            || path.starts_with('/')
            || path.contains('\\')
            || path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err(format!("`{shown}`: {field} is {path:?}; it is {plain}"));
        }
        out.insert(path.to_string());
        Ok(())
    };
    match manifest.get("hud").and_then(|hud| hud.get("profiles")) {
        None | Some(Value::Null) => {}
        Some(Value::Array(profiles)) => {
            for (index, profile) in profiles.iter().enumerate() {
                let Some(path) = profile.as_str() else {
                    return Err(format!(
                        "`{shown}`: hud.profiles[{index}] is {profile}; it is a path of a profile \
                         file of the pack"
                    ));
                };
                add(path, &format!("hud.profiles[{index}]"))?;
            }
        }
        Some(other) => {
            return Err(format!(
                "`{shown}`: hud.profiles is {other}; it is a list of paths of profile files"
            ));
        }
    }
    match manifest.get("maps") {
        None | Some(Value::Null) => {}
        Some(Value::Array(maps)) => {
            for (index, sheet) in maps.iter().enumerate() {
                match sheet.get("vector") {
                    None | Some(Value::Null) => {}
                    Some(Value::String(path)) => add(path, &format!("maps[{index}].vector"))?,
                    Some(Value::Object(map)) => match map.get("path") {
                        Some(Value::String(path)) => {
                            add(path, &format!("maps[{index}].vector.path"))?
                        }
                        _ => {
                            return Err(format!(
                                "`{shown}`: maps[{index}].vector has no `path`; a vector sheet is a \
                                 file of the pack"
                            ));
                        }
                    },
                    Some(other) => {
                        return Err(format!(
                            "`{shown}`: maps[{index}].vector is {other}; it is a path, or an object \
                             with a `path`, of a file of the pack"
                        ));
                    }
                }
            }
        }
        Some(other) => {
            return Err(format!(
                "`{shown}`: maps is {other}; it is a list of sheets"
            ));
        }
    }
    Ok(out)
}

/// Whether the file at `path` (relative to a pack, `/` between its parts) is copied for the
/// world `world` (`None`: the pack's worlds are not this world's, as for a dependency that
/// brings none of it... still its world folders are never copied then): the manifest, the
/// prefab files, the menus, languages, graphs and loading screens (`menus/<id>.json`, `lang/<tag>.json`,
/// `graphs/<id>.json`, found by their folders as `project.open` finds them), the files under
/// `assets/` (the licence records with them), the pack's own small files, the files its
/// manifest names, and the world's folder without its derived caches. Everything else stays
/// home: another world, notes and tools.
pub fn wanted(world: Option<&str>, named: &BTreeSet<String>, path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["pack.json"] => true,
        ["prefabs", file] => file.ends_with(".json"),
        ["assets", ..] => true,
        ["worlds", w, rest @ ..] if Some(*w) == world => {
            !CACHES.iter().any(|cache| rest.starts_with(cache))
        }
        _ if PACK_FILES.contains(&path) => true,
        [dir, file] if PACK_DIRS.contains(dir) => file.ends_with(".json"),
        _ => named.contains(path),
    }
}

/// The files of the pack in `dir` that are copied for `world` ([`wanted`]), by a walk of its
/// folder: sorted, `/` between parts, relative to the pack. A link is followed when it leads
/// inside the pack and is an error naming the file when it leads out of it; a folder deeper
/// than [`MAX_DEPTH`] is an error too, and so is a name that is not UTF-8 text.
pub fn files(dir: &Path, world: Option<&str>, manifest: &Value) -> Result<Vec<String>, String> {
    let shown = format!("{}/pack.json", dir.display());
    let named = named_files(manifest, &shown)?;
    let real_dir = std::fs::canonicalize(dir)
        .map_err(|e| format!("`{}` cannot be read: {e}", dir.display()))?;
    let mut out = BTreeSet::new();
    walk(dir, &real_dir, "", 0, &mut |relative| {
        if wanted(world, &named, relative) {
            out.insert(relative.to_string());
        }
    })?;
    Ok(out.into_iter().collect())
}

/// Visits every file under `dir` (whose real path is `real_dir`) with its path relative to
/// the pack, following links that stay inside the pack.
fn walk(
    dir: &Path,
    real_dir: &Path,
    relative: &str,
    depth: usize,
    visit: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("the folder `{}` cannot be read: {e}", dir.display()))?;
    let mut entries: Vec<_> = entries
        .map(|entry| {
            entry.map_err(|e| format!("the folder `{}` cannot be read: {e}", dir.display()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(format!(
                "`{}` has a name that is not UTF-8 text; an export copies files with plain names",
                path.display()
            ));
        };
        let relative = if relative.is_empty() {
            name.to_string()
        } else {
            format!("{relative}/{name}")
        };
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("`{}` cannot be read: {e}", path.display()))?;
        let real = if meta.file_type().is_symlink() {
            let real = std::fs::canonicalize(&path).map_err(|e| {
                format!(
                    "`{}` is a link that cannot be followed: {e}",
                    path.display()
                )
            })?;
            if !real.starts_with(real_dir) {
                return Err(format!(
                    "`{}` is a link that leads out of its pack `{}`; a pack's files lie inside \
                     its folder",
                    path.display(),
                    real_dir.display()
                ));
            }
            real
        } else {
            path.clone()
        };
        let meta = std::fs::symlink_metadata(&real)
            .map_err(|e| format!("`{}` cannot be read: {e}", path.display()))?;
        if meta.is_dir() {
            if depth + 1 > MAX_DEPTH {
                return Err(format!(
                    "`{}` lies more than {MAX_DEPTH} folders deep in its pack",
                    path.display()
                ));
            }
            walk(&real, real_dir, &relative, depth + 1, visit)?;
        } else if meta.is_file() {
            visit(&relative);
        }
    }
    Ok(())
}

/// The deepest folder that holds every one of `dirs` (all absolute): a bundle mirrors the
/// packs from it, so a relative path from one pack to another still resolves.
pub fn common_ancestor(dirs: &[PathBuf]) -> PathBuf {
    let mut ancestor: Option<PathBuf> = None;
    for dir in dirs {
        let mut kept = PathBuf::new();
        let mut mine = ancestor.as_deref().unwrap_or(dir).components();
        let mut theirs = dir.components();
        loop {
            match (mine.next(), theirs.next()) {
                (Some(a), Some(b)) if a == b => kept.push(a),
                _ => break,
            }
        }
        ancestor = Some(kept);
    }
    ancestor.unwrap_or_else(|| PathBuf::from("/"))
}

/// `dir` under `base`, `/` between its parts; `.` when they are the same folder. An error
/// names `dir` when it is not under `base`.
pub fn relative(base: &Path, dir: &Path) -> Result<String, String> {
    match dir.strip_prefix(base) {
        Ok(relative) if relative.as_os_str().is_empty() => Ok(".".to_string()),
        Ok(relative) => {
            let mut parts = Vec::new();
            for component in relative.components() {
                match component {
                    Component::Normal(name) => match name.to_str() {
                        Some(name) => parts.push(name.to_string()),
                        None => {
                            return Err(format!(
                                "`{}` has a name that is not UTF-8 text",
                                dir.display()
                            ));
                        }
                    },
                    _ => {
                        return Err(format!(
                            "`{}` is not under `{}`",
                            dir.display(),
                            base.display()
                        ));
                    }
                }
            }
            Ok(parts.join("/"))
        }
        Err(_) => Err(format!(
            "`{}` is not under `{}`",
            dir.display(),
            base.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A folder of its own under the temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("xtask-select-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    use std::fs;

    /// Writes a text file, with the folders it needs.
    fn put(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn manifest_text(id: &str, depends: Value, worlds: Value) -> String {
        json!({"gamecraft_pack": 1, "id": id, "name": id, "version": "0.1.0", "depends": depends, "worlds": worlds})
            .to_string()
    }

    /// A pack with a file in each folder an export copies or leaves out: `README.md` and
    /// `prefabs/` beside the world `village` (a layer and a terrain cache under it), another
    /// world's, a model with its licence and a profile; where it is.
    fn pack_of_files(temp: &Temp) -> PathBuf {
        let pack = temp.path().join("game");
        put(
            &pack,
            "pack.json",
            &manifest_text("game", json!([]), json!(["village"])),
        );
        put(&pack, "README.md", "notes");
        put(&pack, "prefabs/b.json", "{}");
        put(&pack, "prefabs/a.json", "{}");
        put(&pack, "worlds/village/world.json", "{}");
        put(&pack, "worlds/village/layers/z.json", "{}");
        put(&pack, "worlds/village/layers/a.json", "{}");
        put(&pack, "worlds/village/terrain/cache/tile_0_0.bin", "x");
        put(&pack, "worlds/other/world.json", "{}");
        put(&pack, "assets/models/crate.glb", "glb");
        put(&pack, "assets/models/crate.glb.license.json", "{}");
        put(&pack, "hud/sparse.json", "{}");
        pack
    }

    /// A mod names the game it changes beside it (`../skirmish/project`). The folder it is
    /// looked up in holds no `..` then: the pack's own folder is what `canonicalize` answered,
    /// which on Windows is a verbatim path (`\\?\D:\...`), and the file system refuses `..`
    /// behind that prefix where on Unix it resolves it.
    #[test]
    fn a_dependency_s_folder_is_looked_up_without_a_parent_component() {
        let pack = Path::new("/games/mods/night");
        let beside = dependency_dir(pack, pack, "skirmish", Some("../skirmish/project"));
        assert_eq!(beside, PathBuf::from("/games/mods/skirmish/project"));
        assert!(
            !beside
                .components()
                .any(|c| matches!(c, Component::ParentDir)),
            "{beside:?}"
        );
        let in_packs = dependency_dir(pack, pack, "nature", None);
        assert_eq!(in_packs, PathBuf::from("/games/mods/night/packs/nature"));
        let dot = dependency_dir(pack, pack, "skirmish", Some("././skirmish"));
        assert_eq!(dot, PathBuf::from("/games/mods/night/skirmish"));
        // Above the root a `..` is the root.
        let root = dependency_dir(Path::new("/"), Path::new("/"), "x", Some("../../x"));
        assert_eq!(root, PathBuf::from("/x"));
    }

    #[test]
    fn the_rule_keeps_what_the_world_uses_and_nothing_else() {
        let named: BTreeSet<String> = ["hud/sparse.json".into(), "maps/roads.json".into()]
            .into_iter()
            .collect();
        let world = Some("village");
        for path in [
            "pack.json",
            "ammo.json",
            "controls.json",
            "ui/inventory.json",
            "hud/sparse.json",
            "maps/roads.json",
            "prefabs/soldier.json",
            "menus/start.json",
            "menus/won.json",
            "lang/en.json",
            "lang/nl-BE.json",
            "assets/models/crate.glb",
            "assets/models/crate.glb.license.json",
            "assets/textures/ab12.png",
            "worlds/village/world.json",
            "worlds/village/layers/main.json",
            "worlds/village/layers/town/-6_-3.json",
            "worlds/village/terrain/edits.json",
            "worlds/village/terrain/heightmap/tile_0_0.bin",
            "worlds/village/bake.json",
            "worlds/village/terrain/other.json",
            "lang/en.json",
            "lang/nl-BE.json",
            "menus/start.json",
            "graphs/look.json",
            "ammo.json",
            "markings.json",
            "effects.json",
            "materials.json",
            "loading/default.json",
        ] {
            assert!(wanted(world, &named, path), "{path} is not copied");
        }
        for path in [
            "README.md",
            "tools/make.py",
            "evidence.json",
            ".gitignore",
            "hud/other.json",
            "prefabs/notes.txt",
            "prefabs/nested/soldier.json",
            "menus/notes.txt",
            "menus/nested/start.json",
            "lang/README.md",
            "worlds/city/world.json",
            "worlds/city/layers/main.json",
            "worlds/village/terrain/cache/tile_0_0.bin",
            "worlds/village/terrain/cache/.gitignore",
            "worlds/village/far-levels/cache/cell_0_0.bin",
            "worlds.txt",
            "lang/notes.txt",
            "lang/nested/en.json",
            "menus/notes.txt",
            "graphs/loop.txt",
        ] {
            assert!(!wanted(world, &named, path), "{path} is copied");
        }
        // Without a world of its own (a pack whose worlds are not the exported one) no world
        // folder is copied, the rest is.
        assert!(!wanted(None, &named, "worlds/village/world.json"));
        assert!(wanted(None, &named, "prefabs/soldier.json"));
    }

    #[test]
    fn the_files_of_a_pack_are_listed_sorted_and_so_are_the_files_its_manifest_names() {
        let temp = Temp::new("files");
        let pack = pack_of_files(&temp);
        let value = manifest(&pack).unwrap();
        // The exported world's files, the pack's own and its assets, each folder's own rules.
        assert_eq!(
            files(&pack, Some("village"), &value).unwrap(),
            [
                "assets/models/crate.glb",
                "assets/models/crate.glb.license.json",
                "pack.json",
                "prefabs/a.json",
                "prefabs/b.json",
                "worlds/village/layers/a.json",
                "worlds/village/layers/z.json",
                "worlds/village/world.json",
            ]
        );
        // The manifest names a profile the export does not know of otherwise.
        let mut with_hud = value.clone();
        with_hud["hud"] = json!({"profiles": ["hud/sparse.json", "hud/missing.json"]});
        let named = named_files(&with_hud, "pack.json").unwrap();
        assert_eq!(
            named.into_iter().collect::<Vec<_>>(),
            ["hud/missing.json", "hud/sparse.json"]
        );
        with_hud["hud"] = json!({"profiles": [3]});
        assert!(
            named_files(&with_hud, "pack.json")
                .unwrap_err()
                .contains("hud.profiles[0] is 3")
        );
        with_hud["hud"] = json!({"profiles": ["hud/sparse.json"]});
        with_hud["maps"] = json!([{"name": "m", "vector": {"path": "../out.json"}}]);
        assert!(
            named_files(&with_hud, "pack.json")
                .unwrap_err()
                .contains("maps[0].vector.path is \"../out.json\"")
        );
        with_hud["maps"] = json!([{"name": "m", "vector": "maps/roads.json"}]);
        assert!(
            named_files(&with_hud, "pack.json")
                .unwrap()
                .contains("maps/roads.json")
        );
    }

    // A symbolic link is made with no privilege on unix only: the link out of the pack, and the
    // one inside it, are made there.
    #[test]
    #[cfg(unix)]
    fn the_files_of_a_pack_are_listed_sorted_and_a_link_out_is_an_error() {
        let temp = Temp::new("links");
        let pack = pack_of_files(&temp);
        fs::create_dir_all(temp.path().join("outside")).unwrap();
        fs::write(temp.path().join("outside/secret.txt"), "no").unwrap();
        std::os::unix::fs::symlink(
            temp.path().join("outside/secret.txt"),
            pack.join("assets/leak.txt"),
        )
        .unwrap();
        let value = manifest(&pack).unwrap();
        let e = files(&pack, Some("village"), &value).unwrap_err();
        assert!(e.contains("assets/leak.txt"), "{e}");
        assert!(e.contains("leads out of its pack"), "{e}");
        fs::remove_file(pack.join("assets/leak.txt")).unwrap();
        // A link inside the pack is followed.
        std::os::unix::fs::symlink("models/crate.glb", pack.join("assets/crate-link.glb")).unwrap();
        let listed = files(&pack, Some("village"), &value).unwrap();
        assert_eq!(
            listed,
            [
                "assets/crate-link.glb",
                "assets/models/crate.glb",
                "assets/models/crate.glb.license.json",
                "pack.json",
                "prefabs/a.json",
                "prefabs/b.json",
                "worlds/village/layers/a.json",
                "worlds/village/layers/z.json",
                "worlds/village/world.json",
            ]
        );
    }

    #[test]
    fn the_packs_load_in_dependency_order_and_only_those_the_project_uses() {
        let temp = Temp::new("packs");
        let root = temp.path().join("game");
        put(
            &root,
            "pack.json",
            &manifest_text(
                "game",
                // `packs/<id>` without a path is looked up in the project's folder, so a pack
                // that is a dependency itself names its own by their path.
                json!([
                    {"id": "nature", "path": "packs/nature"},
                    {"id": "town", "path": "packs/town"}
                ]),
                json!(["village"]),
            ),
        );
        put(
            &root,
            "packs/nature/pack.json",
            &manifest_text("nature", json!([]), json!([])),
        );
        put(
            &root,
            "packs/town/pack.json",
            &manifest_text("town", json!([{"id": "nature"}]), json!(["village"])),
        );
        // A sibling nobody depends on, and one with another id in its manifest than its folder.
        put(
            &root,
            "packs/unused/pack.json",
            &manifest_text("unused", json!([]), json!([])),
        );
        let read_root = fs::canonicalize(temp.path()).unwrap();
        let listed = packs(&fs::canonicalize(&root).unwrap(), &read_root).unwrap();
        assert_eq!(
            listed.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["nature", "town", "game"],
            "dependencies first, in the order the manifest lists them, the project last"
        );
        // A dependency beside the project, as a mod has its game: inside the read root.
        put(
            &temp.path().join("mod"),
            "pack.json",
            &manifest_text("mod", json!([{"id": "game", "path": "../game"}]), json!([])),
        );
        let listed = packs(
            &fs::canonicalize(temp.path().join("mod")).unwrap(),
            &read_root,
        )
        .unwrap();
        assert_eq!(
            listed.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["nature", "town", "game", "mod"]
        );
        // The common ancestor of the four is the folder that holds them.
        let dirs: Vec<PathBuf> = listed.iter().map(|p| p.dir.clone()).collect();
        assert_eq!(common_ancestor(&dirs), read_root);
        assert_eq!(relative(&read_root, &listed[3].dir).unwrap(), "mod");
        assert_eq!(relative(&read_root, &listed[2].dir).unwrap(), "game");
        assert_eq!(relative(&read_root, &read_root).unwrap(), ".");
        let e = relative(&read_root, Path::new("/elsewhere")).unwrap_err();
        assert!(e.contains("`/elsewhere` is not under"), "{e}");
        let only_root = common_ancestor(&[read_root.join("game")]);
        assert_eq!(only_root, read_root.join("game"));
    }

    #[test]
    fn a_missing_pack_a_pack_outside_the_read_root_and_a_broken_manifest_are_errors() {
        let temp = Temp::new("packs-errors");
        let root = temp.path().join("game");
        put(
            &root,
            "pack.json",
            &manifest_text("game", json!([{"id": "nature"}]), json!(["village"])),
        );
        let read_root = fs::canonicalize(temp.path()).unwrap();
        let project = fs::canonicalize(&root).unwrap();
        let e = packs(&project, &read_root).unwrap_err();
        assert!(e.contains("game/pack.json"), "{e}");
        assert!(e.contains("packs/nature"), "{e}");
        // Not a pack: a folder without a pack.json.
        fs::create_dir_all(root.join("packs/nature")).unwrap();
        let e = packs(&project, &read_root).unwrap_err();
        assert!(e.contains("packs/nature/pack.json` is not there"), "{e}");
        // A dependency outside the folder that holds the project: the host refuses it, and so
        // does an export, naming the manifest that asks for it.
        put(
            &temp.path().join("outside"),
            "pack.json",
            &manifest_text("out", json!([]), json!([])),
        );
        put(
            &temp.path().join("inside/mod"),
            "pack.json",
            &manifest_text(
                "mod",
                json!([{"id": "out", "path": "../../outside"}]),
                json!([]),
            ),
        );
        let inside = fs::canonicalize(temp.path().join("inside")).unwrap();
        let e = packs(
            &fs::canonicalize(temp.path().join("inside/mod")).unwrap(),
            &inside,
        )
        .unwrap_err();
        assert!(e.contains("inside/mod/pack.json"), "{e}");
        assert!(
            e.contains("outside the folder that holds the project"),
            "{e}"
        );
        assert!(e.contains("outside"), "{e}");
        // A cycle inside the read root is walked once per pack, never endlessly.
        put(
            &root,
            "packs/nature/pack.json",
            &manifest_text(
                "nature",
                json!([{"id": "game", "path": "../.."}]),
                json!([]),
            ),
        );
        let listed = packs(&project, &read_root).unwrap();
        assert_eq!(
            listed.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["nature", "game"]
        );
        // Two packs that need each other.
        let loose = temp.path().join("loose");
        put(
            &loose,
            "pack.json",
            &manifest_text("loose", json!([{"id": "a", "path": "packs/a"}]), json!([])),
        );
        put(
            &loose,
            "packs/a/pack.json",
            &manifest_text("a", json!([{"id": "b", "path": "../b"}]), json!([])),
        );
        put(
            &loose,
            "packs/b/pack.json",
            &manifest_text("b", json!([{"id": "a"}]), json!([])),
        );
        let listed = packs(&fs::canonicalize(&loose).unwrap(), &read_root).unwrap();
        assert_eq!(
            listed.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["b", "a", "loose"]
        );
        // A dependency entry that is not an object, or without an id.
        put(
            &temp.path().join("bad"),
            "pack.json",
            &manifest_text("bad", json!(["x"]), json!([])),
        );
        let e = packs(
            &fs::canonicalize(temp.path().join("bad")).unwrap(),
            &read_root,
        )
        .unwrap_err();
        assert!(e.contains("depends[0] is \"x\""), "{e}");
        put(
            &temp.path().join("bad"),
            "pack.json",
            &manifest_text("bad", json!([{"path": "x"}]), json!([])),
        );
        let e = packs(
            &fs::canonicalize(temp.path().join("bad")).unwrap(),
            &read_root,
        )
        .unwrap_err();
        assert!(e.contains("depends[0] has no `id`"), "{e}");
        put(
            &temp.path().join("bad"),
            "pack.json",
            &manifest_text("bad", json!({"id": "x"}), json!([])),
        );
        let e = packs(
            &fs::canonicalize(temp.path().join("bad")).unwrap(),
            &read_root,
        )
        .unwrap_err();
        assert!(e.contains("`depends` is"), "{e}");
        // A manifest that is not an object, or of another version.
        put(&temp.path().join("bad"), "pack.json", "[1]");
        let e = packs(
            &fs::canonicalize(temp.path().join("bad")).unwrap(),
            &read_root,
        )
        .unwrap_err();
        assert!(e.contains("is not an object"), "{e}");
        put(
            &temp.path().join("bad"),
            "pack.json",
            "{\"id\": \"bad\", \"gamecraft_pack\": 2}",
        );
        let e = packs(
            &fs::canonicalize(temp.path().join("bad")).unwrap(),
            &read_root,
        )
        .unwrap_err();
        assert!(
            e.contains("gamecraft_pack (the format version of the pack manifest) is 2"),
            "{e}"
        );
        assert!(e.contains("update GameCraft to read it"), "{e}");
        put(&temp.path().join("bad"), "pack.json", "{");
        let e = packs(
            &fs::canonicalize(temp.path().join("bad")).unwrap(),
            &read_root,
        )
        .unwrap_err();
        assert!(e.contains("not valid JSON"), "{e}");
        put(
            &temp.path().join("bad"),
            "pack.json",
            "{\"gamecraft_pack\": 1}",
        );
        let e = packs(
            &fs::canonicalize(temp.path().join("bad")).unwrap(),
            &read_root,
        )
        .unwrap_err();
        assert!(e.contains("has no `id`"), "{e}");
        // The project is not a folder with a pack.json at all.
        let e = packs(&temp.path().join("nowhere"), &read_root).unwrap_err();
        assert!(e.contains("nowhere/pack.json` cannot be read"), "{e}");
        assert!(e.contains("A pack is a folder with a pack.json"), "{e}");
    }

    #[test]
    fn a_folder_too_deep_is_an_error_and_nothing_panics() {
        let temp = Temp::new("depth");
        let mut deep = temp.path().join("pack");
        put(
            &deep,
            "pack.json",
            &manifest_text("pack", json!([]), json!([])),
        );
        for _ in 0..40 {
            deep = deep.join("assets");
        }
        fs::create_dir_all(&deep).unwrap();
        let value = manifest(&temp.path().join("pack")).unwrap();
        let e = files(&temp.path().join("pack"), None, &value).unwrap_err();
        assert!(e.contains("lies more than 32 folders deep"), "{e}");
    }
}
