//! The games a release exports: `examples/exports.json`, one entry for every example of the
//! repository that is a game (a project folder, or a pack with a world). The release workflow
//! reads the list through `cargo xtask export --list` and the test of this module opens every
//! entry the way an export opens its project before anything is copied, so a broken example
//! fails CI before it fails a release (`docs/releasing.md`, *The games of a release*).
//!
//! [`parse`] is the list as data, apart from any file system; [`check`] is the export's own
//! check of a project ([`super::open`], the walk of its packs and of the files it copies).

use super::{Target, bundle, engine::Engine, open, packs_agree, project_dir, select};
use serde_json::{Map, Value};
use std::path::Path;

/// The list, relative to the workspace root, where `cargo xtask` runs.
pub const LIST: &str = "examples/exports.json";
/// The key that says the list's format, and the version read here.
const VERSION: (&str, u64) = ("gamecraft_exports", 1);
/// The folder every project of the list lies under, relative to the workspace root.
const EXAMPLES: &str = "examples";
/// The keys of an entry, and no other.
const KEYS: [&str; 4] = ["id", "project", "world", "targets"];

/// One game of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The example's id, its folder under `examples/`: the files of the release are named after
    /// it, `<id>-<tag>-<target>`.
    pub id: String,
    /// The project folder, relative to the workspace root.
    pub project: String,
    /// The world the game opens.
    pub world: String,
    /// The targets the release exports it for: `web` and `linux` always, `windows` when listed;
    /// in the order of [`Target`].
    pub targets: Vec<Target>,
}

impl Entry {
    /// Its line of `cargo xtask export --list`: the id, the project, the world and the targets
    /// (commas between), tabs between the four.
    pub fn line(&self) -> String {
        let targets = self
            .targets
            .iter()
            .map(|t| t.name())
            .collect::<Vec<_>>()
            .join(",");
        format!("{}\t{}\t{}\t{}", self.id, self.project, self.world, targets)
    }
}

/// The entries of the list in `text`, in the order it writes them. Refused, naming the place
/// in the file: a document that is not the list (no version key, or another version), no
/// entries, an entry that is not an object of exactly `id`, `project`, `world` and `targets`,
/// an id that is not a plain name or that is there twice, a project that is not a folder under
/// `examples/`, a world that is not a plain name, a target that is not one or is there twice,
/// and a list of targets without `web` or without `linux`.
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let bad = |what: &str| format!("`{LIST}` is not the list of a release's games: {what}");
    let mut value: Value =
        serde_json::from_str(text).map_err(|e| bad(&format!("it is not valid JSON ({e})")))?;
    let Some(map) = value.as_object_mut() else {
        return Err(bad("it is not an object"));
    };
    let version = map.get(VERSION.0).cloned().unwrap_or(Value::Null);
    if version != VERSION.1 {
        return Err(bad(&format!(
            "its `{}` is {version}; this xtask reads version {} (GameCraft {})",
            VERSION.0,
            VERSION.1,
            env!("CARGO_PKG_VERSION")
        )));
    }
    let Some(entries) = map.get_mut("exports").and_then(Value::as_array_mut) else {
        return Err(bad("it has no `exports` list"));
    };
    if entries.is_empty() {
        return Err(bad(
            "its `exports` is empty: a release exports at least one game",
        ));
    }
    let mut out: Vec<Entry> = Vec::new();
    for (index, entry) in entries.iter_mut().enumerate() {
        let at = format!("`{LIST}`, exports[{index}]");
        let Some(fields) = entry.as_object_mut() else {
            return Err(format!("{at} is not an object"));
        };
        for key in fields.keys() {
            if !KEYS.contains(&key.as_str()) {
                return Err(format!(
                    "{at} has `{key}`, which is not a key of an entry: {}",
                    KEYS.join(", ")
                ));
            }
        }
        let text = |fields: &mut Map<String, Value>, key: &str| -> Result<String, String> {
            match fields.remove(key) {
                Some(Value::String(text)) => Ok(text),
                Some(other) => Err(format!("{at} `{key}` is {other}; it is text")),
                None => Err(format!("{at} has no `{key}`")),
            }
        };
        let id = text(fields, "id")?;
        if !plain_name(&id, 64) {
            return Err(format!(
                "{at}: `id` is {id:?}; it is 1 to 64 ASCII letters, digits, `-` and `_`, as the \
files of the release are named after it"
            ));
        }
        if let Some(before) = out.iter().position(|e| e.id == id) {
            return Err(format!(
                "{at}: `id` is {id:?}, which exports[{before}] has already"
            ));
        }
        let project = text(fields, "project")?;
        if !project.starts_with(&format!("{EXAMPLES}/")) || !plain_path(&project) {
            return Err(format!(
                "{at}: `project` is {project:?}; it is a folder under {EXAMPLES}/, relative to the \
workspace root, as in `examples/skirmish/project`"
            ));
        }
        let world = text(fields, "world")?;
        if !plain_name(&world, 64) {
            return Err(format!(
                "{at}: `world` is {world:?}; it is 1 to 64 ASCII letters, digits, `-` and `_`, the id \
of one of the project's worlds"
            ));
        }
        let listed = match fields.get("targets") {
            None | Some(Value::Null) => {
                return Err(format!(
                    "{at} has no `targets`; it is a list of web, linux and windows"
                ));
            }
            Some(Value::Array(listed)) => listed,
            Some(other) => {
                return Err(format!(
                    "{at}: `targets` is {other}; it is a list of web, linux and windows"
                ));
            }
        };
        let mut targets: Vec<Target> = Vec::new();
        for target in listed {
            let Some(name) = target.as_str() else {
                return Err(format!(
                    "{at}: `targets` holds {target}; the targets are web, linux and windows"
                ));
            };
            let target = Target::parse(name).map_err(|_| {
                format!("{at}: `targets` holds `{name}`; the targets are web, linux and windows")
            })?;
            if targets.contains(&target) {
                return Err(format!("{at}: `targets` holds `{name}` twice"));
            }
            targets.push(target);
        }
        for needed in [Target::Web, Target::Linux] {
            if !targets.contains(&needed) {
                return Err(format!(
                    "{at}: `targets` has no `{}`; a release exports every game for web and linux",
                    needed.name()
                ));
            }
        }
        // In the order of the targets, whatever the order of the list.
        targets.sort_by_key(|t| t.order());
        out.push(Entry {
            id,
            project,
            world,
            targets,
        });
    }
    Ok(out)
}

