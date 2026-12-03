//! `cargo xtask gpu-tests --shard N/M [--dry-run] [-- <test harness args>]`: the integration
//! test binaries that draw pictures, split over M shards, and the rest of the workspace's tests
//! without them (`cargo xtask ci --no-gpu-tests`).
//!
//! The pictures run on a software Vulkan adapter and are nearly all of the time of the gate, so
//! CI runs them as parallel jobs (docs/releasing.md). The two lists below decide where every
//! integration test file runs: [`GPU`] or [`CPU`]. A unit test fails for a test file under the
//! three packages' `tests/` directories that is in neither list (or in both), so a new test is
//! never silently skipped: every test binary runs in exactly one place.

use crate::run_cargo;

/// A package with integration tests, as cargo names it, and what its unit tests are made of.
struct Package {
    name: &'static str,
    has_lib: bool,
    has_bins: bool,
}

const PACKAGES: [Package; 3] = [
    Package {
        name: "gamecraft-render",
        has_lib: true,
        has_bins: false,
    },
    Package {
        name: "gamecraft",
        has_lib: true,
        has_bins: true,
    },
    Package {
        name: "gamecraft-cli",
        has_lib: false,
        has_bins: true,
    },
];

/// An integration test file that creates a renderer or a wgpu adapter (it honours
/// `GAMECRAFT_REQUIRE_GPU`), and its rough weight: its number of tests, a benchmark counted
/// as three.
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

/// The GPU-heavy test files. A new file that draws goes here, with its test count as weight.
const GPU: &[Gpu] = &[
    gpu("gamecraft-render", "animation", 7),
    gpu("gamecraft-render", "attachment_lod", 2),
    gpu("gamecraft-render", "attachments", 11),
    gpu("gamecraft-render", "cables", 2),
    gpu("gamecraft-render", "clips", 4),
    gpu("gamecraft-render", "colliders", 3),
    gpu("gamecraft-render", "decals", 5),
    gpu("gamecraft-render", "depth", 4),
    gpu("gamecraft-render", "emissive", 1),
    gpu("gamecraft-render", "far_cache", 4),
    gpu("gamecraft-render", "far_cells", 5),
    gpu("gamecraft-render", "far_cells_bench", 3),
    gpu("gamecraft-render", "far_items", 3),
    gpu("gamecraft-render", "far_shadows", 2),
    gpu("gamecraft-render", "flashlight", 1),
    gpu("gamecraft-render", "gpu", 16),
    gpu("gamecraft-render", "held", 10),
    gpu("gamecraft-render", "held_view", 3),
    gpu("gamecraft-render", "horizon_blocks", 5),
    gpu("gamecraft-render", "lamp_metering", 2),
    gpu("gamecraft-render", "lod", 21),
    gpu("gamecraft-render", "lod_twins", 3),
    gpu("gamecraft-render", "map", 4),
    gpu("gamecraft-render", "models", 12),
    gpu("gamecraft-render", "night", 1),
    gpu("gamecraft-render", "orientation", 1),
    gpu("gamecraft-render", "parts", 3),
    gpu("gamecraft-render", "reticle", 2),
    gpu("gamecraft-render", "shadow_in_the_air", 1),
    gpu("gamecraft-render", "skinned", 17),
    gpu("gamecraft-render", "sync_cost", 2),
    gpu("gamecraft-render", "top_round", 2),
    gpu("gamecraft-render", "tracers", 2),
    gpu("gamecraft-render", "vault_picture", 1),
    gpu("gamecraft-render", "water", 1),
    gpu("gamecraft", "far_levels", 1),
    gpu("gamecraft", "frame_bench", 6),
    gpu("gamecraft", "gm_pictures", 1),
    gpu("gamecraft", "offscreen", 4),
    gpu("gamecraft-cli", "attachment_textures", 2),
    gpu("gamecraft-cli", "gpu", 6),
    gpu("gamecraft-cli", "guide", 1),
    gpu("gamecraft-cli", "reimport", 2),
    gpu("gamecraft-cli", "world_file_pack", 4),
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
    ("gamecraft-render", "locomotion"),
    ("gamecraft-render", "roads"),
    ("gamecraft-render", "stance_pose"),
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
    ("gamecraft-cli", "ground"),
    ("gamecraft-cli", "journal"),
    ("gamecraft-cli", "m0_scenario"),
    ("gamecraft-cli", "m2_done"),
    ("gamecraft-cli", "projects"),
    ("gamecraft-cli", "prototypes"),
    ("gamecraft-cli", "terrain"),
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

/// `cargo xtask gpu-tests --shard N/M [--dry-run] [-- <harness args>]`.
pub fn main(args: impl Iterator<Item = String>) -> Result<(), String> {
    let usage = "usage: cargo xtask gpu-tests --shard N/M [--dry-run] [-- <test harness args>]";
    let mut shard = None;
    let mut dry_run = false;
    let mut harness: Vec<String> = Vec::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--shard" => shard = Some(args.next().ok_or_else(|| usage.to_owned())?),
            "--dry-run" => dry_run = true,
            "--" => {
                harness.extend(args.by_ref());
            }
            _ => return Err(format!("Unknown argument `{arg}`. {usage}")),
        }
    }
    let shard = shard.ok_or_else(|| usage.to_owned())?;
    let (n, m) = parse_shard(&shard)?;
    let all = shards(m);
    let mine = all.get(n - 1).cloned().unwrap_or_default();
    let weight: u32 = mine.iter().map(|g| g.weight).sum();
    println!(
        "gpu-tests: shard {n}/{m}, {} test binaries, weight {weight}",
        mine.len()
    );
    for g in &mine {
        println!("  {}::{} (weight {})", g.package, g.file, g.weight);
    }
    if dry_run {
        return Ok(());
    }
    run_gpu(&mine, &harness).map_err(|e| format!("gpu-tests: shard {n}/{m} failed.\n{e}"))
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

    /// The directory of each package, relative to the workspace root.
    fn dir(name: &str) -> &'static str {
        match name {
            "gamecraft-render" => "crates/gamecraft-render",
            "gamecraft" => "apps/gamecraft",
            _ => "apps/gamecraft-cli",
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
            let files = test_files(dir(package.name));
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
    fn shard_argument() {
        assert_eq!(parse_shard("2/4"), Ok((2, 4)));
        assert!(parse_shard("0/4").is_err());
        assert!(parse_shard("5/4").is_err());
        assert!(parse_shard("x").is_err());
    }
}
