//! `cargo xtask layers | wasm | wasm-hash | ci | gpu-tests | release-check | gate-proof | appimage |
//! export`: the workspace's own checks, the proof of the gate, the AppImage of a release and the
//! export of a game.

mod appimage;
mod docs;
mod export;
mod gate_proof;
mod gpu_tests;
mod layers;
mod release_check;
mod wasm_hash;
#[cfg(test)]
mod workflow_expr;
#[cfg(test)]
mod workflows;

use std::collections::BTreeMap;
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "usage: cargo xtask <layers|wasm|windows|wasm-hash|check|ci-fast|ci-gpu|ci|gpu-build|gpu-tests|release-check|gate-proof|appimage|export>
  layers        check the layer table, forbidden dependencies and workspace lints
  wasm          cargo check --target wasm32-unknown-unknown for layers L0 to L4 and the
                window app (its page is wasm-only code), the window again without its
                default features (an extension off)
  windows [--app]
                cargo check --locked -p xtask --all-targets --target x86_64-pc-windows-msvc:
                xtask, its tests too, builds where a release's Windows job runs it (a check
                needs no linker); with --app the window app too, all its targets, warnings
                denied (what `ci` runs: the first that would compile the window for Windows)
  wasm-hash [--time]
                the determinism scenarios natively and as wasm in Node, every hash compared
                (needs Node and the wasm-bindgen CLI 0.2.130, on PATH or in GAMECRAFT_WASM_BINDGEN);
                --time also prints how long each scenario took on either side (never compared)
  check         T0: fmt (applied) and clippy, after every edit round
  ci-fast       T1: the gate without GPU binaries, before a commit
  ci-gpu [--only <binary>...]
                T1g: picture tests when render, window or CLI pictures change
  ci [--no-gpu-tests] [--nextest]
                T2: full gate, once per integration batch, not per task
                lockfile, fmt, clippy, tests, layers, wasm and the Windows check, stopping at the
                first failure; with
                --no-gpu-tests (alias for ci-fast) GPU binaries are left out; --nextest uses
                cargo-nextest and runs doc tests separately
  gpu-build <empty-dir>
                build and package all GPU test executables for the current workspace path
  gpu-tests --shard N/M [--dry-run] [--prebuilt <dir>] [-- <test harness args>]
                one of M shards of those GPU-heavy test binaries (CI runs them as parallel
                jobs); --dry-run lists the shard's binaries and the seconds expected per shard
  gate-proof list | run --out <file> [--jobs N] [--only <step>]... | check <file> --tree <id> |
            publish <file> [--force]
                the proof that the full gate ran on a tree, so that a release need not run it
                again (docs/releasing.md, The gate proof): `list` is what the gate is, `run`
                makes the proof of HEAD's tree in a clean checkout, `check` says whether a proof
                stands for a tree, `publish` prints the commands that put it on its ref
  release-check <tag> [--main-ref <ref>]
                check a release tag against the manifest of its commit and print the release
                notes (docs/releasing.md); with --main-ref, a release tag's commit must be on
                that full ref (refs/remotes/origin/main), a pre-release's may be on any branch
  appimage --tag <tag> --out <dir>
                the AppImage of the release binaries, one file with the window and the CLI
                (docs/releasing.md): builds the AppDir, downloads the pinned appimagetool and
                runtime, checks their sha256 and runs the tool
  export --project <dir> --world <id> --target <web|linux|windows> --out <dir> [--no-build] [--zip]
                a game as something a player opens (docs/releasing.md, Exporting a game): the
                project's packs and credits for linux (an AppImage) and windows (a zip), the
                world with its assets for web (a static folder, or one zip of it with --zip);
                checked through gamecraft-cli
  export --list
                the games a release exports (examples/exports.json), each checked as an export
                checks a project before it copies anything, one line each (docs/releasing.md,
                The games of a release); exports nothing";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    // `gate-proof` has exit codes of its own: 1 for a proof that does not stand, 2 for a
    // command line it cannot read.
    if command.as_deref() == Some("gate-proof") {
        return gate_proof::main(args);
    }
    let extra = args.next().map(|arg| (arg, args));
    let result = match (command.as_deref(), extra) {
        (Some("layers"), None) => run_layers(),
        (Some("wasm"), None) => run_wasm(),
        (Some("windows"), None) => run_windows(false),
        (Some("windows"), Some((first, rest))) => windows_flag(first, rest),
        (Some("wasm-hash"), None) => wasm_hash::run(&cargo(), false),
        (Some("wasm-hash"), Some((first, mut rest))) => {
            no_extra((first != "--time").then_some(first.as_str()))
                .and_then(|()| no_extra(rest.next().as_deref()))
                .and_then(|()| wasm_hash::run(&cargo(), true))
        }
        (Some("check"), extra) => {
            no_extra(extra.as_ref().map(|(arg, _)| arg.as_str())).and_then(|()| run_check())
        }
        (Some("ci-fast"), extra) => {
            no_extra(extra.as_ref().map(|(arg, _)| arg.as_str())).and_then(|()| {
                run_ci(CiFlags {
                    with_gpu: false,
                    nextest: false,
                })
            })
        }
        (Some("ci-gpu"), extra) => gpu_tests::ci_gpu(
            extra
                .into_iter()
                .flat_map(|(first, rest)| std::iter::once(first).chain(rest)),
        ),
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
        (Some("gpu-build"), extra) => gpu_tests::build(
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
        (Some("export"), extra) => export::main(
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
    let mut command = Command::new(cargo());
    command.args(args);
    run_command(command, args)
}

/// [`run_cargo`] for the tests of the gate ([`run_ci`], with or without the GPU binaries, and
/// `cargo nextest`): they run with `GAMECRAFT_REQUIRE_CLI=1`. Every path of the gate builds the
/// debug `gamecraft-cli` before any test runs, and xtask's test of the export list opens the
/// example games with it: a CLI missing there, or older than the tree, fails that test with
/// what to build first instead of being skipped (AGENTS.md, rule 11), as
/// `GAMECRAFT_REQUIRE_GPU=1` makes a missing adapter a failure.
fn run_tests(args: &[&str]) -> Result<(), String> {
    run_command(test_cargo(args), args)
}

/// The `cargo` of [`run_tests`]: with `args`, and `GAMECRAFT_REQUIRE_CLI=1` in its environment.
fn test_cargo(args: &[&str]) -> Command {
    let mut command = Command::new(cargo());
    command.args(args).env("GAMECRAFT_REQUIRE_CLI", "1");
    command
}

/// Runs `command`, started for `cargo args`; `Err` when it fails or cannot start.
fn run_command(mut command: Command, args: &[&str]) -> Result<(), String> {
    let status = command.status().map_err(|e| {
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

/// The target a release builds its programs for besides Linux: the Windows job of
/// `release.yml` runs xtask there.
pub(crate) const WINDOWS_TARGET: &str = "x86_64-pc-windows-msvc";

/// The command of the Windows check as ci.yml's job `quick` runs it: xtask alone. GitHub's
/// minutes are scarce, and that job runs on every pull request: there the step keeps doing
/// what it did (2026-12-27: xtask must build where a release's Windows job runs it).
#[cfg(test)]
pub(crate) const WINDOWS_STEP: &str = "cargo xtask windows";

/// The command of the Windows check as [`run_ci`] runs it, our own gate: with `--app`, the
/// window is checked too, all its targets. A different text, so the test that holds ci.yml and
/// `xtask ci` side by side knows the two apart ([`workflows::the_windows_check…`]).
pub(crate) const WINDOWS_STEP_APP: &str = "cargo xtask windows --app";

/// The cargo arguments of [`run_windows`] for xtask: a check with all its targets, its tests
/// among them, for [`WINDOWS_TARGET`]. One list, so a test keeps `--all-targets` in it: with
/// the program alone checked (until 2026-12-27) the tests did not compile for Windows, and
/// no job saw it, for none runs them there.
pub(crate) const WINDOWS_CHECK_ARGS: [&str; 7] = [
    "check",
    "--locked",
    "-p",
    "xtask",
    "--all-targets",
    "--target",
    WINDOWS_TARGET,
];

/// The cargo arguments of the window's check ([`run_windows`] with `--app`): the window, all
/// its targets (its tests included: `relay_page` and the rest share `peers.rs` with the
/// command line's), for [`WINDOWS_TARGET`], with the workspace's warnings denied as the gate
/// denies them for every crate. A check needs no linker and runs nothing.
pub(crate) const WINDOWS_APP_ARGS: [&str; 7] = [
    "check",
    "--locked",
    "-p",
    "gamecraft",
    "--all-targets",
    "--target",
    WINDOWS_TARGET,
];

/// What the window's check ([`WINDOWS_APP_ARGS`]) runs with: `RUSTFLAGS=-D warnings`, as the
/// gate's clippy denies the workspace's warnings for every crate. `cargo check` takes no `-D`
/// of its own (that is a flag of rustc, which `clippy -- …` passes through and `check` does
/// not); the variable reaches rustc, and the two unused imports of a file shared with the
/// command line's tests, under unix only, were the first it denied (2026-12-27).
pub(crate) const WINDOWS_APP_ENV: (&str, &str) = ("RUSTFLAGS", "-D warnings");

/// Why the command line (`gamecraft-cli`) is not checked for [`WINDOWS_TARGET`]: its
/// dependency `turso_sdk_kit` has a build script that wants a Windows resource compiler
/// (`rc.exe`), which a Linux or macOS machine has not. Said by the step itself, so that the
/// one who reads a green gate knows what it did not see.
pub(crate) const WINDOWS_CLI_STAYS_OUT: &str = "the command line (gamecraft-cli) is not checked for \
     x86_64-pc-windows-msvc: turso_sdk_kit's build script wants a resource compiler (rc.exe), \
     which only Windows has; a release's Windows runner builds it there";

/// `cargo xtask windows [--app]`: [`WINDOWS_CHECK_ARGS`], the check a release's Windows job
/// makes of xtask, its tests included (a check needs no linker and runs none); with `--app`,
/// [`WINDOWS_APP_ARGS`] too, the window. Until 2026-12-27 xtask did not compile there: a
/// function existed under unix only while its caller was compiled everywhere, and every
/// release stood still on `cargo xtask export --list`. The first that compiled the window for
/// Windows was the release's own runner, after the tag: a fault there cost a whole release. If
/// the target is not installed the step says the line that adds it and fails; it never skips.
pub(crate) fn run_windows(app: bool) -> Result<(), String> {
    let help = format!(
        "xtask must build for {WINDOWS_TARGET} (a release's Windows job runs it there); is the \
         target installed (`rustup target add {WINDOWS_TARGET}`)?"
    );
    run_cargo(&WINDOWS_CHECK_ARGS).map_err(|e| format!("{e} {help}"))?;
    if !app {
        return Ok(());
    }
    println!("{WINDOWS_CLI_STAYS_OUT}");
    let help = format!(
        "the window must build for {WINDOWS_TARGET} (a release builds it there); is the target \
         installed (`rustup target add {WINDOWS_TARGET}`)?"
    );
    let mut command = Command::new(cargo());
    command
        .args(WINDOWS_APP_ARGS)
        .env(WINDOWS_APP_ENV.0, WINDOWS_APP_ENV.1);
    run_command(command, &WINDOWS_APP_ARGS).map_err(|e| format!("{e} {help}"))
}

/// Reads `windows --app` from the command line: the flag alone, or an error that names it.
fn windows_flag(first: String, mut rest: impl Iterator<Item = String>) -> Result<(), String> {
    match (first.as_str(), rest.next()) {
        ("--app", None) => run_windows(true),
        _ => Err(format!("Unknown argument to `windows`.\n{USAGE}")),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CiFlags {
    pub(crate) with_gpu: bool,
    pub(crate) nextest: bool,
}

fn no_extra(arg: Option<&str>) -> Result<(), String> {
    match arg {
        Some(arg) => Err(format!("Unknown argument `{arg}`.\n{USAGE}")),
        None => Ok(()),
    }
}

fn ci_flags(args: impl Iterator<Item = String>) -> Result<CiFlags, String> {
    let mut flags = CiFlags {
        with_gpu: true,
        nextest: false,
    };
    for arg in args {
        match arg.as_str() {
            "--no-gpu-tests" => flags.with_gpu = false,
            "--nextest" => flags.nextest = true,
            _ => return Err(format!("Unknown argument `{arg}`.\n{USAGE}")),
        }
    }
    Ok(flags)
}

fn run_clippy() -> Result<(), String> {
    run_cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ])
}

/// The lock check, as the gates name it: [`check_lockfile`].
pub(crate) const LOCK_STEP: &str = "cargo metadata --locked --format-version 1";

/// The steps of `cargo xtask check`, in order. The lock comes first: a lock file out of date
/// refuses every `--locked` build (a release's, an export's), and nothing else here says so,
/// since clippy and the tests run without it. It takes seconds. Then fmt, then clippy.
fn check_steps() -> Vec<CiStep> {
    vec![
        (LOCK_STEP, || check_lockfile()),
        ("cargo fmt --all", || run_cargo(&["fmt", "--all"])),
        (
            "cargo clippy --workspace --all-targets -- -D warnings",
            run_clippy,
        ),
    ]
}

/// `cargo xtask check`: the steps of [`check_steps`], each named as it begins.
fn run_check() -> Result<(), String> {
    for (name, step) in check_steps() {
        println!("== check: {name}");
        step().map_err(|e| {
            format!(
                "{e}\ncheck: the step `{name}` failed; fix it and run `cargo xtask check` again."
            )
        })?;
    }
    println!("check: all steps passed");
    Ok(())
}

fn run_nextest(with_gpu: bool) -> Result<(), String> {
    let installed = Command::new(cargo())
        .args(["nextest", "--version"])
        .output()
        .is_ok_and(|output| output.status.success());
    if !installed {
        return Err("cargo-nextest is not available; install it with `cargo install cargo-nextest --locked` (see https://nexte.st/docs/installation/).".to_owned());
    }
    let filter = format!("not ({})", gpu_tests::nextest_filter());
    let mut args = vec!["nextest", "run", "--workspace", "--profile", "gate"];
    if !with_gpu {
        args.extend(["-E", &filter]);
    }
    run_tests(&args)?;
    run_cargo(&["test", "--workspace", "--doc"])
}

fn locked_metadata_command(cargo: &str) -> Command {
    let mut command = Command::new(cargo);
    command
        .args(["metadata", "--locked", "--format-version", "1"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn check_lockfile() -> Result<(), String> {
    let status = locked_metadata_command(&cargo()).status().map_err(|e| {
        format!("Could not start `cargo metadata`: {e}; check that cargo is installed and on PATH.")
    })?;
    if status.success() {
        Ok(())
    } else {
        Err("The lock file is out of date; run `cargo metadata` or a build locally and commit `Cargo.lock`.".to_owned())
    }
}

/// `cargo xtask ci`; without `with_gpu` the test step leaves out the binaries of
/// [`gpu_tests`], which `cargo xtask gpu-tests` runs.
fn run_ci(flags: CiFlags) -> Result<(), String> {
    let steps = ci_steps(flags);
    println!("== ci step 1/{}: {LOCK_STEP}", steps.len() + 1);
    check_lockfile()?;
    for (index, (name, step)) in steps.iter().enumerate() {
        println!("== ci step {}/{}: {name}", index + 2, steps.len() + 1);
        step().map_err(|e| {
            format!(
                "{e}\nci: step {} ({name}) failed; fix it and run `cargo xtask ci` again.",
                index + 2
            )
        })?;
    }

    println!("ci: all steps passed");
    Ok(())
}

/// One step of [`ci_steps`]: its name and what it runs.
type CiStep = (&'static str, fn() -> Result<(), String>);

/// The steps of [`run_ci`], in order: their names are what the gate proof's log says. Its
/// last step is the Windows check with the window ([`WINDOWS_STEP_APP`]); ci.yml's job `quick`
/// runs it without, and [`workflows`] keeps the two apart on purpose.
fn ci_steps(flags: CiFlags) -> Vec<CiStep> {
    let tests: CiStep = if flags.nextest && flags.with_gpu {
        (
            "cargo nextest run --workspace --profile gate and doc tests",
            || run_nextest(true),
        )
    } else if flags.nextest {
        (
            "cargo nextest run without GPU binaries and doc tests",
            || run_nextest(false),
        )
    } else if flags.with_gpu {
        ("cargo test --workspace", || {
            run_tests(&["test", "--workspace"])
        })
    } else {
        (
            "cargo test --workspace, without the GPU test binaries",
            gpu_tests::run_without_gpu,
        )
    };
    let steps: [CiStep; 6] = [
        ("cargo fmt --all --check", || {
            run_cargo(&["fmt", "--all", "--check"])
        }),
        (
            "cargo clippy --workspace --all-targets -- -D warnings",
            run_clippy,
        ),
        tests,
        ("cargo xtask layers", run_layers),
        ("cargo xtask wasm", run_wasm),
        (WINDOWS_STEP_APP, || run_windows(true)),
    ];
    steps.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn xtask_alias_preserves_the_lockfile() {
        let config = include_str!("../../.cargo/config.toml");
        assert!(config.contains("xtask = \"run --locked "));
    }

    #[test]
    fn lockfile_check_uses_locked_metadata() {
        let command = locked_metadata_command("cargo");
        assert_eq!(command.get_program(), "cargo");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["metadata", "--locked", "--format-version", "1"]
        );
    }

    #[test]
    fn the_lock_step_is_what_the_lock_check_runs() {
        // The name the gates print is tied to the command, so the two cannot drift apart.
        let command = locked_metadata_command("cargo");
        let run: Vec<String> = std::iter::once(command.get_program().to_string_lossy())
            .chain(command.get_args().map(|arg| arg.to_string_lossy()))
            .map(|part| part.into_owned())
            .collect();
        assert_eq!(LOCK_STEP, run.join(" "));
    }

    #[test]
    fn the_check_begins_with_the_lockfile() {
        // A lock file out of date went unseen for a day (2026-12-28): the T0 check, the only gate
        // that ran on that line, formatted and linted without `--locked` and stayed green, while
        // every build with it refused the lock.
        let names: Vec<_> = check_steps().into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "cargo metadata --locked --format-version 1",
                "cargo fmt --all",
                "cargo clippy --workspace --all-targets -- -D warnings",
            ]
        );
    }

    #[test]
    fn the_windows_check_compiles_the_tests_of_xtask_too() {
        // The program alone was checked until 2026-12-27, and the tests did not compile for
        // Windows: nothing runs them there, so only this check can see it.
        assert_eq!(
            WINDOWS_CHECK_ARGS,
            [
                "check",
                "--locked",
                "-p",
                "xtask",
                "--all-targets",
                "--target",
                "x86_64-pc-windows-msvc",
            ]
        );
    }

    #[test]
    fn ci_arguments() {
        let parse = |args: &[&str]| ci_flags(args.iter().map(|s| (*s).to_owned()));
        assert_eq!(
            parse(&[]),
            Ok(CiFlags {
                with_gpu: true,
                nextest: false
            })
        );
        assert_eq!(
            parse(&["--no-gpu-tests", "--nextest"]),
            Ok(CiFlags {
                with_gpu: false,
                nextest: true
            })
        );
        assert!(parse(&["--unknown"]).unwrap_err().contains(USAGE));
    }

    #[test]
    fn check_and_ci_fast_take_no_flags() {
        assert_eq!(no_extra(None), Ok(()));
        assert!(no_extra(Some("--unknown")).unwrap_err().contains(USAGE));
    }

    #[test]
    fn the_tests_of_the_gate_require_the_command_line() {
        // Every path of `cargo xtask ci` builds the debug CLI before any test runs, so its
        // tests fail on a CLI missing or older than the tree and never skip (export::list).
        let command = test_cargo(&["test", "--workspace"]);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["test", "--workspace"]
        );
        let environment = command.get_envs().collect::<Vec<_>>();
        assert!(
            environment.contains(&(OsStr::new("GAMECRAFT_REQUIRE_CLI"), Some(OsStr::new("1")))),
            "{environment:?}"
        );
    }
}
