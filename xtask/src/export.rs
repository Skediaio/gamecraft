//! `cargo xtask export --project <dir> --world <id> --target <web|linux|windows> --out <dir>`:
//! a game made with GameCraft as something a player opens (`docs/releasing.md`, *Exporting a
//! game*).
//!
//! Every export is the same bundle of files ([`bundle::Tree`]): a marker that names the game
//! (`game.gamecraft.json`, which the window reads when it starts without a world), the credits
//! of its assets, and the game itself: natively the project's packs in load order, each
//! folder where it was relative to the others, with only the files the world uses (their
//! `lang/` with them); for the Web the world as one file with its assets, its ground, its
//! sounds and its languages (`lang/<tag>.json`, named in the marker), which the page in a
//! browser opens. The engine is asked through `gamecraft-cli` ([`engine`]) before anything is copied
//! (`project.open`, the checks of a project open, `asset.credits`, `project.export`) and
//! after the bundle is written (opened again, and its world compared with the project's).
//! Then the target wraps the tree: a static folder (or, with `--zip`, one zip of it), an
//! AppImage (`appimage`) or a zip ([`zip`]), each from the same sorted files with fixed times,
//! so the same project gives the same bytes. `--list` checks the games a release exports
//! ([`list`]) with the same conversation an export opens a project with.

mod bundle;
mod engine;
mod list;
mod select;
mod web;
pub(crate) mod zip;

use crate::appimage::Desktop;
use bundle::Tree;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The usage, as the error of a missing or unknown argument prints it.
const USAGE: &str = "\
usage: cargo xtask export --project <dir> --world <id> --target <web|linux|windows> --out <dir>
                  [--no-build] [--zip]
       cargo xtask export --list
  --project <dir>   the game's project folder (a pack.json): its dependencies are read where
                    project.open reads them, beside it and in its packs/
  --world <id>      the world the game opens; left out: the project's first
  --target <t>      web: a static folder; linux: an AppImage; windows: a zip with gamecraft.exe
  --out <dir>       a new or empty folder that receives the export (web: the folder itself);
                    with --zip, the new .zip file that receives the folder
  --no-build        use the binaries that are built; by default the release binaries the
                    target needs are built first (`cargo build --locked --release`)
  --zip             with --target web: one .zip file instead of the folder, holding it in a
                    folder named as the zip (`--out` is the file); the same files, sorted,
                    with fixed times
  --list            the games a release exports (examples/exports.json), each checked as an
                    export checks a project before it copies anything; prints them, one line
                    each: the id, the project, the world and the targets, tabs between; given
                    alone, it exports nothing

Needs the wasm target and the wasm-bindgen CLI 0.2.130 for web, and for linux what
`cargo xtask appimage` needs (docs/development.md, The AppImage); for windows, on Windows,
the host target x86_64-pc-windows-msvc and the build tools of Visual Studio, and elsewhere the
target x86_64-pc-windows-gnu and a linker for it (mingw-w64).";

/// The Rust targets the Windows export builds the window for: on Windows the toolchain of the
/// machine, `x86_64-pc-windows-msvc` (the linker of Visual Studio's build tools, and what the
/// release workflow's `build-windows` job runs with), and elsewhere a cross-build with
/// mingw-w64, `x86_64-pc-windows-gnu`. Both give the same zip.
const WINDOWS_TARGETS: [&str; 2] = ["x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc"];

/// The Rust target of the Windows export: on Windows (`on_windows`) the host's toolchain,
/// elsewhere the cross-build with mingw-w64 ([`WINDOWS_TARGETS`]).
fn windows_target(on_windows: bool) -> &'static str {
    if on_windows {
        WINDOWS_TARGETS[1]
    } else {
        WINDOWS_TARGETS[0]
    }
}

/// What a machine needs for the window to be built for `triple`; the error of the build says
/// it when they are missing.
fn windows_needs(triple: &str) -> &'static str {
    if triple == WINDOWS_TARGETS[1] {
        "on Windows it needs the build tools of Visual Studio (the linker) and the Windows SDK \
         (rc.exe, which a dependency's build script runs); the release workflow has them \
         (build-windows, on a Windows runner)."
    } else {
        "install the target (`rustup target add x86_64-pc-windows-gnu`) and its linker \
         (`sudo apt install gcc-mingw-w64-x86-64` on Debian and Ubuntu, `sudo dnf install \
         mingw64-gcc` on Fedora)."
    }
}

/// The cargo command that builds the window for the Windows target `triple`, in release: the
/// program the zip holds. The host's toolchain on Windows needs no `--target`; a cross-build
/// names it.
fn windows_build(triple: &'static str) -> Vec<&'static str> {
    let mut args = vec!["build", "--locked", "--release"];
    if triple != WINDOWS_TARGETS[1] {
        args.extend(["--target", triple]);
    }
    args.extend(["-p", "gamecraft"]);
    args
}

/// Where the release build of the window for the Windows export is: on Windows the host's
/// own build, beside the CLI (`<target>/release/gamecraft.exe`, built for
/// `x86_64-pc-windows-msvc`), elsewhere the cross-build's (`<target>/<triple>/release/`),
/// where [`windows_build`] puts it.
fn windows_exe(target: &Path, on_windows: bool) -> PathBuf {
    let release = if on_windows {
        target.join("release")
    } else {
        target.join(windows_target(false)).join("release")
    };
    release.join(engine::program("gamecraft", true))
}

/// The targets of an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Web,
    Linux,
    Windows,
}

impl Target {
    /// The name of the target, as the command line and the list of a release's games write it.
    pub fn name(self) -> &'static str {
        match self {
            Target::Web => "web",
            Target::Linux => "linux",
            Target::Windows => "windows",
        }
    }

    /// The place of the target in the order of the targets, the one `--target` prints them in.
    fn order(self) -> u8 {
        match self {
            Target::Web => 0,
            Target::Linux => 1,
            Target::Windows => 2,
        }
    }

    fn parse(text: &str) -> Result<Target, String> {
        match text {
            "web" => Ok(Target::Web),
            "linux" => Ok(Target::Linux),
            "windows" => Ok(Target::Windows),
            other => Err(format!(
                "{USAGE}\n`--target {other}` is not a target; the targets are web, linux and \
                 windows"
            )),
        }
    }
}

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The project folder, as given.
    pub project: String,
    /// The world to open; `None` is the project's first.
    pub world: Option<String>,
    pub target: Target,
    /// The folder that receives the export, as given; with `zip`, the `.zip` file.
    pub out: String,
    /// Whether the binaries are built first.
    pub build: bool,
    /// Whether a web export is written as one zip of its folder.
    pub zip: bool,
}

/// The command line of `export`.
pub fn main<I: IntoIterator<Item = String>>(args: I) -> Result<(), String> {
    let mut project = None;
    let mut world = None;
    let mut target = None;
    let mut out = None;
    let mut build = true;
    let mut zip = false;
    let mut listed = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--project" => project = Some(argument(&mut args, "--project")?),
            "--world" => world = Some(argument(&mut args, "--world")?),
            "--target" => target = Some(argument(&mut args, "--target")?),
            "--out" => out = Some(argument(&mut args, "--out")?),
            "--no-build" => build = false,
            "--zip" => zip = true,
            "--list" => listed = true,
            other if other.starts_with('-') => {
                return Err(format!("{USAGE}\nunknown option `{other}`"));
            }
            other => {
                return Err(format!(
                    "{USAGE}\n`{other}` is neither an option nor its value; the project is \
                     given as `--project {other}`"
                ));
            }
        }
    }
    if listed {
        if project.is_some()
            || world.is_some()
            || target.is_some()
            || out.is_some()
            || zip
            || !build
        {
            return Err(format!(
                "{USAGE}\n`--list` is given alone: it exports nothing, so it takes no project, \
                 world, target, folder, --zip or --no-build"
            ));
        }
        return list::main();
    }
    let project = project.ok_or_else(|| {
        format!("{USAGE}\nthe project is missing, as in `--project examples/skirmish/project`")
    })?;
    let world = match world {
        None => None,
        Some(world) => Some(check_world(&world)?),
    };
    let target = Target::parse(
        &target.ok_or_else(|| format!("{USAGE}\nthe target is missing, as in `--target linux`"))?,
    )?;
    if zip && target != Target::Web {
        return Err(format!(
            "{USAGE}\n`--zip` is for the web target, whose export is a folder; linux is an \
             AppImage and windows a zip already"
        ));
    }
    let out = out.ok_or_else(|| {
        format!("{USAGE}\nthe output folder is missing, as in `--out dist/skirmish`")
    })?;
    run(&Options {
        project,
        world,
        target,
        out,
        build,
        zip,
    })
}

/// The value of the flag just read; the error names the flag.
fn argument(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{USAGE}\n`{flag}` needs a value"))
}

