//! `cargo xtask gpu-tests --shard N/M [--dry-run] [-- <test harness args>]`: the integration
//! test binaries that draw pictures, split over M shards, and the rest of the workspace's tests
//! without them (`cargo xtask ci --no-gpu-tests`).
//!
//! The pictures run on a software Vulkan adapter and are nearly all of the time of the gate, so
//! CI runs them as parallel jobs (docs/releasing.md). The two lists below decide where every
//! integration test file runs: [`GPU`] or [`CPU`]. A unit test fails for a test file under the
//! three packages' `tests/` directories that is in neither list (or in both), so a new test is
//! never silently skipped: every test binary runs in exactly one place.

use crate::{cargo, run_cargo};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A package with integration tests, as cargo names it, and what its unit tests are made of.
struct Package {
    name: &'static str,
    dir: &'static str,
    has_lib: bool,
    has_bins: bool,
}

const PACKAGES: [Package; 3] = [
    Package {
        name: "gamecraft-render",
        dir: "crates/gamecraft-render",
        has_lib: true,
        has_bins: false,
    },
    Package {
        name: "gamecraft",
        dir: "apps/gamecraft",
        has_lib: true,
        has_bins: true,
    },
    Package {
        name: "gamecraft-cli",
        dir: "apps/gamecraft-cli",
        has_lib: false,
        has_bins: true,
    },
];

/// An integration test file that creates a renderer or a wgpu adapter (it honours
/// `GAMECRAFT_REQUIRE_GPU`), and its weight: the seconds its tests take on a typical hosted
/// runner ([`GPU`]).
#[derive(Debug)]
struct Gpu {
    package: &'static str,
    file: &'static str,
    weight: u32,
}

const fn gpu(package: &'static str, file: &'static str, weight: u32) -> Gpu {
    Gpu {
        package,
        file,
        weight,
    }
}

/// The GPU-heavy test files with their weight: the seconds the binary's tests take on a typical
/// hosted runner with the GPU job's two test threads. The weights are the `finished in Ns`
/// times from the v0.1.0-showcase.25 release gate (GitHub run 47282058141, 2026-12-04),
/// rounded to the nearest second. Hosted runners differ in speed, so a weight balances rather
/// than precisely predicting a job: before its first binary a shard
/// builds its packages' test binaries, 4 to 10 minutes per package on a clean checkout. A new
/// file that draws goes here with the seconds its first gate reports, until then those of a
/// comparable file.
const GPU: &[Gpu] = &[
    gpu("gamecraft-render", "animation", 309),
    gpu("gamecraft-render", "attachment_lod", 164),
    gpu("gamecraft-render", "attachments", 476),
    gpu("gamecraft-render", "cables", 81),
    gpu("gamecraft-render", "cameras", 50),
    gpu("gamecraft-render", "clips", 123),
    gpu("gamecraft-render", "colliders", 187),
    gpu("gamecraft-render", "decals", 668),
    gpu("gamecraft-render", "depth", 516),
    gpu("gamecraft-render", "echo", 40),
    gpu("gamecraft-render", "emissive", 55),
    gpu("gamecraft-render", "far_cache", 263),
    gpu("gamecraft-render", "far_cells", 118),
    gpu("gamecraft-render", "far_cells_bench", 0),
    gpu("gamecraft-render", "far_items", 29),
    gpu("gamecraft-render", "far_shadows", 46),
    gpu("gamecraft-render", "flashlight", 38),
    gpu("gamecraft-render", "first_person_arms", 60),
    gpu("gamecraft-render", "fp_loose", 259),
    gpu("gamecraft-render", "foot_ik", 310),
    gpu("gamecraft-render", "glow", 40),
    gpu("gamecraft-render", "gpu", 609),
    gpu("gamecraft-render", "ground_bounce", 155),
    gpu("gamecraft-render", "held", 488),
    gpu("gamecraft-render", "held_item", 94),
    gpu("gamecraft-render", "held_view", 292),
    gpu("gamecraft-render", "horizon_blocks", 128),
    gpu("gamecraft-render", "impact_marks", 297),
    gpu("gamecraft-render", "import", 110),
    gpu("gamecraft-render", "lamp_metering", 39),
    gpu("gamecraft-render", "lod", 749),
    gpu("gamecraft-render", "lod_twins", 64),
    gpu("gamecraft-render", "map", 312),
    gpu("gamecraft-render", "map_tiles", 86),
    gpu("gamecraft-render", "map_vector", 105),
    gpu("gamecraft-render", "models", 242),
    gpu("gamecraft-render", "night", 71),
    gpu("gamecraft-render", "orientation", 98),
    gpu("gamecraft-render", "parts", 226),
    gpu("gamecraft-render", "pose_gear", 2026),
    gpu("gamecraft-render", "reticle", 59),
    gpu("gamecraft-render", "rig_check", 10),
    gpu("gamecraft-render", "shadow_in_the_air", 47),
    gpu("gamecraft-render", "skinned", 1403),
    gpu("gamecraft-render", "skinned_lod", 499),
    gpu("gamecraft-render", "slots", 345),
    gpu("gamecraft-render", "stowed_items", 48),
    gpu("gamecraft-render", "sync_cost", 25),
    gpu("gamecraft-render", "top_round", 40),
    gpu("gamecraft-render", "tracers", 213),
    gpu("gamecraft-render", "vault_picture", 30),
    gpu("gamecraft-render", "water", 44),
    gpu("gamecraft-render", "weapon_states", 120),
    gpu("gamecraft-render", "wheels", 250),
    gpu("gamecraft", "far_levels", 55),
    gpu("gamecraft", "frame_bench", 0),
    gpu("gamecraft", "gm_pictures", 39),
    gpu("gamecraft", "offscreen", 250),
    gpu("gamecraft-cli", "attachment_textures", 63),
    gpu("gamecraft-cli", "courier_pictures", 120),
    gpu("gamecraft-cli", "debug_draw", 25),
    gpu("gamecraft-cli", "gpu", 310),
    gpu("gamecraft-cli", "geodata_picture", 20),
    gpu("gamecraft-cli", "guide", 47),
    gpu("gamecraft-cli", "reimport", 74),
    gpu("gamecraft-cli", "skyllop_pictures", 25),
    gpu("gamecraft-cli", "sights", 60),
    gpu("gamecraft-cli", "stackfall_pictures", 20),
    gpu("gamecraft-cli", "tumble_pictures", 20),
    gpu("gamecraft-cli", "world_file_pack", 84),
];

