//! `cargo xtask gate-proof` through the binary: `run` on a temporary git repository with tools
//! that stand in for cargo and rustc, `check` on what it wrote and on a file that is wrong in
//! each way a proof can be wrong, `publish` with a local bare repository as the origin, and the
//! script of the release's `proof` job on a good, a missing, another tree's and a broken proof.

// Only under unix: the stand-ins for cargo, rustc and `cargo xtask` are shell scripts, programs
// by their permission bits, and every step of a proof runs through `sh`.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary folder with a git repository and the stand-in tools in its `bin/`. Every
/// command of the xtask runs with those on `PATH`, `CARGO` and `RUSTC` naming them.
///
/// `bin/picture` is no stand-in: it is this test's own program, a real one of libtest, asked
/// for its one test that names an adapter ([`a_picture_test_names_its_adapter`]), with whatever
/// arguments the harness is given. The picture steps of the sandbox run it, so the proof reads
/// the log of a real harness: it captures what a passing test prints, and shows it only with
/// `--show-output`. An echo of the line hid that (the first real proof run, 2026-12-27).
struct Sandbox {
    dir: PathBuf,
    xtask: PathBuf,
}

/// The adapter the picture test names: brackets, commas and dots, as a software rasteriser's
/// name has them.
const ADAPTER: &str = "llvmpipe (LLVM 20.1.8, 256 bits)";

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("xtask-gate-proof-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let xtask = std::fs::canonicalize(env!("CARGO_BIN_EXE_xtask")).unwrap();
        let picture = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let sandbox = Sandbox { dir, xtask };
        sandbox.write("bin/cargo", FAKE_CARGO);
        sandbox.write("bin/rustc", FAKE_RUSTC);
        sandbox.write(
            "bin/picture",
            &format!(
                "#!/bin/sh\nexec '{}' --exact a_picture_test_names_its_adapter \"$@\"\n",
                picture.display()
            ),
        );
        for tool in ["bin/cargo", "bin/rustc", "bin/picture"] {
            std::fs::set_permissions(
                sandbox.path(tool),
                std::os::unix::fs::PermissionsExt::from_mode(0o755),
            )
            .unwrap();
        }
        sandbox.git(&["init", "-q", "-b", "main"]);
        sandbox
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.join(relative)
    }

    fn write(&self, relative: &str, text: &str) {
        std::fs::write(self.path(relative), text).unwrap();
    }

    fn text(&self, relative: &str) -> String {
        std::fs::read_to_string(self.path(relative)).unwrap()
    }

    /// Git here, with an identity of its own and no global configuration.
    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Gate proof",
                "-c",
                "user.email=gamecraft@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(&self.dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Stands in for cargo: answers what `gate-proof run` asks (the target directory) and what its
/// steps run, printing what the test harness prints. `FAKE_FAIL` names a command that fails.
const FAKE_CARGO: &str = r#"#!/bin/sh
fail() { [ "${FAKE_FAIL:-}" = "$1" ]; }
# What the environment a step starts with says of its target directory: a file a step.
note() { printf '%s\n' "${CARGO_TARGET_DIR:-none}" > "$FAKE_SANDBOX/target-of-$1"; }
tests() {
    if fail "$1"; then
        echo "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s"
        return 101
    fi
    echo "test result: ok. ${2} passed; 0 failed; ${3} ignored; 0 measured; 0 filtered out; finished in 0.01s"
}
case "$1" in
    metadata)
        printf '{"target_directory":"%s/target"}\n' "$FAKE_SANDBOX"
        ;;
    run)
        # `cargo xtask <args>` is `cargo run --locked --quiet --package xtask -- <args>`.
        while [ $# -gt 0 ] && [ "$1" != "--" ]; do shift; done
        shift
        exec "$0" "$@"
        ;;
    xtask)
        shift
        # `ci` is what `check` runs. `gpu-build <dir>` makes the folder of the picture binaries
        # with a copy of xtask in it, as the real one does; the picture tests run that copy.
        case "$1" in
            # `FAKE_FAIL=test`: the step runs, and its one test program fails.
            ci) note check; if fail test; then tests test 30 1; else tests ci 40 2; fi ;;
            wasm-hash) note wasm-hash; fail wasm-hash && exit 1; echo "wasm-hash: every hash agreed" ;;
            gpu-tests) echo "the stand-in was asked for the shards without --prebuilt" >&2; exit 9 ;;
            gpu-build)
                note gpu-build
                if fail gpu-build; then echo "gpu-build: failed on purpose" >&2; exit 100; fi
                mkdir -p "$2"
                cat > "$2/xtask" <<'STANDIN'
