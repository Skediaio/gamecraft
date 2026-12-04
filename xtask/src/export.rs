//! `cargo xtask export --project <dir> --world <id> --target <web|linux|windows> --out <dir>`:
//! a game made with GameCraft as something a player opens (`docs/releasing.md`, *Exporting a
//! game*).
//!
//! Every export is the same bundle of files ([`bundle::Tree`]): a marker that names the game
//! (`game.gamecraft.json`, which the window reads when it starts without a world), the credits
//! of its assets, and the game itself: natively the project's packs in load order, each
//! folder where it was relative to the others, with only the files the world uses; for the
//! Web the world as one file with its assets and its ground, which the page in a browser
//! opens. The engine is asked through `gamecraft-cli` ([`engine`]) before anything is copied
//! (`project.open`, the checks of a project open, `asset.credits`, `project.export`) and
//! after the bundle is written (opened again, and its world compared with the project's).
//! Then the target wraps the tree: a static folder, an AppImage (`appimage`) or a zip
//! ([`zip`]), each from the same sorted files with fixed times, so the same project gives the
//! same bytes.

mod bundle;
mod engine;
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
                  [--no-build]
  --project <dir>   the game's project folder (a pack.json): its dependencies are read where
                    project.open reads them, beside it and in its packs/
  --world <id>      the world the game opens; left out: the project's first
  --target <t>      web: a static folder; linux: an AppImage; windows: a zip with gamecraft.exe
  --out <dir>       a new or empty folder that receives the export (web: the folder itself)
  --no-build        use the binaries that are built; by default the release binaries the
                    target needs are built first (`cargo build --locked --release`)

Needs the wasm target and the wasm-bindgen CLI 0.2.130 for web, and for linux what
`cargo xtask appimage` needs (docs/development.md, The AppImage); for windows the target
x86_64-pc-windows-gnu and a linker for it.";

/// The targets of an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Web,
    Linux,
    Windows,
}

impl Target {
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
    /// The folder that receives the export, as given.
    pub out: String,
    /// Whether the binaries are built first.
    pub build: bool,
}