pub fn nextest_filter() -> String {
    GPU.iter()
        .map(|g| format!("binary_id(={}::{})", g.package, g.file))
        .collect::<Vec<_>>()
        .join(" | ")
}

fn select_gpu(args: impl Iterator<Item = String>) -> Result<Vec<&'static Gpu>, String> {
    let usage = "usage: cargo xtask ci-gpu [--only <binary>...]";
    let mut only = Vec::new();
    let mut accepting_names = false;
    for arg in args {
        if arg == "--only" {
            if accepting_names {
                return Err(format!("Missing binary after --only. {usage}"));
            }
            accepting_names = true;
        } else if arg.starts_with('-') || (!accepting_names && only.is_empty()) {
            return Err(format!("Unknown argument `{arg}`. {usage}"));
        } else {
            accepting_names = false;
            only.push(arg);
        }
    }
    if accepting_names {
        return Err(format!("Missing binary after --only. {usage}"));
    }
    if only.is_empty() {
        return Ok(GPU.iter().collect());
    }
    for name in &only {
        if !GPU
            .iter()
            .any(|g| name == g.file || *name == format!("{}::{}", g.package, g.file))
        {
            let valid = GPU
                .iter()
                .map(|g| format!("{}::{}", g.package, g.file))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Unknown GPU binary `{name}`. Valid names: {valid}. {usage}"
            ));
        }
    }
    Ok(GPU
        .iter()
        .filter(|g| {
            only.iter()
                .any(|name| name == g.file || *name == format!("{}::{}", g.package, g.file))
        })
        .collect())
}

pub fn ci_gpu(args: impl Iterator<Item = String>) -> Result<(), String> {
    let selected = select_gpu(args)?;
    run_gpu(&selected, &[]).map_err(|e| format!("ci-gpu failed.\n{e}"))
}