/// A world's id is a plain name, as everywhere in a project; the error names the value.
fn check_world(world: &str) -> Result<String, String> {
    let plain = "1 to 64 ASCII letters, digits, `-` and `_`";
    let taken = !world.is_empty()
        && world.len() <= 64
        && world
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if taken {
        Ok(world.to_string())
    } else {
        Err(format!(
            "`--world {world}` is not a world's name: {plain}, as in `--world village`; give \
             the id of one of the project's worlds (gamecraft-cli project info DIR lists them)"
        ))
    }
}

/// The project folder, canonical, and the folder that holds it (where its dependencies may
/// lie). The error names the folder.
fn project_dir(given: &str) -> Result<(PathBuf, PathBuf), String> {
    let path = PathBuf::from(given);
    if !path.is_dir() {
        return Err(format!(
            "`{given}` is not a folder; --project names the game's project folder, the one with \
             the pack.json"
        ));
    }
    let dir = std::fs::canonicalize(&path)
        .map_err(|e| format!("the project `{given}` cannot be opened: {e}"))?;
    let read_root = dir.parent().map_or_else(|| dir.clone(), Path::to_path_buf);
    Ok((dir, read_root))
}

/// Where an export goes: a folder, made when missing and refused when it holds files already
/// (every target), or, for the Web with `--zip`, the new `.zip` file that holds the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Output {
    Folder(PathBuf),
    Zip(PathBuf),
}

/// The export of `options`.
fn run(options: &Options) -> Result<(), String> {
    let (project, read_root) = project_dir(&options.project)?;
    let output = if options.zip {
        Output::Zip(zip_file(&options.out, &project)?)
    } else {
        Output::Folder(out_dir(&options.out, &project)?)
    };
    let cargo = crate::cargo();
    let target = crate::wasm_hash::target_dir(&cargo)?;
    if options.build {
        build(&cargo, options.target)?;
    }
    let engine = engine::Engine::find(&target, "release", Path::new(""))?;
    let scratch = crate::appimage::Scratch::new(&target, "export")?;
    let result = export(
        options,
        &project,
        &read_root,
        &output,
        &engine,
        &target,
        scratch.path(),
    );
    if result.is_ok() {
        std::fs::remove_dir_all(scratch.path()).map_err(|e| {
            format!(
                "The export is written, but the scratch folder `{}` could not be removed: {e}.",
                scratch.path().display()
            )
        })?;
    } else {
        eprintln!(
            "export: what was made so far is left in `{}`",
            scratch.path().display()
        );
    }
    result
}

/// The folder that receives the export: made when missing, refused when it holds files
/// already (the export is a folder of its own) or when it is the project or inside it. The
/// error names the folder.
fn out_dir(given: &str, project: &Path) -> Result<PathBuf, String> {
    let path = resolved(&crate::appimage::absolute(Path::new(given))?)?;
    if path.starts_with(project) {
        return Err(format!(
            "`{given}` lies inside the project `{}`; an export is written outside it",
            project.display()
        ));
    }
    if path.exists()
        && std::fs::read_dir(&path)
            .map(|mut d| d.next().is_some())
            .unwrap_or(true)
    {
        return Err(format!(
            "`{given}` holds files already; an export is written into a new or empty folder"
        ));
    }
    crate::appimage::create_dir_all(&path).map_err(|e| {
        format!(
            "{e} Check that `{given}` is a folder you may write (an unwritable --out is an \
             error, nothing is written elsewhere)."
        )
    })?;
    Ok(path)
}

/// The `.zip` file a web export with `--zip` writes (`--out`), absolute: a name that ends in
/// `.zip` and whose stem is a plain folder name, new, not inside the project, its folder made
/// when missing. The error names the file.
fn zip_file(given: &str, project: &Path) -> Result<PathBuf, String> {
    let path = resolved(&crate::appimage::absolute(Path::new(given))?)?;
    if path.extension().and_then(|e| e.to_str()) != Some("zip") || zip_folder(&path).is_none() {
        return Err(format!(
            "`{given}` is not a new `.zip` file, as in `--out dist/skirmish-web.zip`; with \
             --zip the out is the file, and it holds the folder in one named as the file"
        ));
    }
    if path.starts_with(project) {
        return Err(format!(
            "`{given}` lies inside the project `{}`; an export is written outside it",
            project.display()
        ));
    }
    refuse_existing(&path)?;
    if let Some(parent) = path.parent() {
        crate::appimage::create_dir_all(parent).map_err(|e| {
            format!(
                "{e} Check that `{}` is a folder you may write.",
                parent.display()
            )
        })?;
    }
    Ok(path)
}

/// The folder a zip of a web export holds the page in: the zip's own name without `.zip`, a
/// plain name (not empty, `.` or `..`, no `/` or `\`), or `None` when the file is no zip.
fn zip_folder(zip: &Path) -> Option<String> {
    let stem = zip.file_stem()?.to_str()?;
    let plain = !stem.is_empty()
        && stem != "."
        && stem != ".."
        && !stem.contains('/')
        && !stem.contains('\\');
    plain.then(|| stem.to_string())
}

/// `path` without `.` and `..` components, lexically (a `..` of the root is the root), so a
/// folder is compared with another by its components and not by its spelling.
pub(crate) fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// `path` as the file system spells it, as far as it is there: the deepest folder of it that
/// exists is canonicalised and the rest is appended, so it compares equal with a canonical
/// folder whether it exists or not. A folder has spellings that are not its own: through a
/// link on Unix, and on Windows the plain one beside the verbatim path (`\\?\D:\...`) that
/// `canonicalize` answers.
fn resolved(path: &Path) -> Result<PathBuf, String> {
    let path = normalized(path);
    let mut existing = path.clone();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let canonical = loop {
        match std::fs::canonicalize(&existing) {
            Ok(canonical) => break canonical,
            // Not there: its name belongs to the part that is appended, and the parent is
            // asked. A path without a parent, that is not there, is taken as it is.
            Err(_) if existing.parent().is_some() => {
                let Some(name) = existing.file_name() else {
                    break path;
                };
                rest.push(name.to_os_string());
                existing.pop();
            }
            Err(_) => break path,
        }
    };
    let mut out = canonical;
    for name in rest.iter().rev() {
        out.push(name);
    }
    Ok(out)
}

/// Builds what the target needs, in release: the CLI for every target; the window beside it
/// for linux, and for Windows where the export runs on Windows (the host's toolchain is the
/// Windows one there, `x86_64-pc-windows-msvc`); for Windows elsewhere the window is
/// cross-built with `--target` ([`windows_build`]). The page builds its own wasm (`web::bind`).
fn build(cargo: &str, target: Target) -> Result<(), String> {
    let on_windows = cfg!(windows);
    let triple = windows_target(on_windows);
    let mut args = vec!["build", "--locked", "--release", "-p", "gamecraft-cli"];
    if target == Target::Linux || (target == Target::Windows && on_windows) {
        args.extend(["-p", "gamecraft"]);
    }
    println!("== export: {}", args.join(" "));
    let built = cargo_run(cargo, &args);
    let hint = |e: String| {
        format!(
            "{e} The Windows export builds the window for {triple}: {}",
            windows_needs(triple)
        )
    };
    if target == Target::Windows && on_windows {
        // The host's build is the Windows one.
        return built.map_err(hint);
    }
    built?;
    if target == Target::Windows {
        let args = windows_build(triple);
        println!("== export: {}", args.join(" "));
        cargo_run(cargo, &args).map_err(hint)?;
    }
    Ok(())
}

/// Runs cargo with `args`, inheriting the output.
fn cargo_run(cargo: &str, args: &[&str]) -> Result<(), String> {
    let status = Command::new(cargo)
        .args(args)
        .status()
        .map_err(|e| format!("Could not start `{cargo}`: {e}."))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed ({status}).", args.join(" ")))
    }
}

/// What the engine said of a project before anything is copied, from one conversation
/// ([`open`]): `project.open` with the checks of a project open, `asset.credits`, the project's
/// document (`project.export`), and for the Web the world file with its assets and its ground
/// (`project.export {with_assets: true}`, renamed to the world's name by the export).
struct Opened {
    /// `project.open`'s answer.
    opened: Value,
    /// What the packs give beside the world ([`pack_content`]): the menus, the HUD profiles
    /// and the languages, each with the pack that gives it.
    content: Value,
    /// `asset.credits`' answer.
    credits: Value,
    /// The project's document, as `project.export` wrote it.
    text: Vec<u8>,
    /// `project.export {with_assets: true}`'s answer; the Web only.
    exported: Option<Value>,
    /// What the project's sounds hold (`project.info`'s `sounds`: the events, the ambience
    /// layers, how many files and of which packs), to compare with what the exported world
    /// file finds ([`sounds_summary`]).
    sounds: Value,
}