/// The list at `path`: the workspace root's `examples/exports.json` for `cargo xtask export
/// --list`. The error names the file.
pub fn read(path: &Path) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
format!(
"`{}` cannot be read: {e}. It is the list of the games a release exports (docs/releasing.md, \
The games of a release).",
path.display()
)
})?;
    parse(&text)
}

/// Checks one game of the list as an export checks its project before anything is copied, the
/// error naming the game: the project folder is there under `root` (the workspace root; the
/// current folder for `--list`), its packs walk as the export copies them and so do the files
/// of each (`select`: the manifests, the dependencies, the links, the depth), the world is one
/// the project has, and, when `engine` is a `gamecraft-cli` of a build of this workspace, the
/// engine opens the project with the checks of `project.open`, gives that world, and exports
/// it for the Web with its assets ([`open`]: the export's own conversation). What the engine
/// writes goes in `scratch`, a folder of the game's own.
pub fn check(
    entry: &Entry,
    root: &Path,
    engine: Option<&Engine>,
    scratch: &Path,
) -> Result<(), String> {
    let shown = |e: String| format!("`{}` (`{}`): {e}", entry.id, entry.project);
    check_project(entry, root, engine, scratch).map_err(shown)
}

/// [`check`] without the game's name before the error.
fn check_project(
    entry: &Entry,
    root: &Path,
    engine: Option<&Engine>,
    scratch: &Path,
) -> Result<(), String> {
    let (project, read_root) = project_dir(&root.join(&entry.project).display().to_string())?;
    let packs = select::packs(&project, &read_root)?;
    if !packs.iter().any(|pack| {
        pack.dir
            .join("worlds")
            .join(&entry.world)
            .join("world.json")
            .is_file()
    }) {
        return Err(format!(
            "the world `{}` is not one of the project's: no pack of it has `worlds/{}/world.json` \
(gamecraft-cli project info DIR lists the worlds)",
            entry.world, entry.world
        ));
    }
    let Some(root_pack) = packs.last() else {
        return Err("the project has no packs".to_string());
    };
    bundle::Game::of(&root_pack.manifest, &project)?;
    for pack in &packs {
        select::files(&pack.dir, Some(&entry.world), &pack.manifest)?;
    }
    if let Some(engine) = engine {
        crate::appimage::create_dir_all(scratch)?;
        let source = open(
            engine,
            &project,
            &read_root,
            Some(&entry.world),
            scratch,
            entry.targets.contains(&Target::Web),
        )?;
        packs_agree(&project, &read_root, &source.opened)?;
        let world = super::engine::text_of(&source.opened, "project.open", "world")?;
        if world != entry.world {
            return Err(format!(
                "the engine opened the world `{world}`, not `{}`",
                entry.world
            ));
        }
    }
    Ok(())
}