/// The test files that need no GPU, as (package, file): they run with the rest of the tests.
const CPU: &[(&str, &str)] = &[
    ("gamecraft-render", "base_body"),
    ("gamecraft-render", "graphs"),
    ("gamecraft-render", "locomotion"),
    ("gamecraft-render", "locomotion_equiv"),
    ("gamecraft-render", "roads"),
    ("gamecraft-render", "stance_pose"),
    ("gamecraft-render", "weapon_hold"),
    ("gamecraft", "control_socket"),
    ("gamecraft", "gm"),
    ("gamecraft", "held"),
    ("gamecraft", "held_view"),
    ("gamecraft", "obstruct"),
    ("gamecraft-cli", "bake"),
    ("gamecraft-cli", "bake_terrain"),
    ("gamecraft-cli", "bridge"),
    ("gamecraft-cli", "cli"),
    ("gamecraft-cli", "expressions"),
    ("gamecraft-cli", "game_master"),
    ("gamecraft-cli", "geodata"),
    ("gamecraft-cli", "ground"),
    ("gamecraft-cli", "journal"),
    ("gamecraft-cli", "m0_scenario"),
    ("gamecraft-cli", "m2_done"),
    ("gamecraft-cli", "projects"),
    ("gamecraft-cli", "prototypes"),
    ("gamecraft-cli", "terrain"),
    ("gamecraft-cli", "tumble"),
    ("gamecraft-cli", "world_file_heightmap"),
];

/// The GPU files split over `count` shards: heaviest first, each to the lightest shard so far
/// (the first on a tie), so the same lists come out every time.
fn shards(count: usize) -> Vec<Vec<&'static Gpu>> {
    let mut sorted: Vec<&Gpu> = GPU.iter().collect();
    sorted.sort_by(|a, b| {
        b.weight
            .cmp(&a.weight)
            .then(a.package.cmp(b.package))
            .then(a.file.cmp(b.file))
    });
    let mut result: Vec<Vec<&Gpu>> = vec![Vec::new(); count];
    for item in sorted {
        let lightest = result
            .iter()
            .enumerate()
            .min_by_key(|(index, shard)| (shard.iter().map(|g| g.weight).sum::<u32>(), *index))
            .map(|(index, _)| index);
        if let Some(shard) = lightest.and_then(|index| result.get_mut(index)) {
            shard.push(item);
        }
    }
    for shard in &mut result {
        shard.sort_by(|a, b| a.package.cmp(b.package).then(a.file.cmp(b.file)));
    }
    result
}

/// `N/M` with 1 <= N <= M.
fn parse_shard(text: &str) -> Result<(usize, usize), String> {
    let usage = format!("`--shard {text}` is not N/M with 1 <= N <= M (for example 2/4).");
    let (n, m) = text.split_once('/').ok_or_else(|| usage.clone())?;
    let n: usize = n.parse().map_err(|_| usage.clone())?;
    let m: usize = m.parse().map_err(|_| usage.clone())?;
    if n == 0 || n > m {
        return Err(usage);
    }
    Ok((n, m))
}

struct Options {
    shard: (usize, usize),
    dry_run: bool,
    prebuilt: Option<PathBuf>,
    harness: Vec<String>,
}

fn parse_options(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let usage = "usage: cargo xtask gpu-tests --shard N/M [--dry-run] [--prebuilt <dir>] [-- <test harness args>]";
    let mut shard = None;
    let mut dry_run = false;
    let mut prebuilt = None;
    let mut harness: Vec<String> = Vec::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--shard" => shard = Some(args.next().ok_or_else(|| usage.to_owned())?),
            "--dry-run" => dry_run = true,
            "--prebuilt" => {
                let dir = args
                    .next()
                    .filter(|s| !s.starts_with('-'))
                    .ok_or_else(|| usage.to_owned())?;
                let path = PathBuf::from(dir);
                if !path.is_dir() {
                    return Err(format!(
                        "Prebuilt directory `{}` does not exist. {usage}",
                        path.display()
                    ));
                }
                prebuilt = Some(
                    path.canonicalize()
                        .map_err(|e| format!("Cannot resolve prebuilt directory: {e}"))?,
                );
            }
            "--" => {
                harness.extend(args.by_ref());
            }
            _ => return Err(format!("Unknown argument `{arg}`. {usage}")),
        }
    }
    let shard = shard.ok_or_else(|| usage.to_owned())?;
    Ok(Options {
        shard: parse_shard(&shard)?,
        dry_run,
        prebuilt,
        harness,
    })
}