#!/bin/sh
# The picture step. It notes its target directory (`--shard N/M` is its third word), then runs
# what a real one runs: test programs of libtest, with the arguments the proof hands the harness
# after `--`. `bin/picture` is the test binary of the test that made this sandbox, asked for its
# one test that names an adapter. The harness captures what a passing test prints, so the name is
# in the step's log only where the proof asks for `--show-output`.
# What a test asks for: FAKE_MUTE_STEP, a comma-separated list of shards whose step gets no
# argument of the harness (its tests print the line, the log does not hold it); FAKE_ADAPTER_NAME,
# the adapter the tests name instead, in every step or, with FAKE_ADAPTER_SHARD, in that one.
shard=${3%/*}
printf '%s\n' "${CARGO_TARGET_DIR:-none}" > "$FAKE_SANDBOX/target-of-gpu-tests-${3%/*}"
harness=given
case ",${FAKE_MUTE_STEP:-}," in *",$shard,"*) harness=none ;; esac
if [ -n "${FAKE_ADAPTER_NAME:-}" ] && { [ -z "${FAKE_ADAPTER_SHARD:-}" ] || [ "$shard" = "$FAKE_ADAPTER_SHARD" ]; }; then
    PICTURE_ADAPTER=$FAKE_ADAPTER_NAME; export PICTURE_ADAPTER
fi
while [ $# -gt 0 ] && [ "$1" != "--" ]; do shift; done
# `$1` is `--` by now, or there is nothing: what follows is the harness's.
[ $# -eq 0 ] || shift
[ "$harness" = given ] || set --
exec "$FAKE_SANDBOX/bin/picture" "$@"
STANDIN
                chmod +x "$2/xtask"
                ;;
            *) echo "the stand-in for cargo was asked xtask $*, which the test did not foresee" >&2; exit 9 ;;
        esac
        ;;
    deny) note deny; fail deny && exit 1; echo "deny ok" ;;
    *)
        echo "the stand-in for cargo was asked $*, which the test did not foresee" >&2
        exit 9
        ;;
    esac
"#;

/// The test the picture steps of the sandbox run ([`Sandbox`]): it names its adapter as
/// VisionCraft's `headless_device` does, with `eprintln!`, from the test's own thread. The
/// line is the one a real picture program printed with `--show-output` (2026-12-27).
/// `PICTURE_ADAPTER` names another one, where a test asks for two.
#[test]
fn a_picture_test_names_its_adapter() {
    let name = std::env::var("PICTURE_ADAPTER").unwrap_or_else(|_| ADAPTER.to_owned());
    eprintln!(
        "adapter: AdapterInfo {{ name: \"{name}\", vendor: 65541, device: 0, device_type: Cpu, \
         device_pci_bus_id: \"\", driver: \"llvmpipe\", driver_info: \"Mesa 26.1.8 (LLVM \
         22.1.8)\", backend: Vulkan, subgroup_min_size: 8, subgroup_max_size: 8, \
         transient_saves_memory: Some(false), limit_bucket: None }}"
    );
}

/// Stands in for rustc: `rustc --version` with `FAKE_RUSTC_VERSION`.
const FAKE_RUSTC: &str = r#"#!/bin/sh
echo "rustc ${FAKE_RUSTC_VERSION:-0.0.0} (000000000 1970-01-01)"
"#;

impl Sandbox {
    /// Commits `file` with `content`; gives the tree of HEAD.
    fn commit(&self, file: &str, content: &str) -> String {
        self.write(file, content);
        self.git(&["add", file]);
        self.git(&["commit", "-q", "-m", "a commit"]);
        self.tree()
    }

    fn tree(&self) -> String {
        self.git(&["rev-parse", "HEAD^{tree}"])
    }

    /// The xtask here, with the stand-in tools and `env` beside (it overrides the defaults).
    fn xtask(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        Command::new(&self.xtask)
            .args(args)
            .current_dir(&self.dir)
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.path("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .env("CARGO", self.path("bin/cargo"))
            .env("RUSTC", self.path("bin/rustc"))
            .env("FAKE_SANDBOX", &self.dir)
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    /// The Rust version the workflows pin, as `gate-proof list` says it.
    fn pin(&self) -> String {
        let out = self.xtask(&["gate-proof", "list"], &[]);
        let list = String::from_utf8_lossy(&out.stdout);
        list.lines()
            .find_map(|line| line.strip_prefix("toolchain: "))
            .unwrap_or_else(|| panic!("no toolchain in:\n{list}"))
            .to_owned()
    }

    /// `gate-proof run --out proof.txt` with `args` beside, with the pinned stand-in rustc.
    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut all = vec!["gate-proof", "run", "--out", "proof.txt"];
        all.extend_from_slice(args);
        self.xtask(&all, env)
    }

    fn check(&self, file: &str, extra: &[&str]) -> Output {
        let mut all = vec!["gate-proof", "check", file];
        all.extend_from_slice(extra);
        self.xtask(&all, &[])
    }
}

/// What a command printed, both ways.
fn printed(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// A sandbox with one commit: the sandbox, the tree of HEAD and the pinned Rust version.
fn ready(name: &str) -> (Sandbox, String, String) {
    let sandbox = Sandbox::new(name);
    let tree = sandbox.commit("README.md", "a repository\n");
    let pin = sandbox.pin();
    (sandbox, tree, pin)
}

/// The user of this process, to look for in what must not name one.
fn whoami() -> String {
    Command::new("whoami")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

#[test]
fn run_refuses_a_dirty_tree_before_it_makes_anything() {
    let (sandbox, _, pin) = ready("dirty");
    sandbox.write("README.md", "changed and not committed\n");
    let out = sandbox.run(&[], &[("FAKE_RUSTC_VERSION", &pin)]);
    let said = printed(&out);
    assert!(!out.status.success(), "{said}");
    assert!(
        said.contains("dirty") && said.contains("README.md"),
        "{said}"
    );
    assert!(!sandbox.path("proof.txt").exists());
    assert!(
        !sandbox.path("target").exists(),
        "something was made for a dirty tree"
    );
}

#[test]
fn run_refuses_a_toolchain_that_is_not_the_pinned_one() {
    let (sandbox, _, pin) = ready("toolchain");
    let out = sandbox.run(&[], &[("FAKE_RUSTC_VERSION", "9.9.9")]);
    let said = printed(&out);
    assert!(!out.status.success(), "{said}");
    assert!(
        said.contains(&format!("this is Rust 9.9.9, and the workflows pin {pin}:")),
        "{said}"
    );
    // A sentence is a sentence: the text between its known ends has no backslash and no run
    // of spaces (a `\\` at a line's end in a Rust string prints both).
    let from = said.find("this is Rust").unwrap_or(0);
    let to = said[from..]
        .find("checked out")
        .map(|at| from + at)
        .unwrap_or(said.len());
    let sentence = &said[from..to];
    assert!(
        !sentence.contains('\\') && !sentence.contains("  "),
        "{sentence:?}"
    );
    assert!(!sandbox.path("proof.txt").exists());
    assert!(!sandbox.path("target").exists());
}

#[test]
fn run_refuses_what_it_cannot_write_over_and_names_it_does_not_know() {
    let (sandbox, _, pin) = ready("refusals");
    let env = [("FAKE_RUSTC_VERSION", pin.as_str())];
    // An out file that is there is never replaced.
    sandbox.write("proof.txt", "an older proof\n");
    let out = sandbox.run(&[], &env);
    assert!(
        !out.status.success() && printed(&out).contains("proof.txt"),
        "{}",
        printed(&out)
    );
    assert_eq!(sandbox.text("proof.txt"), "an older proof\n");
    std::fs::remove_file(sandbox.path("proof.txt")).unwrap();
    // A step that is not in the list, and one of ci.yml's shards, which is no step here.
    let out = sandbox.run(&["--only", "windows"], &env);
    let said = printed(&out);
    assert!(said.contains("`windows` is not a step"), "{said}");
    let out = sandbox.run(&["--only", "gpu-tests 1/16"], &env);
    let said = printed(&out);
    assert!(
        said.contains("is not a step") && said.contains("gpu-tests-1"),
        "{said}"
    );
    // The out file is needed, and so is a number of jobs.
    let out = sandbox.xtask(&["gate-proof", "run"], &env);
    assert_eq!(out.status.code(), Some(2), "{}", printed(&out));
    let out = sandbox.run(&["--jobs", "0"], &env);
    assert_eq!(out.status.code(), Some(2), "{}", printed(&out));
    assert!(!sandbox.path("target").exists());
}

#[test]
fn run_checks_out_the_tree_clean_runs_every_step_and_writes_a_proof_that_check_accepts() {
    let (sandbox, tree, pin) = ready("good");
    // Untracked, so not of the tree: the clean checkout must not have it.
    sandbox.write("REPORT.md", "a report nobody committed\n");
    let out = sandbox.run(&["--jobs", "3"], &[("FAKE_RUSTC_VERSION", &pin)]);
    let said = printed(&out);
    assert!(out.status.success(), "{said}");
    let folder = sandbox.path("target/gate-proof").join(&tree);
    let checkout = folder.join("checkout");
    assert_eq!(
        std::fs::read_to_string(checkout.join("README.md")).unwrap(),
        "a repository\n"
    );
    assert!(
        !checkout.join("REPORT.md").exists(),
        "an untracked file is in the clean checkout"
    );
    assert!(!checkout.join(".git").exists());
    let logs = std::fs::read_dir(folder.join("logs")).unwrap().count();
    assert_eq!(logs, 8, "{said}");
    // The proof: the tree, the commit, the date, the toolchain, the adapter, every step.
    let proof = sandbox.text("proof.txt");
    assert!(proof.starts_with("gamecraft-gate-proof 1\n"), "{proof}");
    let commit = sandbox.git(&["rev-parse", "HEAD"]);
    for line in [
        format!("tree: {tree}\n"),
        format!("commit: {commit}\n"),
        format!("toolchain: rustc {pin} (000000000 1970-01-01)\n"),
        format!("adapter: {ADAPTER}\n"),
        "step: check 0 42 0 2\n".to_owned(),
        "step: gpu-build 0 0 0 0\n".to_owned(),
        // A picture step runs one test program of one test, which names the adapter.
        "step: gpu-tests-1 0 1 0 0\n".to_owned(),
        "step: gpu-tests-4 0 1 0 0\n".to_owned(),
        "step: deny 0 0 0 0\n".to_owned(),
    ] {
        assert!(proof.contains(&line), "{proof} lacks {line:?}");
    }
    assert!(proof.contains("\ndate: 20"), "{proof}");
    assert_eq!(
        proof
            .lines()
            .filter(|line| line.starts_with("step: "))
            .count(),
        8,
        "{proof}"
    );
    // The hash of the list, as `list` gives it.
    let listed = sandbox.xtask(&["gate-proof", "list"], &[]);
    let list = String::from_utf8_lossy(&listed.stdout);
    let hash = list
        .lines()
        .find_map(|line| line.strip_prefix("list: "))
        .unwrap();
    assert!(proof.contains(&format!("list: {hash}\n")), "{proof}");
    // No host, no path, no user.
    let mut named = vec![sandbox.dir.to_string_lossy().to_string()];
    named.push(std::env::var("HOME").unwrap_or_default());
    named.push(whoami());
    for name in named.into_iter().filter(|name| !name.is_empty()) {
        assert!(!proof.contains(&name), "{proof} names {name:?}");
    }
    // What the release's job asks: good.
    let out = sandbox.check("proof.txt", &["--tree", &tree]);
    let text = printed(&out);
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("8 steps") && text.contains(ADAPTER) && text.contains(&pin),
        "{text}"
    );
}

/// What a passing test prints is captured by the harness: the proof's picture steps hand it
/// `--show-output` for that reason, and here is why. The program is this test's own, a real one
/// of libtest, asked for its one test that names an adapter: without the flag the line is in no
/// stream, with it the harness prints it after the results, as text.
#[test]
fn what_a_passing_test_prints_is_shown_by_the_harness_only_with_show_output() {
    let exe = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    let run = |extra: &[&str]| {
        let mut command = Command::new(&exe);
        command.args(["--exact", "a_picture_test_names_its_adapter"]);
        command.args(extra);
        command.env("PICTURE_ADAPTER", "the adapter of this test");
        let out = command.output().unwrap();
        assert!(out.status.success(), "{}", printed(&out));
        printed(&out)
    };
    let hidden = run(&[]);
    assert!(
        !hidden.contains("adapter: ") && hidden.contains("test result: ok. 1 passed"),
        "{hidden}"
    );
    let shown = run(&["--show-output"]);
    assert!(
        shown.contains("adapter: AdapterInfo { name: \"the adapter of this test\""),
        "{shown}"
    );
    // Still one summary line a program: the count of a step is not upset by what is shown.
    assert_eq!(
        shown
            .lines()
            .filter(|line| line.trim_start().starts_with("test result:"))
            .count(),
        1,
        "{shown}"
    );
}

/// Every picture step names one adapter in its log, and all the same one: a proof says of one
/// machine which adapter drew its pictures. A step whose log names none is refused by a sentence
/// that says so and names the step, never that the tests skipped (with
/// `GAMECRAFT_REQUIRE_GPU=1` they fail instead); two names are refused too. The first real proof
/// run (2026-12-27) passed every step and ended "no adapter was named, and the picture tests
/// need one: they skipped themselves": no log held the line, as the harness had captured it.
#[test]
fn every_picture_step_names_one_adapter_and_all_the_same_one() {
    let (sandbox, _, pin) = ready("adapters");
    // One picture step, whose tests' output the harness kept: refused, and said.
    let env = [
        ("FAKE_RUSTC_VERSION", pin.as_str()),
        ("FAKE_MUTE_STEP", "3"),
    ];
    let out = sandbox.run(&["--only", "gpu-build", "--only", "gpu-tests-3"], &env);
    let said = printed(&out);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(!sandbox.path("proof.txt").exists(), "{said}");
    assert!(
        said.contains("gpu-tests-3: passed, 1 test")
            && said.contains("no proof written:")
            && said.contains("no adapter was named in the log of `gpu-tests-3`")
            && !said.contains("skipp"),
        "{said}"
    );
    // Two of the four name none: both are named.
    let env = [
        ("FAKE_RUSTC_VERSION", pin.as_str()),
        ("FAKE_MUTE_STEP", "2,4"),
    ];
    let out = sandbox.run(&[], &env);
    let said = printed(&out);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(!sandbox.path("proof.txt").exists(), "{said}");
    assert!(
        said.contains("no adapter was named in the logs of `gpu-tests-2` and `gpu-tests-4`")
            && !said.contains("skipp"),
        "{said}"
    );
    // One step opened another adapter: the proof of one machine names one.
    let env = [
        ("FAKE_RUSTC_VERSION", pin.as_str()),
        ("FAKE_ADAPTER_SHARD", "2"),
        ("FAKE_ADAPTER_NAME", "llvmpipe (LLVM 19.0, 128 bits)"),
    ];
    let out = sandbox.run(&[], &env);
    let said = printed(&out);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(!sandbox.path("proof.txt").exists(), "{said}");
    assert!(
        said.contains("two adapters are named")
            && said.contains(&format!("`{ADAPTER}` in the logs of `gpu-tests-1`"))
            && said.contains("`llvmpipe (LLVM 19.0, 128 bits)` in the log of `gpu-tests-2`"),
        "{said}"
    );
    // A name a proof cannot hold is refused as well, said so, and never written: one with a
    // control character in it, and one longer than a line of a proof.
    let long = "x".repeat(1024);
    for (name, why) in [
        ("an adapter with a \t in its name", "control character"),
        (long.as_str(), "longer than"),
    ] {
        let env = [
            ("FAKE_RUSTC_VERSION", pin.as_str()),
            ("FAKE_ADAPTER_NAME", name),
        ];
        let out = sandbox.run(&[], &env);
        let said = printed(&out);
        assert_eq!(out.status.code(), Some(1), "{why}: {said}");
        assert!(!sandbox.path("proof.txt").exists(), "{why}: {said}");
        assert!(
            said.contains("does not read back") && said.contains(why),
            "{why}: {said}"
        );
    }
}

#[test]
fn a_failed_step_leaves_no_proof_and_what_ran_after_it_does_not_run() {
    let (sandbox, _, pin) = ready("failed");
    let env = [
        ("FAKE_RUSTC_VERSION", pin.as_str()),
        ("FAKE_FAIL", "gpu-build"),
    ];
    let out = sandbox.run(&["--jobs", "4"], &env);
    let said = printed(&out);
    assert!(!out.status.success(), "{said}");
    assert!(!sandbox.path("proof.txt").exists(), "{said}");
    assert!(said.contains("gpu-build") && said.contains("100"), "{said}");
    assert_eq!(
        said.lines()
            .filter(|line| line.contains(": not run"))
            .count(),
        4,
        "{said}"
    );
    assert!(said.contains("no proof"), "{said}");
    // A failing test is a failing step too; the steps beside it still run.
    let env = [("FAKE_RUSTC_VERSION", pin.as_str()), ("FAKE_FAIL", "ci")];
    let out = sandbox.run(&["--only", "check", "--only", "deny"], &env);
    let said = printed(&out);
    assert!(said.contains("deny") && said.contains("failed 1"), "{said}");
    assert!(
        said.contains("no proof") && !sandbox.path("proof.txt").exists(),
        "{said}"
    );
    // A step that ran and could not count a test where tests are due writes nothing either.
    let env = [("FAKE_RUSTC_VERSION", pin.as_str()), ("FAKE_FAIL", "test")];
    let out = sandbox.run(&["--only", "check"], &env);
    assert!(
        !out.status.success() && !sandbox.path("proof.txt").exists(),
        "{}",
        printed(&out)
    );
}

#[test]
fn a_try_with_some_steps_writes_a_file_that_check_refuses() {
    let (sandbox, tree, pin) = ready("try");
    let env = [("FAKE_RUSTC_VERSION", pin.as_str())];
    let out = sandbox.run(&["--only", "deny", "--only", "wasm-hash"], &env);
    let said = printed(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("try"), "{said}");
    let proof = sandbox.text("proof.txt");
    assert_eq!(
        proof
            .lines()
            .filter(|line| line.starts_with("step: "))
            .count(),
        2,
        "{proof}"
    );
    let out = sandbox.check("proof.txt", &["--tree", &tree]);
    let text = printed(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("another list"), "{text}");
}

/// Whether `a` must pass before `b` runs, from what every step of the list follows: `b`
/// follows `a`, or follows a step that must. `seen` bounds a list whose steps follow each other
/// round.
fn follows<'a>(
    after: &BTreeMap<&'a str, Vec<&'a str>>,
    a: &'a str,
    b: &'a str,
    seen: &mut BTreeSet<&'a str>,
) -> bool {
    if !seen.insert(b) {
        return false;
    }
    after.get(b).is_some_and(|before| {
        before
            .iter()
            .copied()
            .any(|step| step == a || follows(after, a, step, seen))
    })
}

/// Every step builds in a target directory of its chain, inside the clean checkout: on one
/// machine the steps would otherwise share one, and `check` links the command line again with
/// another profile while a picture test starts it by its path. Two steps that can run at the
/// same time (neither must pass before the other, as the list says) share one directory only
/// within one chain, where a step that must pass before both builds there too: the picture
/// steps share `gpu-build`'s, whose programs they run. A `CARGO_TARGET_DIR` the caller has set
/// makes none of them share again.
#[test]
fn every_step_builds_in_a_target_directory_of_its_chain_inside_the_checkout() {
    let (sandbox, tree, pin) = ready("targets");
    let elsewhere = sandbox.path("elsewhere/target");
    let env = [
        ("FAKE_RUSTC_VERSION", pin.as_str()),
        ("CARGO_TARGET_DIR", elsewhere.to_str().unwrap()),
    ];
    let out = sandbox.run(&["--jobs", "8"], &env);
    let said = printed(&out);
    assert!(out.status.success(), "{said}");
    // The list: what every step follows.
    let list = sandbox.xtask(&["gate-proof", "list"], &[]);
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    let mut after: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for line in list.lines().skip(2) {
        let columns: Vec<&str> = line.split('\t').collect();
        let (Some(name), Some(follows)) = (columns.get(1).copied(), columns.get(6).copied()) else {
            panic!("a line of the list without its columns: {line:?}")
        };
        let follows = if follows.is_empty() {
            Vec::new()
        } else {
            follows.split(',').collect()
        };
        after.insert(name, follows);
    }
    assert_eq!(after.len(), 8, "{list}");
    // What the environment of each step said when it started.
    let inside = sandbox
        .path("target/gate-proof")
        .join(&tree)
        .join("checkout/target");
    let mut target_of: BTreeMap<&str, String> = BTreeMap::new();
    for name in after.keys() {
        let recorded = sandbox.text(&format!("target-of-{name}"));
        let recorded = recorded.trim();
        assert!(
            recorded.starts_with(&format!("{}/", inside.display())),
            "`{name}` started with CARGO_TARGET_DIR `{recorded}`: not a target directory \
             inside the clean checkout"
        );
        assert!(
            !recorded.contains("elsewhere"),
            "`{name}` builds where the caller set CARGO_TARGET_DIR"
        );
        target_of.insert(name, recorded.to_owned());
    }
    let names: Vec<&str> = after.keys().copied().collect();
    for (index, a) in names.iter().enumerate() {
        for b in names.iter().skip(index + 1) {
            let (mut a_first, mut b_first) = (BTreeSet::new(), BTreeSet::new());
            let beside =
                !follows(&after, a, b, &mut a_first) && !follows(&after, b, a, &mut b_first);
            if !beside || target_of[a] != target_of[b] {
                continue;
            }
            // One chain: a step that must pass before both builds there too (the picture steps
            // run what `gpu-build` built), and it is the only one with no step before it.
            let root = names.iter().any(|r| {
                target_of[r] == target_of[a]
                    && follows(&after, r, a, &mut BTreeSet::new())
                    && follows(&after, r, b, &mut BTreeSet::new())
            });
            assert!(
                root,
                "`{a}` and `{b}` can run at the same time and both build in `{}`, and no step \
                 that must pass before both builds there",
                target_of[a]
            );
        }
    }
    for name in names.iter().filter(|name| name.starts_with("gpu-tests-")) {
        assert_eq!(
            target_of[name], target_of["gpu-build"],
            "`{name}` does not build in the target directory of the programs it runs"
        );
    }
}

/// A good proof in the sandbox: the sandbox, its tree, the pin and the proof's text.
fn good(name: &str) -> (Sandbox, String, String, String) {
    let (sandbox, tree, pin) = ready(name);
    let out = sandbox.run(&[], &[("FAKE_RUSTC_VERSION", &pin)]);
    assert!(out.status.success(), "{}", printed(&out));
    let proof = sandbox.text("proof.txt");
    (sandbox, tree, pin, proof)
}

#[test]
fn check_names_each_fault_of_a_proof() {
    let (sandbox, tree, pin, proof) = good("faults");
    // Another tree.
    let other = "0".repeat(40);
    let out = sandbox.check("proof.txt", &["--tree", &other]);
    let text = printed(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains(&other) && text.contains(&tree), "{text}");
    let list_line = proof
        .lines()
        .find(|line| line.starts_with("list: "))
        .unwrap()
        .to_owned();
    let faults = [
        (
            proof.replace(&list_line, &format!("list: {}", "0".repeat(40))),
            "another list",
        ),
        (
            proof.replace("step: deny 0 0 0 0\n", ""),
            "no result for `deny`",
        ),
        (
            format!("{proof}step: windows 0 0 0 0\n"),
            "`windows` is not a step",
        ),
        (format!("{proof}step: deny 0 0 0 0\n"), "named twice"),
        (
            proof.replace("step: deny 0 0 0 0", "step: deny 1 0 0 0"),
            "exit code 1",
        ),
        (
            proof.replace("step: check 0 42 0 2", "step: check 0 42 1 2"),
            "failed 1 test",
        ),
        (
            proof.replace("step: check 0 42 0 2", "step: check 0 0 0 0"),
            "ran no test",
        ),
        (
            proof.replace(&format!("rustc {pin}"), "rustc 9.9.9"),
            "9.9.9",
        ),
        (
            proof.replace(&format!("adapter: {ADAPTER}"), "adapter: none"),
            "no adapter",
        ),
    ];
    for (text, fault) in faults {
        sandbox.write("faulty.txt", &text);
        let out = sandbox.check("faulty.txt", &["--tree", &tree]);
        let said = printed(&out);
        assert_eq!(out.status.code(), Some(1), "{fault}: {said}\n{text}");
        assert!(
            said.contains(fault),
            "the fault `{fault}` is not named:\n{said}\n{text}"
        );
    }
}

#[test]
fn check_refuses_a_file_that_is_not_a_proof_not_text_or_too_large() {
    let (sandbox, tree, pin, proof) = good("formats");
    let faults = [
        (
            proof.replace("gamecraft-gate-proof 1", "gamecraft-gate-proof 2"),
            "format",
        ),
        (String::new(), "format"),
        (
            proof.replace("step: deny 0 0 0 0", "step: deny x 0 0 0"),
            "format",
        ),
        (proof.replace("date: ", "date: x"), "format"),
        (
            proof.replace(&format!("adapter: {ADAPTER}"), "host: an adapter"),
            "format",
        ),
        (
            proof.replace(
                "step: deny 0 0 0 0\n",
                "step: deny 0 0 0 0\nstep: deny 0 0 0 0\n",
            ),
            "twice",
        ),
        (format!("{proof}list: {}\n", "0".repeat(40)), "format"),
        (format!("{}\r\n", proof.trim_end()), "format"),
        (format!("{}\n{}", proof, "0".repeat(2000)), "format"),
    ];
    for (text, fault) in faults {
        sandbox.write("faulty.txt", &text);
        let out = sandbox.check("faulty.txt", &["--tree", &tree]);
        let said = printed(&out);
        assert_eq!(out.status.code(), Some(1), "{fault}: {said}\n{text}");
        assert!(
            said.contains(fault),
            "`{fault}` is not named:\n{said}\n{text}"
        );
    }
    // Not text.
    std::fs::write(sandbox.path("faulty.bin"), [0xff, 0xfe, 0x00, 0x80, b'\n']).unwrap();
    let out = sandbox.check("faulty.bin", &["--tree", &tree]);
    assert_eq!(out.status.code(), Some(1));
    assert!(printed(&out).contains("text"), "{}", printed(&out));
    // Far too large, text or not.
    std::fs::write(sandbox.path("faulty.big"), "a".repeat(64 * 1024 + 1)).unwrap();
    let out = sandbox.check("faulty.big", &["--tree", &tree]);
    assert_eq!(out.status.code(), Some(1));
    assert!(printed(&out).contains("large"), "{}", printed(&out));
    // A file that is not there, a tree that is not an id, a tree not given.
    let out = sandbox.check("nowhere.txt", &["--tree", &tree]);
    assert_eq!(out.status.code(), Some(1));
    assert!(printed(&out).contains("nowhere.txt"), "{}", printed(&out));
    let out = sandbox.check("proof.txt", &["--tree", "not-an-id"]);
    assert_eq!(out.status.code(), Some(2), "{}", printed(&out));
    let out = sandbox.check("proof.txt", &[]);
    assert_eq!(out.status.code(), Some(2), "{}", printed(&out));
    let out = sandbox.check("proof.txt", &["--tree", &tree, "--extra"]);
    assert_eq!(out.status.code(), Some(2), "{}", printed(&out));
    // The pin is in the proof, and the proof is still good.
    assert!(proof.contains(&format!("rustc {pin}")));
    assert!(
        sandbox
            .check("proof.txt", &["--tree", &tree])
            .status
            .success()
    );
}

#[test]
fn check_reads_what_it_is_given_and_never_panics() {
    let (sandbox, tree, _, proof) = good("hostile");
    let bytes = proof.as_bytes();
    let mut inputs: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0u8; 70_000],
        (0..=255u8).collect(),
        b"\0".repeat(1000),
        "gamecraft-gate-proof 1\nstep: \n".as_bytes().to_vec(),
        format!("{}\n", "step: a -1 999999999999999999999 0 0\n".repeat(50)).into_bytes(),
        format!("step: {}\n", "x".repeat(5000)).into_bytes(),
        format!("list: {}\n", "f".repeat(40)).into_bytes(),
        "gamecraft-gate-proof 1\nadapter: \u{7f}\u{1b}[31m\n"
            .as_bytes()
            .to_vec(),
    ];
    // The good one with a byte taken out, and a long one put in, at every step.
    for at in (0..bytes.len()).step_by(37) {
        let mut cut = bytes.to_vec();
        cut.remove(at);
        inputs.push(cut);
        let mut spliced = bytes.to_vec();
        spliced.insert(at, b' ');
        inputs.push(spliced);
        let mut flooded = bytes.to_vec();
        flooded.insert(at, b'\n');
        inputs.push(flooded);
    }
    for (index, input) in inputs.iter().enumerate() {
        let file = format!("hostile-{index}.txt");
        std::fs::write(sandbox.path(&file), input).unwrap();
        let out = sandbox.check(&file, &["--tree", &tree]);
        let code = out.status.code();
        assert!(
            matches!(code, Some(1) | Some(2) | Some(0)),
            "{file}: the process ended with {code:?}: {}\n{:?}",
            printed(&out),
            &input[..input.len().min(80)]
        );
    }
}

/// Git's identity for the commands `publish` prints and for commits made by hand, as an
/// environment: the tests run with no configuration of git's own.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Gate proof"),
    ("GIT_AUTHOR_EMAIL", "gamecraft@example.com"),
    ("GIT_COMMITTER_NAME", "Gate proof"),
    ("GIT_COMMITTER_EMAIL", "gamecraft@example.com"),
];

/// A command in `dir` with `env` beside, and git's configuration left out.
fn in_dir(dir: &Path, program: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .envs(IDENTITY)
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

/// Git in `dir`: its standard output, and it must succeed.
fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = in_dir(dir, "git", args, &[]);
    assert!(
        out.status.success(),
        "git {} in {} failed: {}",
        args.join(" "),
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A bare repository as the origin of the sandbox's repository, with its branch on it.
fn with_origin(sandbox: &Sandbox) -> PathBuf {
    let bare = sandbox.path("origin.git");
    let out = in_dir(
        &sandbox.dir,
        "git",
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
        &[],
    );
    assert!(out.status.success());
    let bare = std::fs::canonicalize(&bare).unwrap();
    sandbox.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    sandbox.git(&["push", "-q", "origin", "main"]);
    bare
}

/// A fresh clone of `bare` in the sandbox: where the release's job runs.
fn clone_of(sandbox: &Sandbox, bare: &Path) -> PathBuf {
    let clone = sandbox.path("clone");
    git_in(
        &sandbox.dir,
        &["clone", "-q", bare.to_str().unwrap(), "clone"],
    );
    clone
}

/// Puts the proof of `tree` on the remote of `dir` as the commands of `publish` do.
fn push_proof(sandbox: &Sandbox, dir: &Path, proof: &str) {
    std::fs::write(dir.join("gate-proof.txt"), proof).unwrap();
    let out = sandbox.xtask(&["gate-proof", "publish", "gate-proof.txt"], &[]);
    assert!(out.status.success(), "{}", printed(&out));
    let script = String::from_utf8_lossy(&out.stdout).into_owned();
    let out = in_dir(dir, "sh", &["-c", &script], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn publish_prints_commands_whose_ref_holds_the_proof_and_nothing_else() {
    let (sandbox, tree, _, proof) = good("publish");
    let out = sandbox.xtask(&["gate-proof", "publish", "proof.txt"], &[]);
    let script = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{}{script}", printed(&out));
    assert!(
        script.contains(&format!("refs/gate-proofs/{tree}")) && script.contains("git push"),
        "{script}"
    );
    let bare = with_origin(&sandbox);
    let refs_before = git_in(&bare, &["for-each-ref"]);
    assert!(!refs_before.contains("gate-proofs"), "{refs_before}");
    push_proof(&sandbox, &sandbox.dir, &proof);
    // One commit of one file on the ref, and the branch as it was.
    let refs = git_in(
        &bare,
        &["for-each-ref", "--format=%(refname) %(objecttype)"],
    );
    assert_eq!(
        refs,
        format!("refs/gate-proofs/{tree} commit\nrefs/heads/main commit"),
        "{refs}"
    );
    let files = git_in(
        &bare,
        &[
            "ls-tree",
            "--name-only",
            &format!("refs/gate-proofs/{tree}"),
        ],
    );
    assert_eq!(files, "gate-proof.txt", "{files}");
    // A proof that is not good is not published, and nothing is printed to run.
    sandbox.write(
        "bad.txt",
        &proof.replace("step: deny 0 0 0 0", "step: deny 1 0 0 0"),
    );
    let out = sandbox.xtask(&["gate-proof", "publish", "bad.txt"], &[]);
    assert!(
        !out.status.success() && printed(&out).contains("exit code 1"),
        "{}",
        printed(&out)
    );
    assert!(out.stdout.is_empty(), "{}", printed(&out));
    let out = sandbox.xtask(&["gate-proof", "publish", "nowhere.txt"], &[]);
    assert_eq!(out.status.code(), Some(1));
    let out = sandbox.xtask(&["gate-proof", "publish", "proof.txt", "--push"], &[]);
    assert_eq!(out.status.code(), Some(2));
}

/// The script of the release's `proof` job (`.github/scripts/gate-proof.sh`) in `dir`, a
/// checkout whose origin holds the proofs: what it wrote to the file `$GITHUB_OUTPUT` names,
/// then what it printed. The script must end well: a proof that is missing or wrong is a
/// decision, not an error.
fn release_script(sandbox: &Sandbox, dir: &Path) -> (String, String) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/scripts/gate-proof.sh");
    let script = std::fs::canonicalize(&script).unwrap();
    let output = dir.join("output.txt");
    // A step of a job writes its outputs once: every call starts with no file.
    let _ = std::fs::remove_file(&output);
    let out = in_dir(
        dir,
        "sh",
        &[script.to_str().unwrap()],
        &[
            ("GITHUB_OUTPUT", output.to_str().unwrap()),
            // `cargo xtask` on a runner prints its building on standard error, three lines
            // and more; the stand-in does too.
            (
                "GATE_PROOF_XTASK",
                stand_in_xtask(sandbox).to_str().unwrap(),
            ),
        ],
    );
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success(),
        "the script ended with {:?}: {printed}",
        out.status.code()
    );
    let written = std::fs::read_to_string(&output).unwrap_or_default();
    (written, printed)
}

/// A script that stands in for `cargo xtask`: the built xtask, with three lines on standard
/// error first, as cargo prints while it builds.
fn stand_in_xtask(sandbox: &Sandbox) -> std::path::PathBuf {
    let path = sandbox.path("xtask-with-noise.sh");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho '   Compiling xtask v0.1.0' >&2\necho '    Finished dev profile' >&2\n\
             echo '     Running `cargo xtask`' >&2\nexec {} \"$@\"\n",
            sandbox.xtask.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    path
}

/// A repository of one commit holding `file` with `content`, pushed as a proof ref: what a
/// broken proof on the remote is.
fn push_file_as_proof(sandbox: &Sandbox, bare: &Path, tree: &str, file: &str, content: &[u8]) {
    let dir = sandbox.path(&format!("orphan-{tree}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git_in(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join(file), content).unwrap();
    git_in(&dir, &["add", "."]);
    git_in(&dir, &["commit", "-q", "-m", "a file under a proof's name"]);
    git_in(
        &dir,
        &[
            // Forced: the ref holds a proof, which a broken one replaces, as a remade one does.
            "push",
            "-q",
            "--force",
            bare.to_str().unwrap(),
            &format!("HEAD:refs/gate-proofs/{tree}"),
        ],
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_release_script_stands_in_on_a_good_proof_and_never_on_a_missing_other_or_broken_one() {
    let (sandbox, tree, _, proof) = good("release-script");
    let bare = with_origin(&sandbox);
    push_proof(&sandbox, &sandbox.dir, &proof);
    let clone = clone_of(&sandbox, &bare);
    assert_eq!(git_in(&clone, &["rev-parse", "HEAD^{tree}"]), tree);
    // Good: the gate is skipped, and the job says which proof stood in.
    let (written, printed) = release_script(&sandbox, &clone);
    assert!(written.contains("good=true\n"), "{written}");
    let stood_in: Vec<&str> = written
        .lines()
        .filter(|line| !line.starts_with("good="))
        .collect();
    let [stood_in] = <[&str; 1]>::try_from(stood_in.as_slice()).unwrap_or_else(|_| {
        panic!("what the job outputs must be `good=` and one line `stood_in=`, not {stood_in:?}")
    });
    assert!(
        stood_in.starts_with(&format!(
            "stood_in=The proof stands for tree {tree}: 8 steps, made with"
        )),
        "{stood_in}"
    );
    assert!(
        printed.contains("Compiling") && printed.contains("The proof stands in"),
        "{printed}"
    );
    // A later commit: its tree has no proof.
    std::fs::write(clone.join("ANOTHER.md"), "later\n").unwrap();
    git_in(&clone, &["add", "ANOTHER.md"]);
    git_in(&clone, &["commit", "-q", "-m", "a later commit"]);
    let other = git_in(&clone, &["rev-parse", "HEAD^{tree}"]);
    let (written, printed) = release_script(&sandbox, &clone);
    assert!(written.contains("good=false\n"), "{written}");
    assert!(
        !written.contains("good=true") && printed.contains("No proof"),
        "{printed}"
    );
    // The proof of another tree under this tree's ref.
    git_in(
        &clone,
        &["fetch", "-q", "origin", &format!("refs/gate-proofs/{tree}")],
    );
    git_in(
        &clone,
        &[
            "push",
            "-q",
            "origin",
            &format!("FETCH_HEAD:refs/gate-proofs/{other}"),
        ],
    );
    let (written, printed) = release_script(&sandbox, &clone);
    assert!(
        written.contains("good=false\n") && !written.contains("good=true"),
        "{written}"
    );
    assert!(
        printed.contains(&tree) && printed.contains(&other),
        "{printed}"
    );
    // A file that is no proof, one that is far too large, and one of another name.
    for (file, content, word) in [
        ("gate-proof.txt", &b"not a proof\n"[..], "format"),
        ("gate-proof.txt", &vec![b'a'; 70_000][..], "large"),
        (
            "elsewhere.txt",
            &b"proof of nothing\n"[..],
            "gate-proof.txt",
        ),
    ] {
        push_file_as_proof(&sandbox, &bare, &other, file, content);
        let (written, printed) = release_script(&sandbox, &clone);
        assert!(written.contains("good=false\n"), "{word}: {written}");
        assert!(
            !written.contains("good=true") && printed.contains(word),
            "{word}: {printed}"
        );
    }
}

#[test]
fn list_says_the_gate_and_the_command_needs_its_arguments() {
    let (sandbox, _, _) = ready("list");
    let out = sandbox.xtask(&["gate-proof", "list"], &[]);
    let list = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{list}");
    let lines: Vec<&str> = list.lines().collect();
    assert!(lines[0].starts_with("toolchain: "), "{list}");
    assert!(lines[0].contains('.'), "{list}");
    assert!(
        lines[1].starts_with("list: ") && lines[1].len() == "list: ".len() + 40,
        "{list}"
    );
    assert_eq!(lines.len(), 2 + 8, "{list}");
    for step in [
        "check",
        "gpu-build",
        "gpu-tests-1",
        "gpu-tests-4",
        "wasm-hash",
        "deny",
        "cargo xtask ci --no-gpu-tests",
        "cargo deny --log-level warn --manifest-path ./Cargo.toml --all-features check",
    ] {
        assert!(
            lines.iter().any(|line| line.contains(step)),
            "{step}:\n{list}"
        );
    }
    // ci.yml's shards are not steps by their own names, and native-audio is a job of the
    // release, not of the proof. The picture steps divide the tests in four.
    assert!(
        !list.contains("gpu-tests 1/16") && !list.contains("native-audio"),
        "{list}"
    );
    assert!(list.contains("--shard 4/4"), "{list}");
    assert!(
        !list.contains(&sandbox.dir.to_string_lossy().to_string()),
        "{list}"
    );
    for args in [
        vec!["gate-proof"],
        vec!["gate-proof", "sign", "proof.txt"],
        vec!["gate-proof", "list", "--more"],
        vec!["gate-proof", "check"],
        vec!["gate-proof", "publish"],
    ] {
        let out = sandbox.xtask(&args, &[]);
        assert_eq!(out.status.code(), Some(2), "{}", printed(&out));
    }
    let out = sandbox.xtask(&["gate-proof"], &[]);
    assert!(
        printed(&out).contains("usage: cargo xtask gate-proof <list|run|check|publish>"),
        "{}",
        printed(&out)
    );
}