/// Asks the engine about the project in `project` (canonical) before anything is copied, the
/// checks of `project.open` included: `world` is the world to open (`None`: the project's
/// first); with `web` the world file is exported with its assets and refused when it shows
/// models no pack of the project has (the page would draw them as stand-ins). The engine
/// writes only inside `engine_out`, a folder that exists. The same conversation serves an
/// export and the list of a release's games (`list::check`).
fn open(
    cli: &engine::Engine,
    project: &Path,
    read_root: &Path,
    world: Option<&str>,
    engine_out: &Path,
    web: bool,
) -> Result<Opened, String> {
    let mut asked_open = json!({"path": project.display().to_string()});
    if let (Some(world), Some(map)) = (world, asked_open.as_object_mut()) {
        map.insert("world".into(), json!(world));
    }
    let mut asked: Vec<(&str, Value)> = vec![
        ("project.open", asked_open),
        ("asset.credits", json!({})),
        (
            "project.export",
            json!({"path": engine_out.join(SOURCE).display().to_string(), "overwrite": true}),
        ),
    ];
    if web {
        asked.push((
            "project.export",
            json!({"path": engine_out.join(WORLD).display().to_string(), "overwrite": true, "with_assets": true}),
        ));
    }
    // What the packs give beside the world, asked after the open: compared with the bundle's
    // by `check`, since a menu, a profile or a language file that is not copied shows there
    // and nowhere else (the document is the world's).
    let mut pack_content_asked = asked.clone();
    for command in CONTENT_COMMANDS {
        pack_content_asked.push((command, json!({})));
    }
    // Last: what the project's sounds hold, for the check of a web export's manifest.
    pack_content_asked.push(("project.info", json!({})));
    let answers = cli.ask(read_root, engine_out, &pack_content_asked)?;
    let opened = answers.first().cloned().unwrap_or(Value::Null);
    let credits = answers.get(1).cloned().unwrap_or(Value::Null);
    let content = pack_content(answers.get(asked.len()..).unwrap_or(&[]));
    let sounds = answers
        .get(asked.len() + CONTENT_COMMANDS.len())
        .and_then(|info| info.get("sounds"))
        .cloned()
        .unwrap_or(Value::Null);
    let text = std::fs::read(engine_out.join(SOURCE))
        .map_err(|e| format!("project.export wrote no document to read: {e}"))?;
    let exported = if web {
        let exported = answers.get(3).cloned().unwrap_or(Value::Null);
        if let Some(missing) = exported.get("missing").and_then(Value::as_array)
            && !missing.is_empty()
        {
            return Err(format!(
                "the world `{}` needs files no pack of the project has ({missing:?}): models \
                 it shows or music it plays; the page would draw the models as stand-ins and \
                 play no music",
                world.unwrap_or("?")
            ));
        }
        Some(exported)
    } else {
        None
    };
    Ok(Opened {
        opened,
        content,
        credits,
        text,
        exported,
        sounds: sounds_summary(&sounds),
    })
}