/// `cargo xtask gpu-tests --shard N/M [--dry-run] [--prebuilt <dir>] [-- <harness args>]`.
pub fn main(args: impl Iterator<Item = String>) -> Result<(), String> {
    let options = parse_options(args)?;
    let (n, m) = options.shard;
    let all = shards(m);
    let mine = all.get(n - 1).cloned().unwrap_or_default();
    print!("{}", shard_plan(&all, n, m, options.dry_run));
    if options.dry_run {
        return Ok(());
    }
    let result = if let Some(dir) = options.prebuilt {
        run_prebuilt(&mine, &options.harness, &dir)
    } else {
        run_gpu(&mine, &options.harness)
    };
    result.map_err(|e| format!("gpu-tests: shard {n}/{m} failed.\n{e}"))
}

fn shard_plan(all: &[Vec<&Gpu>], n: usize, m: usize, dry_run: bool) -> String {
    let mine = all.get(n - 1).map_or(&[][..], Vec::as_slice);
    let seconds: u32 = mine.iter().map(|g| g.weight).sum();
    let mut output = format!(
        "gpu-tests: shard {n}/{m}, {} test binaries, expected {seconds} s of tests (about {} min)\n",
        mine.len(),
        seconds.div_ceil(60)
    );
    for g in mine {
        output.push_str(&format!("  {}::{} ({} s)\n", g.package, g.file, g.weight));
    }
    if dry_run {
        let plan: Vec<String> = all
            .iter()
            .enumerate()
            .map(|(index, shard)| {
                let seconds: u32 = shard.iter().map(|g| g.weight).sum();
                format!("{}: {seconds} s", index + 1)
            })
            .collect();
        output.push_str(&format!(
            "gpu-tests: the plan for {m} shards: {}\n",
            plan.join(", ")
        ));
    }
    output
}

fn package_dir(name: &str) -> Result<&'static str, String> {
    PACKAGES
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.dir)
        .ok_or_else(|| format!("Unknown GPU package `{name}`."))
}

fn workspace() -> Result<PathBuf, String> {
    std::env::current_dir().map_err(|e| format!("Cannot find the workspace directory: {e}"))
}