/// [`check`] of every entry under `root`, each in a folder of its own under `scratch`: their
/// lines when every game opens, else the errors, one a line.
pub fn checked(
    entries: &[Entry],
    root: &Path,
    engine: Option<&Engine>,
    scratch: &Path,
) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    let mut failed = Vec::new();
    for entry in entries {
        let dir = scratch.join(&entry.id);
        let _ = std::fs::remove_dir_all(&dir);
        match check(entry, root, engine, &dir) {
            Ok(()) => {
                let targets = entry
                    .targets
                    .iter()
                    .map(|t| t.name())
                    .collect::<Vec<_>>()
                    .join(", ");
                eprintln!(
                    "export: list: `{}` opens, the world `{}`, for {targets}",
                    entry.id, entry.world
                );
                lines.push(entry.line());
            }
            Err(e) => failed.push(format!("- {e}")),
        }
    }
    if failed.is_empty() {
        Ok(lines)
    } else {
        Err(format!(
            "{} of the {} games of `{LIST}` do not open as an export needs:\n{}",
            failed.len(),
            entries.len(),
            failed.join("\n")
        ))
    }
}

/// `cargo xtask export --list`: every game of the list checked, one line each on stdout. The
/// games are opened with the `gamecraft-cli` of a build of this workspace that the target
/// directory holds ([`Engine::latest`]): with none at all they are checked without the
/// engine, and one older than this tree is refused, saying so (a build folder shared between
/// checkouts gives one).
pub fn main() -> Result<(), String> {
    let entries = read(Path::new(LIST))?;
    let target = crate::wasm_hash::target_dir(&crate::cargo())?;
    // The CLI an export builds, else the one the tests find.
    let engine = match Engine::latest(&target, Path::new(""))? {
        Some(engine) => Some(engine),
        None => {
            eprintln!(
                "export: list: no `gamecraft-cli` is built in `{}`; the games are checked without the \
engine. Build it (`cargo build -p gamecraft-cli`, or `--release` as an export does) to \
have them opened as an export does before it copies.",
                target.display()
            );
            None
        }
    };
    let scratch = std::env::temp_dir().join(format!("xtask-export-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let result = checked(&entries, Path::new(""), engine.as_ref(), &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let lines = result?;
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

/// Whether `text` is a plain name: 1 to `max` ASCII letters, digits, `-` and `_`.
fn plain_name(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Whether `path` is a plain relative path: no leading `/`, no `..`, no `.` part, no empty
/// part, no backslash.
fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    /// The workspace root: the folder of xtask's manifest.
    fn workspace() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    /// The list as text, with the entries `entries` (JSON objects, commas between).
    fn list(entries: &str) -> String {
        format!(r#"{{"gamecraft_exports": 1, "exports": [{entries}]}}"#)
    }

    const GAME: &str = r#"{"id": "game", "project": "examples/game/project", "world": "yard", "targets": ["web", "linux"]}"#;

    /// A folder of its own under the temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("xtask-export-list-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The `gamecraft-cli` of a build of this workspace in the target directory, when one is
    /// built there. The tests do not ask cargo for the target directory (`cargo test` holds
    /// cargo's locks while they run): it is `CARGO_TARGET_DIR`, else the workspace's `target/`.
    /// `Ok(None)` when no CLI this tree can use is built there, saying why: the engine's part of
    /// the check is skipped then, and the rest of the check runs all the same. `Err` when
    /// `GAMECRAFT_REQUIRE_CLI=1` says that a CLI missing or older than the tree is a failure.
    fn engine() -> Result<Option<Engine>, String> {
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| workspace().join("target"));
        engine_of(
            &target,
            &workspace(),
            requires_cli(std::env::var("GAMECRAFT_REQUIRE_CLI").ok().as_deref()),
        )
    }

    /// Whether the environment requires the CLI: `GAMECRAFT_REQUIRE_CLI=1`, as the gate sets it
    /// (`cargo xtask ci` builds the CLI first), the way `GAMECRAFT_REQUIRE_GPU=1` requires an
    /// adapter. Anything else, or nothing, skips.
    fn requires_cli(value: Option<&str>) -> bool {
        value == Some("1")
    }

    /// [`engine`] of the target directory `target` for the tree at `tree`, `required` as
    /// [`requires_cli`] says: the CLI of a build of it there ([`Engine::latest`]), else
    /// `Ok(None)` with the reason printed, or `Err` with it when required. That is with no CLI
    /// at all, and with one older than the tree (a build folder shared between checkouts holds
    /// the CLI of whichever tree built there last): a test never opens a game with a CLI that
    /// is not this tree's; it skips, or fails saying what to build first.
    fn engine_of(target: &Path, tree: &Path, required: bool) -> Result<Option<Engine>, String> {
        let refused = |what: String| {
            if required {
                Err(format!("GAMECRAFT_REQUIRE_CLI=1 but {what}"))
            } else {
                eprintln!("{what} The engine's part of the check is skipped.");
                Ok(None)
            }
        };
        match Engine::latest(target, tree) {
            Ok(Some(engine)) => {
                eprintln!(
                    "the engine's part of the check runs with `{}`",
                    engine.cli().display()
                );
                Ok(Some(engine))
            }
            Ok(None) => refused(format!(
                "no `gamecraft-cli` is built in `{}`. Build it first, with `cargo build -p \
                 gamecraft-cli`.",
                target.display()
            )),
            Err(missing) => refused(missing.to_string()),
        }
    }

    /// Writes a text file, with the folders it needs.
    fn put(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn manifest(id: &str, depends: &str, worlds: &str) -> String {
        format!(
            r#"{{"gamecraft_pack": 1, "id": "{id}", "name": "{id}", "version": "0.1.0", "depends": {depends}, "worlds": {worlds}}}"#
        )
    }

    #[test]
    fn a_made_up_game_is_refused_naming_it() {
        let entries = parse(&list(
            r#"{"id": "nowhere", "project": "examples/nowhere", "world": "yard", "targets": ["web", "linux"]}"#,
        ))
        .unwrap();
        let temp = Temp::new("made-up");
        let e = check(&entries[0], &workspace(), None, temp.path()).unwrap_err();
        assert!(e.starts_with("`nowhere` (`examples/nowhere`): "), "{e}");
        assert!(e.contains("is not a folder"), "{e}");
        assert!(
            e.contains("pack.json"),
            "the error says what a project is: {e}"
        );
        let e = checked(&entries, &workspace(), None, temp.path()).unwrap_err();
        assert!(
            e.contains("1 of the 1 games of `examples/exports.json` do not open"),
            "{e}"
        );
        assert!(e.contains("- `nowhere` (`examples/nowhere`)"), "{e}");
    }

    #[test]
    fn a_cli_that_is_not_built_or_older_than_the_tree_is_skipped_unless_required() {
        // A build folder shared between checkouts holds the CLI of whichever tree built there
        // last: with none at all, or with one older than this tree, the engine's part of a
        // check is skipped, the reason printed, and never failed on; a CLI of this tree is used.
        let temp = Temp::new("engine");
        let target = temp.path();
        let tree = workspace();
        assert!(
            engine_of(target, &tree, false).unwrap().is_none(),
            "no CLI is built there"
        );
        put(target, "debug/gamecraft-cli", "#!/bin/sh\nexit 1\n");
        std::fs::OpenOptions::new()
            .write(true)
            .open(target.join("debug/gamecraft-cli"))
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        assert!(
            engine_of(target, &tree, false).unwrap().is_none(),
            "a CLI older than the tree"
        );
        // `GAMECRAFT_REQUIRE_CLI=1` (the gate sets it, as it does `GAMECRAFT_REQUIRE_GPU`):
        // a failure that names the CLI, says why it was refused and what to build first.
        let e = engine_of(target, &tree, true).unwrap_err();
        assert!(e.starts_with("GAMECRAFT_REQUIRE_CLI=1 but `"), "{e}");
        assert!(
            e.contains(&target.join("debug/gamecraft-cli").display().to_string()),
            "{e}"
        );
        assert!(e.contains("before the newest file it is built from"), "{e}");
        assert!(e.contains("p gamecraft-cli"), "{e}");
        assert!(!e.contains("skipped"), "a failure, not a skip: {e}");
        let empty = Temp::new("no-engine");
        let e = engine_of(empty.path(), &tree, true).unwrap_err();
        assert!(
            e.starts_with("GAMECRAFT_REQUIRE_CLI=1 but no `gamecraft-cli` is built in")
                && e.contains(&empty.path().display().to_string())
                && e.contains("cargo build -p gamecraft-cli"),
            "{e}"
        );
        put(target, "debug/gamecraft-cli", "#!/bin/sh\nexit 1\n");
        assert!(
            engine_of(target, &tree, true).unwrap().is_some(),
            "a CLI of this tree is used, required or not"
        );
        // What the environment says: only `1` requires.
        assert!(requires_cli(Some("1")));
        for other in [None, Some(""), Some("0"), Some("true")] {
            assert!(!requires_cli(other), "{other:?}");
        }
    }

    #[test]
    fn the_list_of_the_repository_opens_every_game() {
        let entries = read(&workspace().join(LIST)).unwrap();
        assert!(
            entries.iter().all(|e| e.targets.len() >= 2),
            "every game is exported for web and linux"
        );
        let first = entries.first().unwrap();
        assert_eq!(first.id, "skirmish", "the first game of the list");
        assert!(
            first
                .line()
                .starts_with("skirmish\texamples/skirmish/project\tvillage\tweb,linux"),
            "{}",
            first.line()
        );
        let temp = Temp::new("repository");
        let engine = engine().unwrap_or_else(|e| panic!("{e}"));
        let lines = checked(&entries, &workspace(), engine.as_ref(), temp.path()).unwrap();
        assert_eq!(lines.len(), entries.len());
        for (entry, line) in entries.iter().zip(&lines) {
            assert_eq!(line, &entry.line());
            assert_eq!(line.split('\t').count(), 4, "{line}");
            // The files of every pack walk as an export copies them.
            let (project, read_root) =
                project_dir(&workspace().join(&entry.project).display().to_string()).unwrap();
            let packs = select::packs(&project, &read_root).unwrap();
            assert!(
                packs.iter().any(|pack| pack
                    .dir
                    .join("worlds")
                    .join(&entry.world)
                    .join("world.json")
                    .is_file()),
                "{}: the world `{}` is one of its packs'",
                entry.id,
                entry.world
            );
        }
        // A made-up entry among the real ones fails the whole list, naming it and the others not.
        let text = std::fs::read_to_string(workspace().join(LIST)).unwrap();
        let with = text.replace(
            "\n  ]",
            "\n    ,{\"id\": \"nowhere\", \"project\": \"examples/nowhere\", \"world\": \"yard\", \"targets\": [\"web\", \"linux\"]}\n  ]",
        );
        assert_ne!(with, text, "the list ends its entries with `\\n  ]`");
        let entries = parse(&with).unwrap();
        let e = checked(&entries, &workspace(), engine.as_ref(), temp.path()).unwrap_err();
        assert!(
            e.contains(&format!(
                "1 of the {} games of `examples/exports.json` do not open",
                entries.len()
            )),
            "{e}"
        );
        assert!(e.contains("`nowhere` (`examples/nowhere`)"), "{e}");
        assert!(e.matches("\n- ").count() + 1 == 2, "one error a line: {e}");
    }

    #[test]
    fn every_example_that_is_a_game_is_listed_and_no_other_folder_is() {
        // A game is an example folder that is a pack or holds a project (`project/pack.json`)
        // with a world; a folder of assets, or one with a single world file, is not: an export
        // opens a project folder (docs/releasing.md, The games of a release).
        let listed: BTreeSet<String> = read(&workspace().join(LIST))
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect();
        let mut games = BTreeSet::new();
        for entry in std::fs::read_dir(workspace().join(EXAMPLES)).unwrap() {
            let dir = entry.unwrap().path();
            let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let pack = if dir.join("pack.json").is_file() {
                dir.clone()
            } else if dir.join("project/pack.json").is_file() {
                dir.join("project")
            } else {
                continue;
            };
            let has_world = std::fs::read_dir(pack.join("worlds"))
                .map(|worlds| {
                    worlds
                        .filter_map(Result::ok)
                        .any(|world| world.path().join("world.json").is_file())
                })
                .unwrap_or(false);
            if has_world {
                games.insert(name.to_string());
            }
        }
        assert_eq!(
            listed, games,
            "every example that is a game is in `{LIST}`, and nothing else is"
        );
        for entry in read(&workspace().join(LIST)).unwrap() {
            let folder = entry
                .project
                .trim_start_matches(&format!("{EXAMPLES}/"))
                .split('/')
                .next()
                .unwrap();
            assert_eq!(
                folder,
                entry.id,
                "the id is the example's folder: {}",
                entry.line()
            );
        }
    }

    #[test]
    fn a_list_that_is_not_the_list_is_refused_naming_the_place() {
        let bad = |text: &str| parse(text).unwrap_err();
        assert!(bad("{").contains("is not valid JSON"), "{}", bad("{"));
        assert!(bad("[]").contains("it is not an object"));
        assert!(bad(r#"{"exports": []}"#).contains("its `gamecraft_exports` is null"));
        assert!(
            bad(r#"{"gamecraft_exports": 2, "exports": []}"#)
                .contains("is 2; this xtask reads version 1")
        );
        assert!(bad(r#"{"gamecraft_exports": 1}"#).contains("it has no `exports` list"));
        assert!(bad(&list("")).contains("its `exports` is empty"));
        assert!(bad(&list("3")).contains("exports[0] is not an object"));
        assert!(
            bad(&list(
                r#"{"id": "g", "project": "examples/g", "world": "w"}"#
            ))
            .contains("exports[0] has no `targets`")
        );
        assert!(
            bad(&list(
                r#"{"id": "g", "project": "examples/g", "world": "w", "targets": ["web", "linux"], "tag": "v1"}"#
            ))
            .contains("exports[0] has `tag`, which is not a key of an entry: id, project, world, targets")
        );
        assert!(
            bad(&list(&GAME.replace(r#""targets""#, r#""target""#)))
                .contains("exports[0] has `target`, which is not a key of an entry")
        );
        assert!(
            bad(&list(&GAME.replace(r#""id": "game""#, r#""id": 3"#)))
                .contains("exports[0] `id` is 3; it is text")
        );
        assert!(
            bad(&list(&GAME.replace(r#""id": "game""#, r#""id": "a b""#)))
                .contains("`id` is \"a b\"")
        );
        assert!(
            bad(&list(&GAME.replace(
                r#""id": "game""#,
                &format!(r#""id": "{}""#, "g".repeat(65))
            )))
            .contains(&format!("`id` is {:?}", "g".repeat(65)))
        );
        assert!(
            bad(&list(&format!(
                "{GAME},{}",
                GAME.replace("examples/game", "examples/other")
            )))
            .contains("exports[1]: `id` is \"game\", which exports[0] has already")
        );
        for project in [
            "game",
            "/examples/game",
            "../examples/game",
            "examples//game",
            "examples/./game",
            "examples/game/../game",
        ] {
            let text = list(&GAME.replace("examples/game/project", project));
            assert!(
                bad(&text).contains(&format!(
                    "`project` is {project:?}; it is a folder under examples/"
                )),
                "{project}: {}",
                bad(&text)
            );
        }
        // A backslash in the path: escaped in the JSON, refused as a path all the same.
        let text = list(&GAME.replace("examples/game/project", r#"examples\\game"#));
        let e = bad(&text);
        assert!(
            e.contains("`project` is \"examples")
                && e.contains("game\"; it is a folder under examples/"),
            "{e}"
        );
        assert!(
            bad(&list(
                &GAME.replace(r#""world": "yard""#, r#""world": "the yard""#)
            ))
            .contains("`world` is \"the yard\"")
        );
        assert!(
            bad(&list(&GAME.replace(
                r#""targets": ["web", "linux"]"#,
                r#""targets": "web""#
            )))
            .contains("`targets` is \"web\"; it is a list of web, linux and windows")
        );
        assert!(
            bad(&list(&GAME.replace(
                r#""targets": ["web", "linux"]"#,
                r#""targets": [3]"#
            )))
            .contains("`targets` holds 3;")
        );
        assert!(
            bad(&list(&GAME.replace(
                r#""targets": ["web", "linux"]"#,
                r#""targets": ["web", "mac"]"#
            )))
            .contains("`targets` holds `mac`; the targets are web, linux and windows")
        );
        assert!(
            bad(&list(&GAME.replace(
                r#""targets": ["web", "linux"]"#,
                r#""targets": ["web", "web"]"#
            )))
            .contains("`targets` holds `web` twice")
        );
        for without in ["web", "linux"] {
            let kept = if without == "web" { "linux" } else { "web" };
            let text = list(&GAME.replace(
                r#""targets": ["web", "linux"]"#,
                &format!(r#""targets": ["{kept}"]"#),
            ));
            assert!(
                bad(&text).contains(&format!("`targets` has no `{without}`")),
                "{text}"
            );
        }
        // Windows is the target that may be left out; the targets come out in the order of the
        // targets, whatever the list's.
        let entries = parse(&list(&GAME.replace(
            r#""targets": ["web", "linux"]"#,
            r#""targets": ["windows", "linux", "web"]"#,
        )))
        .unwrap();
        assert_eq!(
            entries[0].targets,
            [Target::Web, Target::Linux, Target::Windows]
        );
        assert_eq!(
            entries[0].line(),
            "game\texamples/game/project\tyard\tweb,linux,windows"
        );
        assert_eq!(
            parse(&list(GAME)).unwrap()[0].line(),
            "game\texamples/game/project\tyard\tweb,linux"
        );
        let missing = read(&Temp::new("missing").path().join(LIST)).unwrap_err();
        assert!(missing.contains("cannot be read"), "{missing}");
        assert!(
            missing.contains("It is the list of the games a release exports"),
            "{missing}"
        );
    }

    #[test]
    fn a_game_whose_pack_is_broken_or_whose_world_is_not_there_is_refused() {
        let temp = Temp::new("broken");
        let root = temp.path();
        let entries = parse(&list(GAME)).unwrap();
        put(
            root,
            "examples/game/project/pack.json",
            &manifest(
                "game",
                r#"[{"id": "nature", "path": "../nature"}]"#,
                r#"["yard"]"#,
            ),
        );
        put(
            root,
            "examples/game/nature/pack.json",
            &manifest("nature", "[]", "[]"),
        );
        put(root, "examples/game/project/worlds/yard/world.json", "{}");
        put(
            root,
            "examples/game/project/worlds/yard/layers/main.json",
            "{}",
        );
        put(root, "examples/game/project/assets/models/crate.glb", "glb");
        put(root, "examples/game/nature/README.md", "not copied");
        check(&entries[0], root, None, &root.join("scratch")).unwrap();
        // A world the project has not.
        let other = parse(&list(
            &GAME.replace(r#""world": "yard""#, r#""world": "town""#),
        ))
        .unwrap();
        let e = check(&other[0], root, None, &root.join("scratch")).unwrap_err();
        assert!(e.contains("`game` (`examples/game/project`): "), "{e}");
        assert!(
            e.contains("the world `town` is not one of the project's"),
            "{e}"
        );
        assert!(e.contains("worlds/town/world.json"), "{e}");
        // A broken manifest, a dependency that is not there, a link out of a pack: the errors
        // of the export's own walk.
        put(root, "examples/game/project/pack.json", "{");
        let e = check(&entries[0], root, None, &root.join("scratch")).unwrap_err();
        assert!(e.contains("is not valid JSON"), "{e}");
        put(
            root,
            "examples/game/project/pack.json",
            &manifest(
                "game",
                r#"[{"id": "nature", "path": "../nowhere"}]"#,
                r#"["yard"]"#,
            ),
        );
        let e = check(&entries[0], root, None, &root.join("scratch")).unwrap_err();
        assert!(e.contains("depends[0] names the pack `nature`"), "{e}");
        put(
            root,
            "examples/game/project/pack.json",
            &manifest(
                "game",
                r#"[{"id": "nature", "path": "../nature"}]"#,
                r#"["yard"]"#,
            ),
        );
        // A link out of a pack: a symbolic link is made with no privilege on unix only.
        #[cfg(unix)]
        {
            put(root, "outside/secret.txt", "no");
            std::os::unix::fs::symlink(
                root.join("outside/secret.txt"),
                root.join("examples/game/project/assets/leak.txt"),
            )
            .unwrap();
            let e = check(&entries[0], root, None, &root.join("scratch")).unwrap_err();
            assert!(e.contains("assets/leak.txt"), "{e}");
            assert!(e.contains("leads out of its pack"), "{e}");
        }
    }
}