/// What the `sounds` of `project.info` or of `file.open`'s `pack` hold, without the pack that
/// declared each ambience layer (an export's manifest is one pack): the events, the ambience
/// layers' names, how many blasts and crack calibres, the step, the impact and how many files.
/// The two answers give the same value for a project and for its exported world file.
fn sounds_summary(sounds: &Value) -> Value {
    let count = |key: &str| sounds.get(key).cloned().unwrap_or(Value::Null);
    let ambience = sounds
        .get("ambience")
        .and_then(Value::as_array)
        .map(|layers| {
            layers
                .iter()
                .map(|layer| layer.get("name").cloned().unwrap_or(Value::Null))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    json!({
        "events": count("events"),
        "ambience": ambience,
        "blast": count("blast"),
        "crack": count("crack"),
        "step": count("step"),
        "impact": count("impact"),
        "files": count("files"),
    })
}

/// The commands whose answers say what the packs give beside the world, in the order
/// [`pack_content`] reads them.
const CONTENT_COMMANDS: [&str; 8] = [
    "menu.list",
    "hud.list",
    "locale.list",
    "map.list",
    "graph.list",
    "marking.list",
    "effect.presets",
    "input.actions",
];

/// The parts of [`pack_content`] that list things by their ids: the name of each and the list
/// of the answer it is, `None` for the languages.
const CONTENT_PARTS: [(&str, Option<&str>); 8] = [
    ("menus", Some("menus")),
    ("profiles", Some("profiles")),
    ("languages", None),
    ("maps", Some("maps")),
    ("graphs", Some("graphs")),
    ("markings", Some("markings")),
    ("effects", Some("presets")),
    ("actions", Some("actions")),
];

/// What the packs give beside the world, from the answers of [`CONTENT_COMMANDS`]: the menus,
/// the HUD profiles, the map sheets, the state machines, the kinds of road marking, the effect
/// presets and the actions as `id@pack` (what names no pack: `id@engine`), the languages as
/// `lang:keys`, each list sorted. Two openings of one project give the same value wherever its
/// files are; a file of a pack that is not copied changes it.
fn pack_content(answers: &[Value]) -> Value {
    let rows = |answer: &Value, list: &str| -> Vec<String> {
        let mut out: Vec<String> = answer
            .get("result")
            .unwrap_or(answer)
            .get(list)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|row| {
                let text = |keys: [&str; 2]| {
                    let mut found = keys.iter().filter_map(|key| row.get(key)?.as_str());
                    found.next().map(str::to_string)
                };
                format!(
                    "{}@{}",
                    text(["id", "name"]).unwrap_or_else(|| "?".to_string()),
                    text(["pack", "origin"]).unwrap_or_else(|| "engine".to_string())
                )
            })
            .collect();
        out.sort();
        out
    };
    let mut out = serde_json::Map::new();
    for (index, (part, list)) in CONTENT_PARTS.iter().enumerate() {
        // Null when the engine gave fewer answers.
        let answer = answers.get(index).unwrap_or(&Value::Null);
        let value = match list {
            Some(list) => rows(answer, list),
            None => languages_of(answer),
        };
        out.insert((*part).to_string(), json!(value));
    }
    Value::Object(out)
}

/// A part of [`pack_content`] by id (`menus`, `profiles`, `maps`, ...), each with whether a
/// pack gives it (`id@pack`) or the engine (`id@engine`), sorted: what a project and its
/// exported world file must agree on, whatever the packs are named.
fn ids_of(content: &Value, part: &str) -> Vec<String> {
    let mut out: Vec<String> = content
        .get(part)
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .map(|row| match row.rsplit_once('@') {
                    Some((id, "engine")) => format!("{id}@engine"),
                    Some((id, _)) => format!("{id}@pack"),
                    None => row.to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// The languages of `locale.list`'s answer as `lang:keys`, sorted: what a project's packs and
/// the engine give, or what an exported world file finds (the same value for both when the
/// bundle carries the project's languages).
fn languages_of(answer: &Value) -> Vec<String> {
    let mut languages: Vec<String> = answer
        .get("result")
        .unwrap_or(answer)
        .get("languages")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    format!(
                        "{}:{}",
                        row.get("lang").and_then(Value::as_str).unwrap_or("?"),
                        row.get("keys").and_then(Value::as_u64).unwrap_or(0)
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    languages.sort();
    languages
}

/// The packs of the project in `project` as the export walks them (`select::packs`), checked
/// against the packs the engine loaded (the `packs` of `project.open`'s answer `opened`): they
/// must agree on what the project is made of. The error names both lists.
fn packs_agree(
    project: &Path,
    read_root: &Path,
    opened: &Value,
) -> Result<Vec<select::Pack>, String> {
    let packs = select::packs(project, read_root)?;
    let loaded: Vec<String> = opened
        .get("packs")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .ok_or_else(|| format!("`project.open` answered no `packs`: {opened}"))?;
    let mut walked: Vec<String> = packs.iter().map(|p| p.id.clone()).collect();
    walked.sort();
    let mut loaded_sorted = loaded.clone();
    loaded_sorted.sort();
    if walked != loaded_sorted {
        return Err(format!(
            "the export walks the packs {walked:?} and the engine loaded {loaded:?}; they \
             disagree on what the project is made of, so nothing was exported"
        ));
    }
    Ok(packs)
}

/// The whole export, in the scratch folder `scratch` of the target directory.
fn export(
    options: &Options,
    project: &Path,
    read_root: &Path,
    output: &Output,
    cli: &engine::Engine,
    target: &Path,
    scratch: &Path,
) -> Result<(), String> {
    // The engine writes (the world file of a web export, the documents of the check) only
    // inside the scratch folder.
    let engine_out = scratch.join("engine");
    crate::appimage::create_dir_all(&engine_out)?;
    let stage = scratch.join("stage");
    crate::appimage::create_dir_all(&stage)?;

    // One conversation before anything is copied, the same the list of a release's games makes.
    println!("== export: the project is opened and checked as project.open does");
    let source = open(
        cli,
        project,
        read_root,
        options.world.as_deref(),
        &engine_out,
        options.target == Target::Web,
    )?;
    let world = engine::text_of(&source.opened, "project.open", "world")?;

    // The packs, as the export walks them and as the engine loaded them.
    let packs = packs_agree(project, read_root, &source.opened)?;
    let mut dirs: Vec<PathBuf> = packs.iter().map(|p| p.dir.clone()).collect();
    dirs.push(project.to_path_buf());
    let base = select::common_ancestor(&dirs);
    let project_in_game = select::relative(&base, project)?;
    let Some(root) = packs.last() else {
        return Err("the project has no packs".to_string());
    };
    let game = bundle::Game::of(&root.manifest, project)?;

    // The bundle's files. The marker and the credits lie in the folder the window searches
    // (`place`): the AppImage's root, above `usr/bin`; the zip's `game/`, beside the program;
    // the page's folder.
    let place = place(options.target);
    let marker_path = place.in_folder(bundle::MARKER);
    let credits_path = place.in_folder(bundle::CREDITS);
    let project_at = place.project(&project_in_game);
    let mut tree = Tree::new();
    let world_file = bundle::world_file(&world);
    match options.target {
        Target::Web => {
            let exported = source.exported.clone().unwrap_or(Value::Null);
            let mut files = list_files(&engine_out)?;
            let page_build = web::bind(
                &crate::cargo(),
                target,
                &web::bindgen(&crate::cargo())?,
                &scratch.join("web"),
            )?;
            files.extend(page_build.files);
            for (name, bytes) in files {
                // The world file was exported under a fixed name; it carries the world's.
                let name = if name == WORLD {
                    world_file.clone()
                } else {
                    name
                };
                tree.insert(name, bytes)?;
            }
            if tree.get(&world_file).is_none() {
                return Err(format!(
                    "project.export wrote no world file; `{}` is not in the bundle",
                    world_file
                ));
            }
            for warning in exported
                .get("warnings")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                println!("export: warning: {warning}");
            }
            // The sounds of every pack, layered, as a manifest beside the world file: the
            // page reads the world's sounds from it.
            let sounds = exported
                .get("sounds")
                .and_then(|sounds| sounds.get("manifest"))
                .and_then(Value::as_str);
            if let Some(manifest) = sounds
                && tree.get(manifest).is_none()
            {
                return Err(format!(
                    "project.export wrote no sounds manifest; `{manifest}` is not in the bundle"
                ));
            }
            // The languages of every pack, layered, as `lang/<tag>.json` beside the world file
            // (`docs/design/locale.md`, *A bundle*): the marker names them for the page, which
            // reads them into the session.
            let languages = exported
                .get("languages")
                .and_then(|languages| languages.get("files"))
                .and_then(Value::as_array)
                .map(|files| {
                    files
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let languages = bundle::language_tags(&languages)?;
            for file in &languages {
                let file = format!("lang/{file}.json");
                if tree.get(&file).is_none() {
                    return Err(format!(
                        "project.export wrote no language file; `{file}` is not in the bundle"
                    ));
                }
            }
            // The interface of every pack, layered, as `hud/<id>.json` and `menus/<id>.json`
            // beside the world file (`docs/design/hud.md`, *A bundle*): the marker names them
            // for the page, which reads them into the session.
            let interface = bundle::interface_of(&exported)?;
            for file in interface.files() {
                if tree.get(&file).is_none() {
                    return Err(format!(
                        "project.export wrote no file of the interface; `{file}` is not in the \
                         bundle"
                    ));
                }
            }
            tree.insert(
                marker_path.clone(),
                bundle::marker_of_file(&game, &world_file, sounds, &languages, &interface),
            )?;
            tree.insert(
                "index.html",
                web::page(&game.name, &page_build.js, &page_build.wasm)?,
            )?;
            println!(
                "export: the world file with {} files beside it, {} written by the export",
                tree.len(),
                web::exported_files(&exported).len()
            );
        }
        Target::Linux | Target::Windows => {
            for pack in &packs {
                let folder = select::relative(&base, &pack.dir)?;
                let prefix = if folder == "." {
                    bundle::GAME_DIR.to_string()
                } else {
                    format!("{}/{}", bundle::GAME_DIR, folder)
                };
                for file in select::files(&pack.dir, Some(&world), &pack.manifest)? {
                    let bytes = std::fs::read(pack.dir.join(&file)).map_err(|e| {
                        format!("Could not read `{}/{file}`: {e}.", pack.dir.display())
                    })?;
                    tree.insert(format!("{prefix}/{file}"), bytes)?;
                }
            }
            tree.insert(
                marker_path.clone(),
                bundle::marker_of_project(&game, &project_at, &world),
            )?;
        }
    }
    let pack_credits: Vec<bundle::PackCredit<'_>> = packs
        .iter()
        .map(|pack| {
            let text = |key: &str| pack.manifest.get(key).and_then(Value::as_str);
            bundle::PackCredit {
                id: &pack.id,
                version: text("version").unwrap_or("0.1.0"),
                name: text("name").unwrap_or(&pack.id),
                license: text("license"),
                authors: pack
                    .manifest
                    .get("authors")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<String>>()
                    })
                    .unwrap_or_default(),
            }
        })
        .collect();
    let others: Vec<&Value> = source
        .credits
        .get("other")
        .and_then(Value::as_array)
        .map(|list| list.iter().collect())
        .unwrap_or_default();
    tree.insert(
        credits_path,
        bundle::credits(
            &game,
            &pack_credits,
            source
                .credits
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or(""),
            &others,
        ),
    )?;

    // The bundle is checked: written apart, opened again with the engine, and its world
    // compared with the project's.
    let bundled = stage.join("bundled");
    tree.write_to(&bundled)?;
    check(
        options,
        &world,
        &bundled,
        &marker_path,
        cli,
        &engine_out,
        &source,
    )?;

    // The target wraps the same files.
    match output {
        // The page as one zip: the same sorted files, in a folder named as the zip.
        Output::Zip(file) => {
            let folder = zip_folder(file)
                .ok_or_else(|| format!("`{}` is not a `.zip` file", file.display()))?;
            let entries: Vec<zip::Entry> = tree
                .entries()
                .map(|entry| zip::Entry {
                    name: format!("{folder}/{}", entry.name),
                    data: entry.data,
                })
                .collect();
            zip::write(&entries, file)?;
            let bytes = std::fs::metadata(file)
                .map_err(|e| format!("Could not read `{}`: {e}.", file.display()))?
                .len();
            println!(
                "export: {} ({} files, {} MB); unzip it and serve the folder `{}`",
                file.display(),
                tree.len(),
                megabytes(bytes),
                folder
            );
        }
        Output::Folder(out) => match options.target {
            Target::Web => {
                tree.write_to(out)?;
                println!(
                    "export: {} files into {} ({} MB); serve the folder and open index.html",
                    tree.len(),
                    out.display(),
                    megabytes(tree.entries().map(|e| e.data.len() as u64).sum::<u64>())
                );
            }
            Target::Linux => {
                let binaries = crate::appimage::binaries(target)?;
                let name = format!("{}-{}.AppImage", game.stem(), crate::appimage::ARCH);
                let output = out.join(&name);
                refuse_existing(&output)?;
                let desktop = Desktop {
                    id: game.desktop_id(),
                    name: game.name.clone(),
                    comment: format!("{}, a game made with GameCraft", game.name),
                    icon: icon(project, &root.manifest)?,
                    app_run: app_run(&game, &name),
                    files: tree.entries().map(|e| (e.name, e.data)).collect(),
                };
                let bytes =
                    crate::appimage::pack(target, &binaries, &desktop, &output, &game.version)?;
                println!("export: {} ({} MB)", output.display(), megabytes(bytes));
            }
            Target::Windows => {
                let triple = windows_target(cfg!(windows));
                let exe = windows_exe(target, cfg!(windows));
                let program = windows_program(&exe, triple)?;
                let output = out.join(format!(
                    "{}-{}-windows.zip",
                    game.stem(),
                    crate::appimage::ARCH
                ));
                refuse_existing(&output)?;
                // One folder in the zip: the program beside the marker (`bundled::beside_program`).
                let mut entries = vec![zip::Entry {
                    name: format!(
                        "{}/{}",
                        bundle::GAME_DIR,
                        engine::program("gamecraft", true)
                    ),
                    data: program,
                }];
                entries.extend(tree.entries());
                zip::write(&entries, &output)?;
                let bytes = std::fs::metadata(&output)
                    .map_err(|e| format!("Could not read `{}`: {e}.", output.display()))?
                    .len();
                println!("export: {} ({} MB)", output.display(), megabytes(bytes));
            }
        },
    }
    Ok(())
}

/// The names under which the engine writes the two documents of the scratch folder: the
/// project's document for the check, and the world file of a web export before it is renamed.
const SOURCE: &str = "source.gamecraft";
const WORLD: &str = "world.gamecraft";

/// The files under `dir`, as (relative path, bytes): what `project.export {with_assets:
/// true}` wrote beside the world file, without the two documents of the check.
fn list_files(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, relative)) = stack.pop() {
        let entries = std::fs::read_dir(&folder)
            .map_err(|e| format!("the folder `{}` cannot be read: {e}", folder.display()))?;
        let mut entries: Vec<_> = entries
            .map(|entry| {
                entry.map_err(|e| format!("the folder `{}` cannot be read: {e}", folder.display()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry
                .file_name()
                .to_str()
                .ok_or_else(|| format!("`{}` has a name that is not UTF-8 text", path.display()))?
                .to_string();
            let rel = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            if path.is_dir() {
                stack.push((path, rel));
            } else if name != SOURCE && name != "bundled.gamecraft" {
                out.push((
                    rel,
                    std::fs::read(&path)
                        .map_err(|e| format!("Could not read `{}`: {e}.", path.display()))?,
                ));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// The icon of the game: the PNG its manifest names under `assets/`, else the engine's own.
fn icon(project: &Path, manifest: &Value) -> Result<Vec<u8>, String> {
    let Some(path) = manifest.get("icon").and_then(Value::as_str) else {
        return Ok(crate::appimage::ICON.to_vec());
    };
    let file = project.join(path);
    let bytes = std::fs::read(&file).map_err(|e| {
        format!(
            "pack.json names the icon `{path}`, which cannot be read (`{}`): {e}",
            file.display()
        )
    })?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.len() > 4 << 20 {
        return Err(format!(
            "pack.json names the icon `{path}` (`{}`), which is not a PNG under 4 MB",
            file.display()
        ));
    }
    Ok(bytes)
}

/// `AppRun` of a game's AppImage: the window starts the game (it finds the marker beside
/// `usr/bin`); `cli` runs the command line, and `cli` alone inspects the game's world: the
/// project the marker names, read from the marker (a mod's project lies deeper in the mirror
/// than a game's own, which is `game` itself).
fn app_run(game: &bundle::Game, file: &str) -> String {
    format!(
        "#!/bin/sh
# AppRun of {name}, a game made with GameCraft (docs/releasing.md, Exporting a game).
#   ./{file}                   the game
#   ./{file} cli COMMAND ...   the command line beside it (gamecraft-cli --help)
#   ./{file} WORLD             the window, another world file or project
here=\"${{APPDIR-$(dirname \"$0\")}}\"
if [ \"${{1-}}\" = cli ]; then
  shift
  if [ $# -eq 0 ]; then
    project=$(sed -n 's/.*\"project\": *\"\\([^\"]*\\)\".*/\\1/p' \"$here/{marker}\")
    set -- info \"$here/${{project:-{game}}}\"
  fi
  exec \"$here/usr/bin/gamecraft-cli\" \"$@\"
fi
{window}",
        name = game.name,
        file = file,
        marker = bundle::MARKER,
        game = bundle::GAME_DIR,
        window = crate::appimage::window_start(&game.name),
    )
}

/// Whether `path` is a 64-bit Windows program: `MZ`, then the PE signature and the machine
/// `0x8664`. The error says what to build, for the target `triple`.
fn windows_program(path: &Path, triple: &'static str) -> Result<Vec<u8>, String> {
    let not = |why: &str| {
        format!(
            "`{}` is not a 64-bit Windows program ({why}). The Windows export holds the window \
             built for {triple}: `cargo {} -p gamecraft` in this workspace.",
            path.display(),
            windows_build(triple).join(" ")
        )
    };
    let bytes = std::fs::read(path).map_err(|e| not(&format!("it cannot be read: {e}")))?;
    if bytes.first() != Some(&b'M') || bytes.get(1) != Some(&b'Z') {
        return Err(not("it does not start with MZ"));
    }
    let Some(offset) = bytes
        .get(0x3c..0x40)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
    else {
        return Err(not("it is cut short"));
    };
    let offset = usize::try_from(offset).map_err(|_| not("its PE offset is huge"))?;
    let is = bytes
        .get(offset..)
        .and_then(|b| b.get(..6))
        .is_some_and(|b| {
            b.starts_with(b"PE\0\0") && b.get(4) == Some(&0x64) && b.get(5) == Some(&0x86)
        });
    if is {
        Ok(bytes)
    } else {
        Err(not("it has no PE signature of an x86_64 program"))
    }
}

/// Refuses an output file that is there already; the error names it.
fn refuse_existing(path: &Path) -> Result<(), String> {
    if path.exists() {
        Err(format!(
            "`{}` is there already; an export writes a new file (give a new or empty --out)",
            path.display()
        ))
    } else {
        Ok(())
    }
}

/// Opens the bundle again with the engine and compares its world with the project's: the
/// packs, the world, the entity count, the document byte for byte, and what the packs give
/// beside the world ([`pack_content`]).
fn check(
    options: &Options,
    world: &str,
    bundled: &Path,
    marker: &str,
    cli: &engine::Engine,
    engine_out: &Path,
    source: &Opened,
) -> Result<(), String> {
    println!("== export: the bundle is opened again and compared with the project");
    let (opened, source_text) = (&source.opened, source.text.as_slice());
    // The bundle is opened the way the window opens it: by its marker.
    let marker_text = std::fs::read_to_string(bundled.join(marker))
        .map_err(|e| format!("the bundle's marker `{marker}` cannot be read: {e}"))?;
    let document: Value = serde_json::from_str(&marker_text)
        .map_err(|e| format!("the bundle's marker `{marker}` is not JSON: {e}"))?;
    let text_of = |key: &str| -> Result<String, String> {
        document
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("the bundle's marker `{marker}` names no `{key}`"))
    };
    let fields = |answer: &Value| -> Result<(Value, Value, Value), String> {
        Ok((
            json!(answer.get("packs").cloned().unwrap_or(Value::Null)),
            json!(answer.get("world").cloned().unwrap_or(Value::Null)),
            json!(answer.get("entities").cloned().unwrap_or(Value::Null)),
        ))
    };
    match options.target {
        Target::Linux | Target::Windows => {
            // The window opens the project the marker names, relative to the marker's own
            // folder (the zip keeps both in game/).
            let marker_folder = bundled
                .join(marker)
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| format!("`{marker}` has no folder"))?;
            let project = marker_folder.join(text_of("project")?);
            let read_root = bundled;
            let mut asked: Vec<(&str, Value)> = vec![
                (
                    "project.open",
                    json!({"path": project.display().to_string(), "world": world}),
                ),
                (
                    "project.export",
                    json!({"path": engine_out.join("bundled.gamecraft").display().to_string(), "overwrite": true}),
                ),
            ];
            for command in CONTENT_COMMANDS {
                asked.push((command, json!({})));
            }
            let answers = cli.ask(read_root, engine_out, &asked)?;
            let again = answers.first().cloned().unwrap_or(Value::Null);
            let (a, b) = (fields(opened)?, fields(&again)?);
            if a != b {
                return Err(format!(
                    "the bundled game is not the project: the project opened as {a:?} and the \
                     bundle as {b:?}; nothing was exported"
                ));
            }
            let bundled_content = pack_content(answers.get(2..).unwrap_or(&[]));
            if bundled_content != source.content {
                return Err(format!(
                    "the bundled game does not give what the project's packs give: the project \
                     has {} and the bundle {}; a menu, a HUD profile or a language file of a \
                     pack was not copied",
                    source.content, bundled_content
                ));
            }
            let bundled_text = std::fs::read(engine_out.join("bundled.gamecraft"))
                .map_err(|e| format!("the bundled game's document could not be read: {e}"))?;
            if bundled_text != source_text {
                return Err(
                    "the bundled game's document is not the project's, byte for byte; a file \
                     the world uses was not copied"
                        .to_string(),
                );
            }
        }
        Target::Web => {
            let file = bundled.join(text_of("file")?);
            // The world file as a host opens it, then what it gives, for the checks below.
            let mut asked: Vec<(&str, Value)> =
                vec![("file.open", json!({"path": file.display().to_string()}))];
            asked.extend(CONTENT_COMMANDS.map(|command| (command, json!({}))));
            let answers = cli.ask(bundled, engine_out, &asked)?;
            let again = answers.first().cloned().unwrap_or(Value::Null);
            let bundled_content = pack_content(answers.get(1..).unwrap_or(&[]));
            let count = |answer: &Value, key: &str| answer.get(key).and_then(Value::as_u64);
            if count(opened, "entities") != count(&again, "entities") {
                return Err(format!(
                    "the exported world file holds {} entities and the project {}; nothing was \
                     exported",
                    count(&again, "entities").map_or("?".to_string(), |n| n.to_string()),
                    count(opened, "entities").map_or("?".to_string(), |n| n.to_string()),
                ));
            }
            if let Some(error) = again
                .get("heightmap")
                .and_then(|h| h.get("error"))
                .and_then(Value::as_str)
            {
                return Err(format!(
                    "the exported world file has no ground: {error}; the tiles of its heightmap \
                     were not copied"
                ));
            }
            // Without a manifest the `assets/` folder stands for a pack, found beside the
            // file; with one, the file finds that pack above it, in its own folder.
            let sounds = document.get("sounds").and_then(Value::as_str);
            let manifest = bundled.join("pack.json").is_file();
            let found = again
                .get("pack")
                .and_then(|p| p.get("found"))
                .and_then(Value::as_str);
            let beside = matches!(
                (manifest, found),
                (false, Some("beside")) | (true, Some("above"))
            );
            if !beside {
                return Err(format!(
                    "the exported world file does not find its assets beside it: {}",
                    again.get("pack").cloned().unwrap_or(Value::Null)
                ));
            }
            // The sounds it finds are the project's: every pack's, layered.
            if sounds.is_some() {
                let bundled_sounds = again
                    .get("pack")
                    .and_then(|p| p.get("sounds"))
                    .map(sounds_summary)
                    .unwrap_or(Value::Null);
                if bundled_sounds != source.sounds {
                    return Err(format!(
                        "the exported world file does not find the project's sounds: the project \
                         has {} and the file {}; a sound file of a pack was not copied",
                        source.sounds, bundled_sounds
                    ));
                }
            }
            // What it gives beside the world is the project's: by id, the engine's own apart
            // from the packs' (in the bundle the packs' are one pack's, `export`), and the
            // languages with how much each says.
            for (part, listed) in CONTENT_PARTS {
                let of = |content: &Value| match listed {
                    Some(_) => json!(ids_of(content, part)),
                    None => content.get(part).cloned().unwrap_or(Value::Null),
                };
                let (of_project, of_bundle) = (of(&source.content), of(&bundled_content));
                if of_project != of_bundle {
                    return Err(format!(
                        "the exported world file does not give the project's {part}: the project \
                         has {of_project} and the file {of_bundle}; a file of a pack was not \
                         written beside the world file (docs/design/projects.md, An export)",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Where the bundle's root is for a target: the folder, relative to what the target wraps,
/// that holds the marker and the credits (the one the window searches: the AppImage's root,
/// above `usr/bin`; the zip's `game/`, beside `gamecraft.exe`; the page's folder), and the
/// folder the packs are mirrored in, as the marker names it (`game`, or `.` when the marker is
/// in `game/` itself).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    /// The marker's folder in the bundle, `""` for its root, with a `/` at the end.
    folder: String,
    /// The packs' folder, relative to the marker's.
    game_dir: String,
}

fn place(target: Target) -> Place {
    match target {
        Target::Linux => Place {
            folder: String::new(),
            game_dir: bundle::GAME_DIR.to_string(),
        },
        Target::Windows => Place {
            folder: format!("{}/", bundle::GAME_DIR),
            game_dir: ".".to_string(),
        },
        Target::Web => Place {
            folder: String::new(),
            game_dir: ".".to_string(),
        },
    }
}

impl Place {
    /// A path of the bundle, relative to its root: `path` in the marker's folder.
    fn in_folder(&self, path: &str) -> String {
        format!("{}{path}", self.folder)
    }

    /// A pack's folder (`.` for the project at the mirror's root, else relative to it), as the
    /// marker names it.
    fn project(&self, project_in_game: &str) -> String {
        if project_in_game == "." {
            self.game_dir.clone()
        } else if self.game_dir == "." {
            project_in_game.to_string()
        } else {
            format!("{}/{}", self.game_dir, project_in_game)
        }
    }
}

/// `bytes` in megabytes with two decimals.
fn megabytes(bytes: u64) -> String {
    format!("{}.{:02}", bytes / 1_000_000, (bytes % 1_000_000) / 10_000)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sounds_of_a_project_and_of_its_bundle_compare_without_the_declaring_pack() {
        let project = json!({
            "events": ["bell.ring", "rifle.shot"],
            "ambience": [{"name": "wind", "pack": "scenario"}, {"name": "birds", "pack": "map"}],
            "blast": 2, "crack": 1, "step": "assets/s/step_cobble.wav", "impact": null,
            "files": 14, "packs": ["map", "scenario"],
        });
        let bundled = json!({
            "events": ["bell.ring", "rifle.shot"],
            "ambience": [{"name": "wind", "pack": "export"}, {"name": "birds", "pack": "export"}],
            "blast": 2, "crack": 1, "step": "assets/s/step_cobble.wav", "impact": null,
            "files": 14, "packs": ["export"],
        });
        assert_eq!(sounds_summary(&project), sounds_summary(&bundled));
        assert_eq!(
            sounds_summary(&project)["ambience"],
            json!(["wind", "birds"])
        );
        let quieter = json!({"events": [], "ambience": [], "blast": 0, "crack": 0, "files": 0});
        assert_ne!(sounds_summary(&quieter), sounds_summary(&project));
        // Nothing said: compared as nothing.
        assert_eq!(sounds_summary(&Value::Null), sounds_summary(&json!({})));
    }

    #[test]
    fn the_pack_content_names_each_menu_profile_and_language_with_its_pack() {
        let answer = |result: Value| json!({"ok": true, "result": result});
        let menus = answer(json!({"menus": [
            {"id": "pause", "pack": null}, {"id": "start", "pack": "courier"}
        ]}));
        let hud = answer(json!({"profiles": [
            {"id": "builtin", "pack": null}, {"id": "courier", "pack": "courier"}
        ]}));
        let locale = answer(
            json!({"languages": [{"lang": "nl-BE", "keys": 40}, {"lang": "en", "keys": 44}]}),
        );
        let maps = answer(json!({"maps": [{"name": "paper"}]}));
        let effects = answer(json!({"presets": [
            {"id": "smoke", "origin": "engine"}, {"id": "embers", "origin": "courier"}
        ]}));
        let none = Value::Null;
        let full = super::pack_content(&[menus, hud, locale, maps, none.clone(), none, effects]);
        assert_eq!(
            full,
            json!({
                "menus": ["pause@engine", "start@courier"],
                "profiles": ["builtin@engine", "courier@courier"],
                "languages": ["en:44", "nl-BE:40"],
                "maps": ["paper@engine"],
                "graphs": [],
                "markings": [],
                "effects": ["embers@courier", "smoke@engine"],
                "actions": [],
            })
        );
        // The bundle without the pack's files: the engine's start menu stands in for the
        // pack's, and the language is gone.
        let bare = super::pack_content(&[
            answer(
                json!({"menus": [{"id": "pause", "pack": null}, {"id": "start", "pack": null}]}),
            ),
            answer(json!({"profiles": [{"id": "builtin", "pack": null}]})),
            answer(json!({"languages": [{"lang": "en", "keys": 44}]})),
        ]);
        assert_ne!(full, bare);
    }
    use super::*;

    fn cli(args: &[&str]) -> Result<Options, String> {
        let mut options = None;
        let parsed = (|| {
            let mut project = None;
            let mut world = None;
            let mut target = None;
            let mut out = None;
            let mut build = true;
            let mut zip = false;
            let mut args = args.iter().map(|arg| (*arg).to_string());
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--project" => project = Some(argument(&mut args, "--project")?),
                    "--world" => world = Some(argument(&mut args, "--world")?),
                    "--target" => target = Some(Target::parse(&argument(&mut args, "--target")?)?),
                    "--out" => out = Some(argument(&mut args, "--out")?),
                    "--no-build" => build = false,
                    "--zip" => zip = true,
                    other if other.starts_with('-') => {
                        return Err(format!("unknown option `{other}`"));
                    }
                    other => return Err(format!("`{other}` is neither an option nor its value")),
                }
            }
            if zip && target != Some(Target::Web) {
                return Err("`--zip` is for the web target".to_string());
            }
            options = Some(Options {
                project: project.ok_or("the project is missing")?,
                world: match world {
                    None => None,
                    Some(world) => Some(check_world(&world)?),
                },
                target: target.ok_or("the target is missing")?,
                out: out.ok_or("the output folder is missing")?,
                build,
                zip,
            });
            Ok(())
        })();
        parsed.map(|()| {
            options.unwrap_or(Options {
                project: String::new(),
                world: None,
                target: Target::Web,
                out: String::new(),
                build: true,
                zip: false,
            })
        })
    }

    /// The command line of `main` goes through the same parsing; this runs the real one and
    /// keeps only its error or success.
    fn real(args: &[&str]) -> Result<(), String> {
        main(args.iter().map(|arg| (*arg).to_string()))
    }

    #[test]
    fn the_command_line_needs_a_project_a_target_and_a_folder() {
        for args in [
            vec![],
            vec!["--project", "p"],
            vec!["--project", "p", "--target", "linux"],
            vec!["--target", "linux", "--out", "o"],
            vec!["--project", "p", "--out", "o"],
        ] {
            let e = real(&args).expect_err("a command without everything was taken");
            assert!(e.contains(USAGE), "{args:?}: {e}");
        }
        let e = real(&["--project", "p", "--target", "web", "--out", "o", "--sign"]).unwrap_err();
        assert!(e.contains("unknown option `--sign`"), "{e}");
        let e = real(&["--project", "p", "--target", "mac", "--out", "o"]).unwrap_err();
        assert!(e.contains("`--target mac` is not a target"), "{e}");
        let e = real(&["--project", "p", "--target", "web", "--out", "o", "extra"]).unwrap_err();
        assert!(
            e.contains("`extra` is neither an option nor its value"),
            "{e}"
        );
        let e = real(&["--project", "p", "--target", "web", "--world"]).unwrap_err();
        assert!(e.contains("`--world` needs a value"), "{e}");
        assert_eq!(
            cli(&["--project", "p", "--target", "web", "--out", "o"]),
            Ok(Options {
                project: "p".into(),
                world: None,
                target: Target::Web,
                out: "o".into(),
                build: true,
                zip: false,
            })
        );
        assert_eq!(
            cli(&[
                "--project",
                "p",
                "--target",
                "linux",
                "--out",
                "o",
                "--no-build",
                "--world",
                "village-2"
            ]),
            Ok(Options {
                project: "p".into(),
                world: Some("village-2".into()),
                target: Target::Linux,
                out: "o".into(),
                build: false,
                zip: false,
            })
        );
    }

    #[test]
    fn the_zip_is_for_the_web_target_and_the_list_is_given_alone() {
        assert!(
            cli(&[
                "--project",
                "p",
                "--target",
                "web",
                "--out",
                "o.zip",
                "--zip"
            ])
            .unwrap()
            .zip
        );
        for target in ["linux", "windows"] {
            let e = real(&[
                "--project",
                "p",
                "--target",
                target,
                "--out",
                "o.zip",
                "--zip",
            ])
            .unwrap_err();
            assert!(
                e.contains("`--zip` is for the web target, whose export is a folder"),
                "{e}"
            );
        }
        let e = real(&["--list", "--project", "p"]).unwrap_err();
        assert!(e.contains("`--list` is given alone"), "{e}");
        assert!(e.contains(USAGE), "{e}");
        let e = real(&["--list", "--zip"]).unwrap_err();
        assert!(e.contains("`--list` is given alone"), "{e}");
        let e = real(&["--list", "--no-build"]).unwrap_err();
        assert!(e.contains("`--list` is given alone"), "{e}");
        // The targets are named as the list writes them, and ordered as the usage lists them.
        assert_eq!(
            [Target::Web, Target::Linux, Target::Windows].map(Target::name),
            ["web", "linux", "windows"]
        );
        assert!(
            Target::Web.order() < Target::Linux.order()
                && Target::Linux.order() < Target::Windows.order()
        );
    }

    #[test]
    fn a_zip_is_a_new_zip_file_whose_name_is_the_folder_inside() {
        let dir = std::env::temp_dir().join(format!("xtask-export-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("examples/skirmish/project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("pack.json"), b"{}").unwrap();
        let project = std::fs::canonicalize(&project).unwrap();
        assert_eq!(
            zip_folder(Path::new("/x/dist/skirmish-v0.1.0-web.zip")).as_deref(),
            Some("skirmish-v0.1.0-web")
        );
        for not in [
            "",
            "/x/dist/pages",
            "/x/dist/pages.tar",
            "/x/dist/.zip",
            "/x/dist/..zip",
        ] {
            assert!(
                zip_folder(Path::new(not)).is_none()
                    || Path::new(not).extension().and_then(|e| e.to_str()) != Some("zip"),
                "{not:?} is no zip with a folder"
            );
        }
        let file = dir.join("dist/skirmish-web.zip");
        // Made when missing: the folder, not the file; and only once.
        let made = zip_file(file.display().to_string().as_str(), &project).unwrap();
        assert_eq!(normalized(&made), normalized(&file));
        assert!(dir.join("dist").is_dir() && !file.exists());
        let e = zip_file("dist/pages.tar", &project).unwrap_err();
        assert!(
            e.contains("`dist/pages.tar` is not a new `.zip` file"),
            "{e}"
        );
        let e = zip_file(
            project.join("g.zip").display().to_string().as_str(),
            &project,
        )
        .unwrap_err();
        assert!(e.contains("lies inside the project"), "{e}");
        std::fs::write(&file, b"PK").unwrap();
        let e = zip_file(file.display().to_string().as_str(), &project).unwrap_err();
        assert!(e.contains("is there already"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_world_that_is_not_a_plain_name_is_refused_before_a_file_is_read() {
        for world in ["", "a world", "a/b", "../w", "é", &"w".repeat(65)] {
            let e = real(&[
                "--project",
                "p",
                "--target",
                "web",
                "--out",
                "o",
                "--world",
                world,
            ])
            .unwrap_err();
            assert!(
                e.contains(&format!("`--world {}` is not a world's name", world.trim())),
                "{world}: {e}"
            );
            assert!(e.contains("gamecraft-cli project info DIR"), "{e}");
        }
    }

    #[test]
    fn a_project_that_is_no_folder_and_an_out_inside_it_are_errors() {
        let e = real(&[
            "--project",
            "nowhere-at-all",
            "--target",
            "web",
            "--out",
            "o",
        ])
        .unwrap_err();
        assert!(e.contains("`nowhere-at-all` is not a folder"), "{e}");
        // A project of its own, in a temporary folder: the out may not lie inside it, and the
        // project's own folder is not empty.
        let dir = std::env::temp_dir().join(format!("xtask-export-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = dir.join("examples/skirmish/project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("pack.json"), b"{}").unwrap();
        let project = project.display().to_string();
        let e = real(&[
            "--project",
            &project,
            "--target",
            "web",
            "--out",
            &format!("{project}/dist"),
        ])
        .unwrap_err();
        assert!(e.contains("lies inside the project"), "{e}");
        let e = real(&[
            "--project",
            &project,
            "--target",
            "web",
            "--out",
            &format!("{project}/.."),
        ])
        .unwrap_err();
        assert!(e.contains("holds files already"), "{e}");
        // The project folder itself: inside itself, and not empty either way.
        let e = real(&["--project", &project, "--target", "web", "--out", &project]).unwrap_err();
        assert!(
            e.contains("holds files already") || e.contains("lies inside the project"),
            "{e}"
        );
        // An out inside a file: a folder that cannot be made.
        std::fs::write(dir.join("afile"), b"x").unwrap();
        let e = real(&[
            "--project",
            &project,
            "--target",
            "web",
            "--out",
            &dir.join("afile/dist").display().to_string(),
        ])
        .unwrap_err();
        assert!(e.contains("Could not create"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // The other spelling of a folder here is a symbolic link, made with no privilege on unix
    // only.
    #[test]
    #[cfg(unix)]
    fn an_out_that_reaches_the_project_through_another_spelling_is_still_inside_it() {
        // A folder has spellings that are not its own: through a link on Unix, and on Windows
        // the plain one beside the verbatim path (`\\?\D:\...`) that `canonicalize` answers.
        // The project is compared as the file system sees it, so `--out` is too.
        let dir = std::env::temp_dir().join(format!("xtask-export-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = dir.join("examples/skirmish/project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("pack.json"), b"{}").unwrap();
        let project = std::fs::canonicalize(&project).unwrap();
        std::os::unix::fs::symlink(&project, dir.join("link")).unwrap();
        let e = out_dir(&dir.join("link/dist").display().to_string(), &project).unwrap_err();
        assert!(e.contains("lies inside the project"), "{e}");
        assert!(
            !project.join("dist").exists(),
            "nothing was made inside the project"
        );
        let e = zip_file(&dir.join("link/g.zip").display().to_string(), &project).unwrap_err();
        assert!(e.contains("lies inside the project"), "{e}");
        // A folder that is not there yet is made where its existing part really is, and the
        // out is that one.
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("alias")).unwrap();
        let made = out_dir(&dir.join("alias/dist").display().to_string(), &project).unwrap();
        assert_eq!(made, dir.join("real/dist"));
        assert!(made.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_is_compared_by_its_components_not_by_its_spelling() {
        let root = Path::new("/root");
        assert_eq!(
            normalized(&root.join("a/./b/../c")),
            PathBuf::from("/root/a/c")
        );
        assert_eq!(normalized(&root.join("a/../..")), PathBuf::from("/"));
        assert_eq!(normalized(Path::new("")), PathBuf::from(""));
    }

    #[test]
    fn the_marker_lies_where_the_window_searches_and_names_the_project_from_there() {
        // The AppImage: the program in usr/bin, the marker one folder up, the packs in game/.
        let linux = place(Target::Linux);
        assert_eq!(linux.in_folder(bundle::MARKER), "game.gamecraft.json");
        assert_eq!(linux.in_folder(bundle::CREDITS), "credits.txt");
        assert_eq!(linux.project("."), "game");
        assert_eq!(
            linux.project("skirmish-night-mod"),
            "game/skirmish-night-mod"
        );
        // The zip: the program beside the marker in game/, the packs under it.
        let windows = place(Target::Windows);
        assert_eq!(
            windows.in_folder(bundle::MARKER),
            "game/game.gamecraft.json"
        );
        assert_eq!(windows.in_folder(bundle::CREDITS), "game/credits.txt");
        assert_eq!(windows.project("."), ".");
        assert_eq!(windows.project("skirmish/project"), "skirmish/project");
        // The page: the marker beside index.html, a world file it names.
        let web = place(Target::Web);
        assert_eq!(web.in_folder(bundle::MARKER), "game.gamecraft.json");
        assert_eq!(web.in_folder(bundle::CREDITS), "credits.txt");
    }

    #[test]
    fn apprun_starts_the_game_and_cli_alone_inspects_it() {
        let game = bundle::Game {
            id: "skirmish".into(),
            name: "Skirmish".into(),
            version: "0.1.0".into(),
        };
        let run = app_run(&game, "skirmish-0.1.0-x86_64.AppImage");
        assert!(run.starts_with("#!/bin/sh\n"), "{run}");
        assert!(
            run.contains("exec \"$here/usr/bin/gamecraft\" \"$@\""),
            "{run}"
        );
        assert!(
            run.contains("set -- info \"$here/${project:-game}\""),
            "{run}"
        );
        assert!(run.contains("\"${1-}\" = cli"), "{run}");
        assert!(
            run.contains("here=\"${APPDIR-$(dirname \"$0\")}\""),
            "{run}"
        );
        assert!(
            run.contains("exec \"$here/usr/bin/gamecraft-cli\" \"$@\""),
            "{run}"
        );
        assert!(
            run.contains("#   ./skirmish-0.1.0-x86_64.AppImage cli COMMAND ..."),
            "{run}"
        );
    }

    // AppRun is a shell script, a program by its permission bits, run beside shell stand-ins
    // for the programs: unix only.
    #[test]
    #[cfg(unix)]
    fn cli_alone_opens_the_project_the_marker_names() {
        // The script runs as the AppImage runs it: beside a marker and two stand-ins for the
        // programs, which write their arguments down.
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("xtask-apprun-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let here = dir.join("AppImage");
        std::fs::create_dir_all(here.join("usr/bin")).unwrap();
        std::fs::write(
            here.join("usr/bin/gamecraft-cli"),
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$PWD/args.txt\"\n",
        )
        .unwrap();
        std::fs::write(
            here.join("usr/bin/gamecraft"),
            "#!/bin/sh\nprintf 'window\\n' > \"$PWD/args.txt\"\n",
        )
        .unwrap();
        for program in ["gamecraft-cli", "gamecraft"] {
            std::fs::set_permissions(
                here.join("usr/bin").join(program),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
        let game = bundle::Game {
            id: "skirmish-night".into(),
            name: "Skirmish at night".into(),
            version: "0.1.0".into(),
        };
        let run = dir.join("AppRun");
        std::fs::write(&run, app_run(&game, "skirmish-night-0.1.0-x86_64.AppImage")).unwrap();
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
        let apprun = |args: &[&str]| {
            // Again while a forked child of another test holds the script busy for a moment
            // (`appimage::output_again_while_busy`).
            let mut command = std::process::Command::new(&run);
            command
                .args(args)
                .env("APPDIR", &here)
                .env("XDG_STATE_HOME", dir.join("state"))
                .current_dir(&dir);
            crate::appimage::output_again_while_busy(&mut command).unwrap()
        };
        let wrote = || std::fs::read_to_string(dir.join("args.txt")).unwrap();

        // A mod's marker: its project lies deeper than the game's own.
        std::fs::write(
            here.join(bundle::MARKER),
            bundle::marker_of_project(&game, "game/skirmish-night-mod", "village"),
        )
        .unwrap();
        let out = apprun(&["cli"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            wrote(),
            format!("info\n{}\n", here.join("game/skirmish-night-mod").display())
        );
        // A game's own marker: the project is `game` itself.
        std::fs::write(
            here.join(bundle::MARKER),
            bundle::marker_of_project(&game, "game", "village"),
        )
        .unwrap();
        let out = apprun(&["cli"]);
        assert!(out.status.success());
        assert_eq!(wrote(), format!("info\n{}\n", here.join("game").display()));
        // A marker that names no project: `game`, as before.
        std::fs::write(here.join(bundle::MARKER), "{\"gamecraft_game\": 1}\n").unwrap();
        let out = apprun(&["cli"]);
        assert!(out.status.success());
        assert_eq!(wrote(), format!("info\n{}\n", here.join("game").display()));
        // With a command, it goes to the CLI as it is; without `cli`, the window starts.
        let out = apprun(&["cli", "asset.credits"]);
        assert!(out.status.success());
        assert_eq!(wrote(), "asset.credits\n");
        let out = apprun(&[]);
        assert!(out.status.success());
        assert_eq!(wrote(), "window\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_windows_program_is_known_by_its_header() {
        let dir = std::env::temp_dir().join(format!("xtask-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut pe = vec![b'M', b'Z'];
        pe.extend_from_slice(&[0u8; 0x3a]);
        pe.extend_from_slice(&0x80u32.to_le_bytes());
        pe.extend_from_slice(&[0u8; 0x80 - 0x40]);
        pe.extend_from_slice(b"PE\0\0");
        pe.extend_from_slice(&[0x64, 0x86]);
        let path = dir.join("gamecraft.exe");
        std::fs::write(&path, &pe).unwrap();
        let triple = windows_target(cfg!(windows));
        assert_eq!(windows_program(&path, triple).unwrap(), pe);
        let short = dir.join("short.exe");
        std::fs::write(&short, b"MZ").unwrap();
        for bad in [short.clone(), dir.join("missing.exe"), dir.join("elf.exe")] {
            std::fs::write(dir.join("elf.exe"), b"\x7fELF\x02\x01\x01\0").unwrap();
            let e = windows_program(&bad, triple).unwrap_err();
            assert!(e.contains(&bad.display().to_string()), "{e}");
            assert!(
                e.contains(&format!(
                    "built for {triple}: `cargo {} -p gamecraft`",
                    windows_build(triple).join(" ")
                )),
                "{e}"
            );
        }
        pe[0] = b'Z';
        std::fs::write(&path, &pe).unwrap();
        assert!(
            windows_program(&path, triple)
                .unwrap_err()
                .contains("not a 64-bit Windows program")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The window of a Windows export is built for the toolchain of the machine when that is
    /// Windows (the release workflow's `build-windows` job, on a Windows runner with the
    /// linker of Visual Studio's build tools), and cross-built with mingw-w64 elsewhere; it
    /// is read where that build puts it, and the error names that target.
    #[test]
    fn the_windows_export_builds_for_the_host_toolchain_on_windows_and_cross_builds_elsewhere() {
        assert_eq!(
            windows_target(true),
            "x86_64-pc-windows-msvc",
            "on Windows the host's toolchain"
        );
        assert_eq!(
            windows_target(false),
            "x86_64-pc-windows-gnu",
            "elsewhere a cross-build"
        );
        // On Windows the window is the host's own build, beside the CLI, for the host's
        // toolchain; elsewhere it is the cross-build's, named by its target.
        assert_eq!(
            windows_build(WINDOWS_TARGETS[1]),
            ["build", "--locked", "--release", "-p", "gamecraft"]
        );
        assert_eq!(
            windows_exe(Path::new("/w/target"), true),
            PathBuf::from("/w/target/release/gamecraft.exe")
        );
        assert_eq!(
            windows_build(WINDOWS_TARGETS[0]),
            [
                "build",
                "--locked",
                "--release",
                "--target",
                "x86_64-pc-windows-gnu",
                "-p",
                "gamecraft"
            ]
        );
        assert_eq!(
            windows_exe(Path::new("/w/target"), false),
            PathBuf::from("/w/target/x86_64-pc-windows-gnu/release/gamecraft.exe")
        );
        // The error of a missing or foreign program names the build of the host's target.
        let here = windows_target(cfg!(windows));
        let e = windows_program(Path::new("/nope/gamecraft.exe"), here).unwrap_err();
        assert!(e.contains(&format!("built for {here}: `cargo ")), "{e}");
        // What is missing is said for the target that was asked for.
        assert!(windows_needs("x86_64-pc-windows-msvc").contains("Visual Studio"));
        assert!(windows_needs("x86_64-pc-windows-gnu").contains("mingw64-gcc"));
        assert!(
            windows_needs(windows_target(cfg!(windows))).contains(if cfg!(windows) {
                "Visual Studio"
            } else {
                "mingw64-gcc"
            })
        );
    }

    #[test]
    fn the_icon_is_the_pack_s_or_the_engine_s() {
        let none: Value = serde_json::from_str("{}").unwrap();
        assert_eq!(icon(Path::new("."), &none).unwrap(), crate::appimage::ICON);
        let dir = std::env::temp_dir().join(format!("xtask-export-icon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let png: Value = serde_json::from_str(r#"{"icon": "assets/icon.png"}"#).unwrap();
        let e = icon(&dir, &png).unwrap_err();
        assert!(e.contains("assets/icon.png"), "{e}");
        std::fs::write(dir.join("assets/icon.png"), b"\x89PNG\r\n\x1a\nIHDR").unwrap();
        assert_eq!(icon(&dir, &png).unwrap(), b"\x89PNG\r\n\x1a\nIHDR");
        std::fs::write(dir.join("assets/icon.png"), b"GIF89a").unwrap();
        let e = icon(&dir, &png).unwrap_err();
        assert!(e.contains("not a PNG"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