fn binary_path(dir: &Path, g: &Gpu) -> PathBuf {
    dir.join("tests").join(g.package).join(g.file)
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let parent = to
        .parent()
        .ok_or_else(|| format!("Invalid path `{}`.", to.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Cannot create `{}`: {e}", parent.display()))?;
    std::fs::copy(from, to).map_err(|e| {
        format!(
            "Cannot copy `{}` to `{}`: {e}",
            from.display(),
            to.display()
        )
    })?;
    Ok(())
}

/// Compile the GPU list once. Cargo's JSON identifies the exact hashed executables.
pub fn build(args: impl Iterator<Item = String>) -> Result<(), String> {
    let args: Vec<_> = args.collect();
    let [dir] = args.as_slice() else {
        return Err("usage: cargo xtask gpu-build <empty-dir>".to_owned());
    };
    let dir = Path::new(dir);
    if dir.exists() {
        return Err(format!(
            "Build directory `{}` already exists; choose a new directory.",
            dir.display()
        ));
    }
    let root = workspace()?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create `{}`: {e}", dir.display()))?;
    std::fs::write(dir.join("workspace"), root.to_string_lossy().as_bytes())
        .map_err(|e| format!("Cannot write workspace path: {e}"))?;
    copy_file(
        &std::env::current_exe().map_err(|e| format!("Cannot find xtask: {e}"))?,
        &dir.join("xtask"),
    )?;
    for package in &PACKAGES {
        let mut command = Command::new(cargo());
        command.args([
            "test",
            "-p",
            package.name,
            "--no-run",
            "--message-format=json",
        ]);
        for g in GPU.iter().filter(|g| g.package == package.name) {
            command.args(["--test", g.file]);
        }
        let mut child = command
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start cargo for {}: {e}", package.name))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Cannot read cargo output.".to_owned())?;
        for line in BufReader::new(stdout).lines() {
            let line = line.map_err(|e| format!("Cannot read cargo output: {e}"))?;
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if value.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact")
            {
                continue;
            }
            let (Some(name), Some(exe)) = (
                value
                    .get("target")
                    .and_then(|v| v.get("name"))
                    .and_then(serde_json::Value::as_str),
                value.get("executable").and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            let kinds = value
                .get("target")
                .and_then(|v| v.get("kind"))
                .and_then(serde_json::Value::as_array);
            if kinds.is_some_and(|k| k.iter().any(|v| v == "test")) {
                if let Some(g) = GPU
                    .iter()
                    .find(|g| g.package == package.name && g.file == name)
                {
                    copy_file(Path::new(exe), &binary_path(dir, g))?;
                }
            } else if kinds.is_some_and(|k| k.iter().any(|v| v == "bin"))
                && value
                    .get("profile")
                    .and_then(|v| v.get("test"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(false)
            {
                let path = Path::new(exe);
                let relative = path.strip_prefix(&root).map_err(|_| format!("Executable `{exe}` is outside the workspace; use a target directory within it."))?;
                copy_file(path, &dir.join("support").join(relative))?;
            }
        }
        let status = child
            .wait()
            .map_err(|e| format!("Cannot wait for cargo: {e}"))?;
        if !status.success() {
            return Err(format!(
                "Building GPU tests for {} failed ({status}).",
                package.name
            ));
        }
    }
    for g in GPU {
        require_binary(dir, g)?;
    }
    Ok(())
}

fn require_binary(dir: &Path, g: &Gpu) -> Result<PathBuf, String> {
    let path = binary_path(dir, g);
    if !path.is_file() {
        return Err(format!(
            "Missing prebuilt GPU binary `{}::{}` at `{}`.",
            g.package,
            g.file,
            path.display()
        ));
    }
    Ok(path)
}

fn restore_support(dir: &Path, root: &Path, relative: &Path) -> Result<(), String> {
    let source = dir.join("support").join(relative);
    if !source.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(&source)
        .map_err(|e| format!("Cannot read `{}`: {e}", source.display()))?
    {
        let entry = entry.map_err(|e| format!("Cannot read support entry: {e}"))?;
        let path = relative.join(entry.file_name());
        if entry
            .file_type()
            .map_err(|e| format!("Cannot inspect support entry: {e}"))?
            .is_dir()
        {
            restore_support(dir, root, &path)?;
        } else {
            copy_file(&entry.path(), &root.join(path))?;
        }
    }
    Ok(())
}

fn run_prebuilt(mine: &[&Gpu], harness: &[String], dir: &Path) -> Result<(), String> {
    let binaries = mine
        .iter()
        .map(|g| require_binary(dir, g))
        .collect::<Result<Vec<_>, _>>()?;
    let root = workspace()?;
    let recorded = std::fs::read_to_string(dir.join("workspace"))
        .map_err(|e| format!("Cannot read prebuilt workspace: {e}"))?;
    if Path::new(&recorded) != root {
        return Err(format!(
            "Prebuilt binaries require workspace `{recorded}`, not `{}`.",
            root.display()
        ));
    }
    restore_support(dir, &root, Path::new(""))?;
    let mut failed = Vec::new();
    for (g, binary) in mine.iter().zip(binaries) {
        let manifest = root.join(package_dir(g.package)?);
        println!("Running {}::{}", g.package, g.file);
        let status = Command::new(binary)
            .args(harness)
            .current_dir(&manifest)
            .env("CARGO_MANIFEST_DIR", &manifest)
            .status();
        match status {
            Ok(status) if status.success() => {}
            Ok(status) => failed.push(format!("{}::{} failed ({status}).", g.package, g.file)),
            Err(e) => failed.push(format!("Cannot run {}::{}: {e}", g.package, g.file)),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

fn run_gpu(mine: &[&Gpu], harness: &[String]) -> Result<(), String> {
    // One cargo run per package; every package runs even when an earlier one failed.
    let mut failed = Vec::new();
    for package in &PACKAGES {
        let files: Vec<&str> = mine
            .iter()
            .filter(|g| g.package == package.name)
            .map(|g| g.file)
            .collect();
        if files.is_empty() {
            continue;
        }
        let mut cargo = vec!["test", "-p", package.name, "--no-fail-fast"];
        for file in files {
            cargo.push("--test");
            cargo.push(file);
        }
        if !harness.is_empty() {
            cargo.push("--");
            cargo.extend(harness.iter().map(String::as_str));
        }
        if let Err(e) = run_cargo(&cargo) {
            failed.push(e);
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

/// The tests of `cargo test --workspace` without the [`GPU`] binaries: every other package
/// whole, then the unit tests, the CPU-only test files and the doc tests of the three packages
/// that have GPU files.
pub fn run_without_gpu() -> Result<(), String> {
    // The debug CLI first: the tests of xtask open the example games with the engine, as an
    // export does before it copies anything (`export::list`), and the packages' tests below
    // build the same binary for their integration tests anyway.
    run_cargo(&["build", "--locked", "-p", "gamecraft-cli"])?;
    let mut workspace = vec!["test", "--workspace"];
    for package in &PACKAGES {
        workspace.push("--exclude");
        workspace.push(package.name);
    }
    run_cargo(&workspace)?;
    for package in &PACKAGES {
        let mut cargo = vec!["test", "-p", package.name];
        if package.has_lib {
            cargo.push("--lib");
        }
        if package.has_bins {
            cargo.push("--bins");
        }
        for (_, file) in CPU.iter().filter(|(p, _)| *p == package.name) {
            cargo.push("--test");
            cargo.push(file);
        }
        run_cargo(&cargo)?;
        if package.has_lib {
            run_cargo(&["test", "-p", package.name, "--doc"])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn nextest_gpu_filter_matches_list() {
        let config = include_str!("../../.config/nextest.toml");
        let expected = format!(
            "[test-groups.gpu]\nmax-threads = 2\n\n[profile.gate]\n\n[[profile.gate.overrides]]\nfilter = '''\n{}\n'''\ntest-group = 'gpu'\n",
            nextest_filter().replace(" | ", " |\n")
        );
        assert_eq!(config, expected);
    }

    #[test]
    fn ci_gpu_arguments() {
        let parse = |args: &[&str]| select_gpu(args.iter().map(|s| (*s).to_owned()));
        assert_eq!(parse(&[]).unwrap().len(), GPU.len());
        let selected = parse(&[
            "--only",
            "gamecraft-render::gpu",
            "night",
            "--only",
            "gamecraft-cli::gpu",
        ])
        .unwrap();
        assert_eq!(selected.len(), 3);
        assert_eq!(parse(&["--only", "gpu"]).unwrap().len(), 2);
        assert!(
            parse(&["--only", "missing"])
                .unwrap_err()
                .contains("gamecraft-render::gpu")
        );
        for args in [
            &["--wat"][..],
            &["--only"][..],
            &["--only", "--only"][..],
            &["night"][..],
        ] {
            assert!(
                parse(args)
                    .unwrap_err()
                    .contains("usage: cargo xtask ci-gpu")
            );
        }
    }

    /// The `*.rs` files directly in a package's `tests/` directory.
    fn test_files(dir: &str) -> BTreeSet<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(dir)
            .join("tests");
        std::fs::read_dir(&path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "rs"))
            .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect()
    }

    #[test]
    fn every_test_file_is_in_exactly_one_list() {
        for package in &PACKAGES {
            let gpu: BTreeSet<String> = GPU
                .iter()
                .filter(|g| g.package == package.name)
                .map(|g| g.file.to_owned())
                .collect();
            let cpu: BTreeSet<String> = CPU
                .iter()
                .filter(|(p, _)| *p == package.name)
                .map(|(_, f)| (*f).to_owned())
                .collect();
            let files = test_files(package_dir(package.name).unwrap());
            let both: Vec<_> = gpu.intersection(&cpu).collect();
            assert!(both.is_empty(), "{}: in both lists: {both:?}", package.name);
            let listed: BTreeSet<String> = gpu.union(&cpu).cloned().collect();
            let missing: Vec<_> = files.difference(&listed).collect();
            assert!(
                missing.is_empty(),
                "{}: test files in neither GPU nor CPU of xtask/src/gpu_tests.rs: {missing:?}",
                package.name
            );
            let stale: Vec<_> = listed.difference(&files).collect();
            assert!(
                stale.is_empty(),
                "{}: listed but no such test file: {stale:?}",
                package.name
            );
        }
    }

    #[test]
    fn lists_name_known_packages_without_duplicates() {
        let names: BTreeSet<&str> = PACKAGES.iter().map(|p| p.name).collect();
        let mut seen = BTreeSet::new();
        for (package, file) in GPU
            .iter()
            .map(|g| (g.package, g.file))
            .chain(CPU.iter().copied())
        {
            assert!(names.contains(package), "unknown package {package}");
            assert!(seen.insert((package, file)), "{package}::{file} twice");
        }
    }

    #[test]
    fn shards_hold_every_gpu_file_once_and_are_balanced() {
        for count in 1..=6 {
            let all = shards(count);
            assert_eq!(all.len(), count);
            let total: usize = all.iter().map(Vec::len).sum();
            assert_eq!(total, GPU.len());
            let mut seen = BTreeSet::new();
            for g in all.iter().flatten() {
                assert!(seen.insert((g.package, g.file)));
            }
            let weights: Vec<u32> = all
                .iter()
                .map(|s| s.iter().map(|g| g.weight).sum())
                .collect();
            let max_item = GPU.iter().map(|g| g.weight).max().unwrap();
            let spread = weights.iter().max().unwrap() - weights.iter().min().unwrap();
            assert!(spread <= max_item, "{count} shards: weights {weights:?}");
        }
    }

    #[test]
    fn shards_are_deterministic() {
        let names = |count| -> Vec<Vec<&str>> {
            shards(count)
                .iter()
                .map(|s| s.iter().map(|g| g.file).collect())
                .collect()
        };
        assert_eq!(names(4), names(4));
    }

    #[test]
    fn the_two_heaviest_binaries_are_in_different_shards() {
        let mut heaviest: Vec<&Gpu> = GPU.iter().collect();
        heaviest.sort_by_key(|g| std::cmp::Reverse(g.weight));
        let (Some(first), Some(second)) = (heaviest.first(), heaviest.get(1)) else {
            return;
        };
        for count in 2..=6 {
            let all = shards(count);
            let shard_of = |g: &Gpu| {
                all.iter().position(|shard| {
                    shard
                        .iter()
                        .any(|x| x.package == g.package && x.file == g.file)
                })
            };
            assert_ne!(
                shard_of(first),
                shard_of(second),
                "{count} shards: {} ({} s) and {} ({} s) together",
                first.file,
                first.weight,
                second.file,
                second.weight
            );
        }
    }

    #[test]
    fn shard_argument() {
        assert_eq!(parse_shard("2/4"), Ok((2, 4)));
        assert!(parse_shard("0/4").is_err());
        assert!(parse_shard("5/4").is_err());
        assert!(parse_shard("x").is_err());
    }

    #[test]
    fn prebuilt_arguments_and_shards() {
        let parse = |args: &[&str]| parse_options(args.iter().map(|s| (*s).to_owned()));
        let plain = parse(&["--shard", "1/6", "--dry-run"]).unwrap();
        let prebuilt = parse(&["--shard", "1/6", "--dry-run", "--prebuilt", "."]).unwrap();
        assert!(prebuilt.prebuilt.is_some());
        assert_eq!(plain.shard, prebuilt.shard);
        assert_eq!(
            shard_plan(
                &shards(plain.shard.1),
                plain.shard.0,
                plain.shard.1,
                plain.dry_run
            ),
            shard_plan(
                &shards(prebuilt.shard.1),
                prebuilt.shard.0,
                prebuilt.shard.1,
                prebuilt.dry_run
            )
        );
        for args in [
            &["--shard", "1/6", "--prebuilt"][..],
            &["--shard", "1/6", "--prebuilt", "--dry-run"][..],
            &["--shard", "1/6", "--unknown"][..],
            &["--shard", "1/6", "--prebuilt", "no-such-prebuilt-directory"][..],
        ] {
            assert!(parse(args).is_err());
        }
        let error = require_binary(Path::new("no-such-prebuilt-directory"), &GPU[0]).unwrap_err();
        assert!(error.contains("gamecraft-render::animation"));
    }

    #[test]
    fn package_directories() {
        assert_eq!(
            package_dir("gamecraft-render").unwrap(),
            "crates/gamecraft-render"
        );
        assert_eq!(package_dir("gamecraft").unwrap(), "apps/gamecraft");
        assert_eq!(package_dir("gamecraft-cli").unwrap(), "apps/gamecraft-cli");
        assert!(package_dir("unknown").is_err());
    }
}
