//! `cargo xtask layers | wasm | wasm-hash | ci | gpu-tests | release-check | appimage`: the workspace's own
//! checks, and the AppImage of a release.

mod appimage;
mod gpu_tests;
mod layers;
mod release_check;
mod wasm_hash;

use std::collections::BTreeMap;
use std::process::{Command, ExitCode};

const USAGE: &str = "usage: cargo xtask <layers|wasm|wasm-hash|ci|gpu-tests|release-check|appimage>
  layers        check the layer table, forbidden dependencies and workspace lints
  wasm          cargo check --target wasm32-unknown-unknown for layers L0 to L4 and the
                window app (its page is wasm-only code), the window again without its
                default features (an extension off)
  wasm-hash     the determinism scenarios natively and as wasm in Node, every hash compared
                (needs Node and the wasm-bindgen CLI 0.2.129, on PATH or in GAMECRAFT_WASM_BINDGEN)
  ci [--no-gpu-tests]
                fmt, clippy, tests, layers and wasm, stopping at the first failure; with
                --no-gpu-tests the GPU-heavy test binaries (xtask/src/gpu_tests.rs) are left out
  gpu-tests --shard N/M [--dry-run] [-- <test harness args>]
                one of M shards of those GPU-heavy test binaries (CI runs them as parallel jobs)
  release-check <tag> [--main-ref <ref>]
                check a release tag against the manifest of its commit and print the release
                notes (docs/releasing.md); with --main-ref, a release tag's commit must be on
                that full ref (refs/remotes/origin/main), a pre-release's may be on any branch
  appimage --tag <tag> --out <dir>
                the AppImage of the release binaries, one file with the window and the CLI
                (docs/releasing.md): builds the AppDir, downloads the pinned appimagetool and
                runtime, checks their sha256 and runs the tool";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let extra = args.next().map(|arg| (arg, args));
    let result = match (command.as_deref(), extra) {
        (Some("layers"), None) => run_layers(),
        (Some("wasm"), None) => run_wasm(),
        (Some("wasm-hash"), None) => wasm_hash::run(&cargo()),
        (Some("ci"), extra) => ci_flags(
            extra
                .into_iter()
                .flat_map(|(first, rest)| std::iter::once(first).chain(rest)),
        )
        .and_then(run_ci),
        (Some("gpu-tests"), extra) => gpu_tests::main(
            extra
                .into_iter()
                .flat_map(|(first, rest)| std::iter::once(first).chain(rest)),
        ),
        // The two commands with arguments of their own.
        (Some("release-check"), Some((first, rest))) => {
            release_check::main(std::iter::once(first).chain(rest))
        }
        (Some("appimage"), extra) => appimage::main(
            extra
                .into_iter()
                .flat_map(|(first, rest)| std::iter::once(first).chain(rest)),
        ),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned())
}

/// Runs cargo with `args`, inheriting the output; `Err` when it fails or cannot start.
fn run_cargo(args: &[&str]) -> Result<(), String> {
    let status = Command::new(cargo()).args(args).status().map_err(|e| {
        format!(
            "Could not start `{} {}`: {e}. Check that cargo is installed and on PATH.",
            cargo(),
            args.join(" ")
        )
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed ({status}).", args.join(" ")))
    }
}

fn run_layers() -> Result<(), String> {
    let output = Command::new(cargo())
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| {
            format!(
                "Could not start `cargo metadata`: {e}. Check that cargo is installed and on PATH."
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "`cargo metadata` failed ({}): {}\nFix the workspace manifests so that cargo can read them.",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("`cargo metadata` did not print valid JSON: {e}."))?;
    let mut manifests = BTreeMap::new();
    for path in layers::manifest_paths(&metadata)? {
        if let Ok(text) = std::fs::read_to_string(&path) {
            manifests.insert(path, text);
        }
    }
    let violations = layers::check(&metadata, &manifests)?;
    if violations.is_empty() {
        let count = metadata
            .get("packages")
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len);
        println!("layers: {count} crates, ok");
        Ok(())
    } else {
        let list = violations
            .iter()
            .map(|v| format!("- {v}"))
            .collect::<Vec<_>>()
            .join("\n");
        Err(format!("layers: {} violation(s)\n{list}", violations.len()))
    }
}

/// `cargo xtask wasm`: `cargo check --target wasm32-unknown-unknown` for layers L0 to L4 and
/// for the window app ([`layers::WASM_APPS`]), in one cargo run so the crates they share are
/// checked once; then the window again with each feature selection of
/// [`layers::WASM_APP_FEATURES`], so an extension that is a cargo feature never breaks the page
/// when it is off. A check, not a build of the page (Trunk does that; `docs/development.md`).
fn run_wasm() -> Result<(), String> {
    let mut args = vec!["check", "--target", "wasm32-unknown-unknown"];
    for name in layers::crates_up_to(layers::WASM_MAX_LAYER)
        .into_iter()
        .chain(layers::WASM_APPS.iter().copied())
    {
        args.push("-p");
        args.push(name);
    }
    let help = "Layers L0 to L4 and the window app must build for wasm32-unknown-unknown (AGENTS.md, rule 10: never break wasm); is the target installed (`rustup target add wasm32-unknown-unknown`)?";
    run_cargo(&args).map_err(|e| format!("{e} {help}"))?;
    for (app, features) in layers::WASM_APP_FEATURES {
        let mut args = vec!["check", "--target", "wasm32-unknown-unknown", "-p", app];
        args.extend(features.iter().copied());
        run_cargo(&args).map_err(|e| {
            format!(
                "{e} The window app `{app}` must also build for wasm32 with `{}` (an extension \
                 is a cargo feature: off, nothing of it remains). {help}",
                features.join(" ")
            )
        })?;
    }
    Ok(())
}

/// The arguments of `cargo xtask ci`: whether the GPU-heavy test binaries run too.
fn ci_flags(args: impl Iterator<Item = String>) -> Result<bool, String> {
    let mut with_gpu = true;
    for arg in args {
        match arg.as_str() {
            "--no-gpu-tests" => with_gpu = false,
            _ => return Err(format!("Unknown argument `{arg}`.\n{USAGE}")),
        }
    }
    Ok(with_gpu)
}

/// `cargo xtask ci`; without `with_gpu` the test step leaves out the binaries of
/// [`gpu_tests`], which `cargo xtask gpu-tests` runs.
fn run_ci(with_gpu: bool) -> Result<(), String> {
    type Step = (&'static str, fn() -> Result<(), String>);
    let tests: Step = if with_gpu {
        ("cargo test --workspace", || {
            run_cargo(&["test", "--workspace"])
        })
    } else {
        (
            "cargo test --workspace, without the GPU test binaries",
            gpu_tests::run_without_gpu,
        )
    };
    let steps: [Step; 5] = [
        ("cargo fmt --all --check", || {
            run_cargo(&["fmt", "--all", "--check"])
        }),
        (
            "cargo clippy --workspace --all-targets -- -D warnings",
            || {
                run_cargo(&[
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ])
            },
        ),
        tests,
        ("cargo xtask layers", run_layers),
        ("cargo xtask wasm", run_wasm),
    ];
    for (index, (name, step)) in steps.iter().enumerate() {
        println!("== ci step {}/{}: {name}", index + 1, steps.len());
        step().map_err(|e| {
            format!(
                "{e}\nci: step {} ({name}) failed; fix it and run `cargo xtask ci` again.",
                index + 1
            )
        })?;
    }
    println!("ci: all steps passed");
    Ok(())
}