/// The command line of `export`.
pub fn main<I: IntoIterator<Item = String>>(args: I) -> Result<(), String> {
    let mut project = None;
    let mut world = None;
    let mut target = None;
    let mut out = None;
    let mut build = true;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--project" => project = Some(argument(&mut args, "--project")?),
            "--world" => world = Some(argument(&mut args, "--world")?),
            "--target" => target = Some(argument(&mut args, "--target")?),
            "--out" => out = Some(argument(&mut args, "--out")?),
            "--no-build" => build = false,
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
    let options = Options {
        project: project.ok_or_else(|| {
            format!("{USAGE}\nthe project is missing, as in `--project examples/skirmish/project`")
        })?,
        world: match world {
            None => None,
            Some(world) => Some(check_world(&world)?),
        },
        target: Target::parse(
            &target
                .ok_or_else(|| format!("{USAGE}\nthe target is missing, as in `--target linux`"))?,
        )?,
        out: out.ok_or_else(|| {
            format!("{USAGE}\nthe output folder is missing, as in `--out dist/skirmish`")
        })?,
        build,
    };
    run(&options)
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

/// The export of `options`.
fn run(options: &Options) -> Result<(), String> {
    let (project, read_root) = project_dir(&options.project)?;
    let out = out_dir(&options.out, &project)?;
    let cargo = crate::cargo();
    let target = crate::wasm_hash::target_dir(&cargo)?;
    if options.build {
        build(&cargo, options.target)?;
    }
    let engine = engine::Engine::find(&target, "release")?;
    let scratch = crate::appimage::Scratch::new(&target, "export")?;
    let result = export(
        options,
        &project,
        &read_root,
        &out,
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
    let path = normalized(&crate::appimage::absolute(Path::new(given))?);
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

/// `path` without `.` and `..` components, lexically (a `..` of the root is the root), so a
/// folder is compared with another by its components and not by its spelling.
fn normalized(path: &Path) -> PathBuf {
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

/// Builds what the target needs, in release: the CLI for every target, the window for linux,
/// the window for Windows; the page builds its own wasm (`web::bind`).
fn build(cargo: &str, target: Target) -> Result<(), String> {
    let mut args = vec!["build", "--locked", "--release", "-p", "gamecraft-cli"];
    if target == Target::Linux {
        args.extend(["-p", "gamecraft"]);
    }
    println!("== export: {}", args.join(" "));
    cargo_run(cargo, &args)?;
    if target == Target::Windows {
        let args = [
            "build",
            "--locked",
            "--release",
            "--target",
            "x86_64-pc-windows-gnu",
            "-p",
            "gamecraft",
        ];
        println!("== export: {}", args.join(" "));
        cargo_run(cargo, &args).map_err(|e| {
            format!(
                "{e} The Windows export cross-builds the window for x86_64-pc-windows-gnu: \
                 install the target (`rustup target add x86_64-pc-windows-gnu`) and its linker \
                 (`sudo apt install gcc-mingw-w64-x86-64` on Debian and Ubuntu, \
                 `sudo dnf install mingw64-gcc` on Fedora)."
            )
        })?;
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

/// The whole export, in the scratch folder `scratch` of the target directory.
fn export(
    options: &Options,
    project: &Path,
    read_root: &Path,
    out: &Path,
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

    // One conversation: the project is opened and checked as project.open does, the credits
    // are taken, the document is exported for the check, and for the Web the world file with
    // its assets and its ground (`world.gamecraft`, renamed to the world's name below).
    println!("== export: the project is opened and checked as project.open does");
    let mut open = json!({"path": project.display().to_string()});
    if let (Some(world), Some(map)) = (&options.world, open.as_object_mut()) {
        map.insert("world".into(), json!(world));
    }
    let mut asked: Vec<(&str, Value)> = vec![
        ("project.open", open),
        ("asset.credits", json!({})),
        (
            "project.export",
            json!({"path": engine_out.join(SOURCE).display().to_string(), "overwrite": true}),
        ),
    ];
    if options.target == Target::Web {
        asked.push((
            "project.export",
            json!({"path": engine_out.join(WORLD).display().to_string(), "overwrite": true, "with_assets": true}),
        ));
    }
    let answers = cli.ask(read_root, &engine_out, &asked)?;
    let opened = answers.first().cloned().unwrap_or(Value::Null);
    let world = engine::text_of(&opened, "project.open", "world")?;
    let credits = answers.get(1).cloned().unwrap_or(Value::Null);
    let source_text = std::fs::read(engine_out.join(SOURCE))
        .map_err(|e| format!("project.export wrote no document to read: {e}"))?;

    // The packs, as the export walks them and as the engine loaded them.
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
            let exported = answers.get(3).cloned().unwrap_or(Value::Null);
            if let Some(missing) = exported.get("missing").and_then(Value::as_array)
                && !missing.is_empty()
            {
                return Err(format!(
                    "the world `{world}` shows models no pack of the project has ({missing:?}); \
                     the page would draw them as stand-ins"
                ));
            }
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
            tree.insert(
                marker_path.clone(),
                bundle::marker_of_file(&game, &world_file),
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
    let others: Vec<&Value> = credits
        .get("other")
        .and_then(Value::as_array)
        .map(|list| list.iter().collect())
        .unwrap_or_default();
    tree.insert(
        credits_path,
        bundle::credits(
            &game,
            &pack_credits,
            credits.get("text").and_then(Value::as_str).unwrap_or(""),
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
        &Source {
            opened,
            text: source_text,
        },
    )?;

    // The target wraps the same files.
    match options.target {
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
            let bytes = crate::appimage::pack(target, &binaries, &desktop, &output, &game.version)?;
            println!("export: {} ({} MB)", output.display(), megabytes(bytes));
        }
        Target::Windows => {
            let exe = target
                .join("x86_64-pc-windows-gnu")
                .join("release")
                .join("gamecraft.exe");
            let program = windows_program(&exe)?;
            let output = out.join(format!(
                "{}-{}-windows.zip",
                game.stem(),
                crate::appimage::ARCH
            ));
            refuse_existing(&output)?;
            // One folder in the zip: the program beside the marker (`bundled::beside_program`).
            let mut entries = vec![zip::Entry {
                name: format!("{}/gamecraft.exe", bundle::GAME_DIR),
                data: program,
            }];
            entries.extend(tree.entries());
            zip::write(&entries, &output)?;
            let bytes = std::fs::metadata(&output)
                .map_err(|e| format!("Could not read `{}`: {e}.", output.display()))?
                .len();
            println!("export: {} ({} MB)", output.display(), megabytes(bytes));
        }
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
/// `usr/bin`); `cli` runs the command line, and `cli` alone inspects the game's world (the
/// project's folder is the marker's, `game`).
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
  if [ $# -eq 0 ]; then set -- info \"$here/{game}\"; fi
  exec \"$here/usr/bin/gamecraft-cli\" \"$@\"
fi
exec \"$here/usr/bin/gamecraft\" \"$@\"
",
        name = game.name,
        file = file,
        game = bundle::GAME_DIR,
    )
}

/// Whether `path` is a 64-bit Windows program: `MZ`, then the PE signature and the machine
/// `0x8664`. The error says what to build.
fn windows_program(path: &Path) -> Result<Vec<u8>, String> {
    let not = |why: &str| {
        format!(
            "`{}` is not a 64-bit Windows program ({why}). The Windows export holds the window \
             built for x86_64-pc-windows-gnu: `cargo build --locked --release --target \
             x86_64-pc-windows-gnu -p gamecraft` in this workspace.",
            path.display()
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

/// What the engine said of the project itself, to compare the bundle with.
struct Source {
    /// `project.open`'s answer.
    opened: Value,
    /// The project's document, as `project.export` wrote it.
    text: Vec<u8>,
}

/// Opens the bundle again with the engine and compares its world with the project's: the
/// packs, the world, the entity count, and the document byte for byte.
fn check(
    options: &Options,
    world: &str,
    bundled: &Path,
    marker: &str,
    cli: &engine::Engine,
    engine_out: &Path,
    source: &Source,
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
            let asked: Vec<(&str, Value)> = vec![
                (
                    "project.open",
                    json!({"path": project.display().to_string(), "world": world}),
                ),
                (
                    "project.export",
                    json!({"path": engine_out.join("bundled.gamecraft").display().to_string(), "overwrite": true}),
                ),
            ];
            let answers = cli.ask(read_root, engine_out, &asked)?;
            let again = answers.first().cloned().unwrap_or(Value::Null);
            let (a, b) = (fields(opened)?, fields(&again)?);
            if a != b {
                return Err(format!(
                    "the bundled game is not the project: the project opened as {a:?} and the \
                     bundle as {b:?}; nothing was exported"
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
            let asked: Vec<(&str, Value)> =
                vec![("file.open", json!({"path": file.display().to_string()}))];
            let answers = cli.ask(bundled, engine_out, &asked)?;
            let again = answers.first().cloned().unwrap_or(Value::Null);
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
            if again
                .get("pack")
                .and_then(|p| p.get("found"))
                .and_then(Value::as_str)
                != Some("beside")
            {
                return Err(format!(
                    "the exported world file does not find its assets beside it: {}",
                    again.get("pack").cloned().unwrap_or(Value::Null)
                ));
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
    use super::*;

    fn cli(args: &[&str]) -> Result<Options, String> {
        let mut options = None;
        let parsed = (|| {
            let mut project = None;
            let mut world = None;
            let mut target = None;
            let mut out = None;
            let mut build = true;
            let mut args = args.iter().map(|arg| (*arg).to_string());
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--project" => project = Some(argument(&mut args, "--project")?),
                    "--world" => world = Some(argument(&mut args, "--world")?),
                    "--target" => target = Some(Target::parse(&argument(&mut args, "--target")?)?),
                    "--out" => out = Some(argument(&mut args, "--out")?),
                    "--no-build" => build = false,
                    other if other.starts_with('-') => {
                        return Err(format!("unknown option `{other}`"));
                    }
                    other => return Err(format!("`{other}` is neither an option nor its value")),
                }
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
            })
        );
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
        assert!(run.contains("set -- info \"$here/game\""), "{run}");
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
        assert_eq!(windows_program(&path).unwrap(), pe);
        let short = dir.join("short.exe");
        std::fs::write(&short, b"MZ").unwrap();
        for bad in [short.clone(), dir.join("missing.exe"), dir.join("elf.exe")] {
            std::fs::write(dir.join("elf.exe"), b"\x7fELF\x02\x01\x01\0").unwrap();
            let e = windows_program(&bad).unwrap_err();
            assert!(e.contains(&bad.display().to_string()), "{e}");
            assert!(e.contains("x86_64-pc-windows-gnu"), "{e}");
        }
        pe[0] = b'Z';
        std::fs::write(&path, &pe).unwrap();
        assert!(
            windows_program(&path)
                .unwrap_err()
                .contains("not a 64-bit Windows program")
        );
        let _ = std::fs::remove_dir_all(&dir);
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
