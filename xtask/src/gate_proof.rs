//! `cargo xtask gate-proof list | run | check | publish`: the proof that the full gate ran on
//! a tree before its release, so that the release need not run it again on GitHub
//! (docs/releasing.md, *The gate proof*; docs/decisions.md, 2026-12-27).
//!
//! [`steps`] is the one list of what the gate is, kept equal to ci.yml by a test of
//! `workflows.rs`. The proof is bound to the tree and names no host, path, user or job.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::gpu_tests::SHARD_COUNT;
use std::sync::mpsc;
use std::thread;

pub(crate) const CI_YML: &str = include_str!("../../.github/workflows/ci.yml");
pub(crate) const RELEASE_YML: &str = include_str!("../../.github/workflows/release.yml");

/// The first line of a proof, with the version of its format.
pub const FORMAT: &str = "gamecraft-gate-proof 1";
/// What the proof says when no step opened an adapter.
const NO_ADAPTER: &str = "none";
/// What the picture steps hand the harness of their test programs after `--`: libtest's
/// `--show-output`. The tests print the adapter they open as VisionCraft's `headless_device`
/// does, with `eprintln!`, and the harness captures what a passing test prints: the first real
/// proof run (2026-12-27) passed every step and named no adapter, as no log held the line. With
/// the flag the harness prints, after a program's results, what the tests that passed printed
/// (as text, whatever was not UTF-8 replaced), and [`adapter_of`] reads the line from the
/// step's log. The name thereby comes from what ran, not from a guess of xtask's. What is shown
/// cannot pose as a program's summary to [`count_tests`] unless a test prints a line the
/// harness itself prints; none of the picture tests prints what it captures from another
/// program. ci.yml hands nothing: nobody reads a shard's log for a name.
const SHOW_OUTPUT: &str = " -- --show-output";
/// A proof is a small text file: one over this size is not read.
const MAX_BYTES: u64 = 64 * 1024;
/// No line of a proof is longer.
const MAX_LINE: usize = 1024;
/// The most steps at a time.
const MAX_JOBS: usize = 64;

pub const USAGE: &str = "usage: cargo xtask gate-proof <list|run|check|publish>
  list                 the steps of the gate as ci.yml runs them for a release, the Rust version \
the workflows pin, and the hash of the list
  run --out <file> [--jobs N] [--only <step>]...
                       the proof of HEAD's tree: refuses a dirty tree and a toolchain that is \
not the pinned one, checks the tree out clean inside the target directory, runs every step \
there (each chain of steps in a target directory of its own) and keeps all the results, and \
writes the file only when all passed; --jobs runs independent steps side by side, N at a \
time; --only is a try with some of them, whose file `check` refuses
  check <file> --tree <id>
                       whether the proof stands for that tree: a sentence per fault and exit 1, \
or the sentence of the proof and exit 0
  publish <file>       the git commands that put a good proof on refs/gate-proofs/<tree>; \
nothing is run, the push is yours";

/// The Rust version every workflow asks for: the `toolchain: "x.y.z"` of ci.yml and of
/// release.yml, which are one (docs/decisions.md, 2026-12-25). A proof made with another is
/// refused.
pub fn pinned_toolchain() -> Result<String, String> {
    let mut found: Vec<&str> = Vec::new();
    for text in [CI_YML, RELEASE_YML] {
        for line in text.lines() {
            if let Some(version) = line
                .trim()
                .strip_prefix("toolchain: \"")
                .and_then(|rest| rest.strip_suffix('"'))
            {
                found.push(version);
            }
        }
    }
    let Some(first) = found.first() else {
        return Err(
            "no workflow names its Rust version (`toolchain: \"x.y.z\"`), so none is pinned."
                .to_owned(),
        );
    };
    if let Some(other) = found.iter().find(|version| *version != first) {
        return Err(format!(
            "the workflows name two Rust versions, {first} and {other}: a release is built by \
             the compiler its tests ran on, so there is one."
        ));
    }
    Ok((*first).to_owned())
}

/// What the cargo-deny action runs for `command: check`: its `action.yml` gives its `arguments`
/// (`--all-features`), its `log-level` (`warn`) and its `manifest-path` (`./Cargo.toml`) by
/// default. The proof's step runs the same, so it is neither more nor less.
const DENY: &str = "cargo deny --log-level warn --manifest-path ./Cargo.toml --all-features check";

/// How a step runs on GitHub: the text of its `run:` line in ci.yml, or the action that runs
/// it. A test keeps this equal to the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InCi {
    /// What the `run:` line says, once the job's environment is set.
    Run(String),
    /// `cargo deny` through the cargo-deny action, with the arguments of its defaults.
    DenyAction,
}

impl InCi {
    fn text(&self) -> String {
        match self {
            InCi::Run(text) => text.clone(),
            InCi::DenyAction => DENY.to_owned(),
        }
    }
}

/// One step of the gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The job of ci.yml it belongs to.
    pub job: &'static str,
    /// Its name in the proof.
    pub name: &'static str,
    /// How ci.yml runs it.
    pub ci: InCi,
    /// What runs in the clean checkout of a proof, with `{gpu}` the folder of the picture
    /// binaries. It is in the hash of the list: a command that changed is another list.
    pub command: String,
    /// Test programs run in it: a proof where it ran none is refused.
    pub tests: bool,
    /// It opens a graphics adapter: a proof is refused of which a picture step's log names
    /// none, or two name different ones ([`adapters`]).
    pub gpu: bool,
    /// Its environment, as ci.yml sets it.
    pub env: &'static [(&'static str, &'static str)],
    /// The steps that must pass before it runs.
    pub after: &'static [&'static str],
    /// The name of the target directory its chain builds in: a folder of this name under the
    /// clean checkout's `target/` ([`step_env`]). Steps that run what another built share one:
    /// the picture tests run the programs `gpu-build` built there, by the path cargo gave them.
    /// Chains that can run beside each other never do. On GitHub every job is a machine of its
    /// own; here `--jobs` runs them on one, and in one target directory `check` built the
    /// command line again with another profile while a picture test started it by its path
    /// (the first real run, 2026-12-27). It says where a step builds, not what runs, so the
    /// hash of the list is not taken over it.
    pub target: &'static str,
}

const REQUIRE_BOTH: &[(&str, &str)] = &[
    ("GAMECRAFT_REQUIRE_CLI", "1"),
    ("GAMECRAFT_REQUIRE_GPU", "1"),
];
const SHARD: &[(&str, &str)] = &[("GAMECRAFT_REQUIRE_GPU", "1"), ("RUST_TEST_THREADS", "2")];

/// The `run:` line of the picture shards of ci.yml, as the job writes it: `N` of its shard
/// count, which [`SHARD_COUNT`] keeps equal to the file's matrix.
fn shard_ci() -> String {
    format!(
        "./gpu-artifacts/xtask gpu-tests --shard ${{{{ matrix.shard }}}}/{SHARD_COUNT} \
         --prebuilt gpu-artifacts"
    )
}

/// How many steps the proof splits the picture tests into. ci.yml's shards spread the same
/// tests over machines; here they run on one machine, in four steps, so that `--jobs` runs
/// them side by side. Together the steps are every shard of ci.yml: a test keeps that.
pub const PICTURE_STEPS: usize = 4;

/// The name of picture step `n`: `gpu-tests-N`.
fn picture_name(n: usize) -> &'static str {
    match n {
        1 => "gpu-tests-1",
        2 => "gpu-tests-2",
        3 => "gpu-tests-3",
        _ => "gpu-tests-4",
    }
}

/// The command of picture step `n` of [`PICTURE_STEPS`]: `--shard N/M` divides the picture
/// binaries of `gpu_tests` over M parts, so the steps together run each once; what follows
/// `--` goes to the harness of every program ([`SHOW_OUTPUT`]).
fn picture_command(n: usize, m: usize) -> String {
    format!("{{gpu}}/xtask gpu-tests --shard {n}/{m} --prebuilt {{gpu}}{SHOW_OUTPUT}")
}

/// The gate the proof covers: the jobs of ci.yml that are not a pull request's, minus
/// `native-audio`, a job of the release (docs/decisions.md, 2026-12-27).
pub fn steps() -> Vec<Step> {
    let mut steps = vec![
        Step {
            job: "check",
            name: "check",
            ci: InCi::Run("cargo xtask ci --no-gpu-tests".to_owned()),
            command: "cargo xtask ci --no-gpu-tests".to_owned(),
            tests: true,
            gpu: false,
            env: REQUIRE_BOTH,
            after: &[],
            target: "check",
        },
        Step {
            job: "gpu-build",
            name: "gpu-build",
            ci: InCi::Run("cargo xtask gpu-build gpu-artifacts".to_owned()),
            command: "cargo xtask gpu-build {gpu}".to_owned(),
            tests: false,
            gpu: false,
            env: &[],
            after: &[],
            target: "gpu",
        },
    ];
    for n in 1..=PICTURE_STEPS {
        steps.push(Step {
            job: "gpu-tests",
            name: picture_name(n),
            ci: InCi::Run(shard_ci()),
            command: picture_command(n, PICTURE_STEPS),
            tests: true,
            gpu: true,
            env: SHARD,
            after: &["gpu-build"],
            target: "gpu",
        });
    }
    steps.extend([
        Step {
            job: "wasm-hash",
            name: "wasm-hash",
            ci: InCi::Run("cargo xtask wasm-hash".to_owned()),
            command: "cargo xtask wasm-hash".to_owned(),
            tests: false,
            gpu: false,
            env: &[],
            after: &[],
            target: "wasm-hash",
        },
        Step {
            job: "deny",
            name: "deny",
            ci: InCi::DenyAction,
            command: DENY.to_owned(),
            tests: false,
            gpu: false,
            env: &[],
            after: &[],
            target: "deny",
        },
    ]);
    steps
}

/// The environment a step starts with: what ci.yml gives it ([`Step::env`]) and
/// `CARGO_TARGET_DIR`, the target directory of its chain inside `checkout`
/// ([`Step::target`]). It is set here, once, for every step: an inherited `CARGO_TARGET_DIR` of
/// the caller is thereby never where a step builds, and two chains that run side by side never
/// share one. Inside the workspace the directory must be: `gpu-build` keeps the programs of the
/// list by their path from it (`gpu_tests::build`). Under the checkout's `target/` it goes, where
/// every test that walks the tree already expects cargo's.
pub(crate) fn step_env(step: &Step, checkout: &Path) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = step
        .env
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    env.push((
        "CARGO_TARGET_DIR".to_owned(),
        checkout
            .join("target")
            .join(step.target)
            .display()
            .to_string(),
    ));
    env
}

/// The text the hash of the list is taken over: every step with what the proof claims of it
/// (its job, its name, how ci.yml runs it, what runs on the build server, whether tests are
/// due, whether it opens an adapter, its environment and what it follows). The command names
/// no path but `{gpu}`; nothing of a machine is in it. Nor is the target directory of a step's
/// chain ([`Step::target`]): the hash says what runs, not where a step builds, and a directory
/// renamed or moved leaves every proof standing.
pub fn list_text(steps: &[Step]) -> String {
    steps
        .iter()
        .map(|step| {
            let mut env: Vec<String> = step
                .env
                .iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect();
            env.sort();
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                step.job,
                step.name,
                step.ci.text(),
                step.command,
                step.tests,
                step.gpu,
                env.join(","),
                step.after.join(",")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The hash of the list, as the proof names it and `check` compares it: git's own over the
/// list's text (`git hash-object --stdin`), the id of the text as a blob. A list that changed
/// in any way has another one.
pub fn list_hash(steps: &[Step]) -> Result<String, String> {
    // Asked in a folder of its own: `hash-object` needs no repository, and the one of the
    // current folder may be a worktree whose git directory is elsewhere.
    let empty = std::env::temp_dir();
    let mut command = Command::new("git");
    command
        .args(["hash-object", "--stdin"])
        .current_dir(empty)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start `git hash-object`: {error}"))?;
    let text = list_text(steps);
    child
        .stdin
        .take()
        .ok_or_else(|| "could not write to `git hash-object`".to_owned())?
        .write_all(text.as_bytes())
        .map_err(|error| format!("could not give the list to `git hash-object`: {error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("`git hash-object` did not end: {error}"))?;
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || !is_id(&id) {
        return Err(format!(
            "`git hash-object --stdin` gave `{id}`, which is not an id."
        ));
    }
    Ok(id)
}

/// The version in a toolchain as `rustc --version` prints it: `rustc x.y.z (hash date)`.
pub fn version_of(toolchain: &str) -> Option<&str> {
    let mut words = toolchain.split_whitespace();
    if words.next() != Some("rustc") {
        return None;
    }
    let version = words.next()?;
    let parts: Vec<&str> = version.split('.').collect();
    let well = parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    well.then_some(version)
}

/// `rustc --version` as it prints it, of the toolchain on this machine.
fn rustc_version() -> Result<String, String> {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let output = Command::new(&rustc)
        .arg("--version")
        .output()
        .map_err(|error| format!("could not start `{rustc} --version`: {error}"))?;
    if !output.status.success() {
        return Err(format!("`{rustc} --version` failed ({}).", output.status));
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if version_of(&version).is_none() {
        return Err(format!(
            "`{rustc} --version` printed `{version}`, which does not start with `rustc x.y.z`."
        ));
    }
    Ok(version)
}

/// Now, as the proof dates itself: `YYYY-MM-DDTHH:MM:SSZ`, of `date -u` (POSIX), so that no
/// calendar is written here.
fn utc_now() -> Result<String, String> {
    let out = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .map_err(|error| format!("could not start `date`: {error}"))?;
    let date = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || !is_date(&date) {
        return Err(format!("`date -u` gave `{date}`, which is not a date."));
    }
    Ok(date)
}

/// Whether `text` is the id git gives a commit or a tree: 40 lower-case hex digits.
fn is_id(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The result of one step as the proof names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StepResult {
    /// How the step ended: its exit code (128 and the signal's number when one ended it).
    pub exit: i32,
    /// The tests that ran, the ones that passed and the ones that failed.
    pub run: u32,
    pub failed: u32,
    /// The tests the harness ignored.
    pub skipped: u32,
}

/// A proof: what its file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    pub tree: String,
    pub commit: String,
    pub date: String,
    pub toolchain: String,
    pub adapter: String,
    /// The hash of the list the proof was made with.
    pub list: String,
    pub steps: Vec<(String, StepResult)>,
}

/// The keys of a proof's header, in their order.
const KEYS: [&str; 6] = ["tree", "commit", "date", "toolchain", "adapter", "list"];

impl Proof {
    /// The proof as its file: `FORMAT`, the header, then a `step:` line a step.
    pub fn to_text(&self) -> String {
        let mut text = format!("{FORMAT}\n");
        for (key, value) in [
            ("tree", &self.tree),
            ("commit", &self.commit),
            ("date", &self.date),
            ("toolchain", &self.toolchain),
            ("adapter", &self.adapter),
            ("list", &self.list),
        ] {
            text.push_str(&format!("{key}: {value}\n"));
        }
        for (name, result) in &self.steps {
            text.push_str(&format!(
                "step: {name} {} {} {} {}\n",
                result.exit, result.run, result.failed, result.skipped
            ));
        }
        text
    }

    /// The proof in `text`, or why `text` is not one. `text` is hostile: nothing here trusts it.
    pub fn parse(text: &str) -> Result<Proof, String> {
        if text
            .bytes()
            .any(|byte| byte.is_ascii_control() && byte != b'\n')
        {
            return Err(
                "a line ends with a carriage return, or a control character is in it".to_owned(),
            );
        }
        let mut lines = text.lines();
        if lines.next() != Some(FORMAT) {
            return Err(format!("the first line is not `{FORMAT}`"));
        }
        let mut header: Vec<(&str, String)> = Vec::new();
        let mut steps = Vec::new();
        for (index, line) in lines.enumerate() {
            let place = index + 2;
            if line.len() > MAX_LINE {
                return Err(format!("line {place} is longer than {MAX_LINE} characters"));
            }
            if let Some(value) = line.strip_prefix("step: ") {
                let step = parse_step(value).map_err(|why| format!("line {place}: {why}"))?;
                if steps.iter().any(|(name, _)| *name == step.0) {
                    return Err(format!(
                        "line {place}: the step `{}` is named twice",
                        step.0
                    ));
                }
                steps.push(step);
                continue;
            }
            let Some((key, value)) = line.split_once(": ") else {
                return Err(format!(
                    "line {place} is neither the header's `key: value` nor a `step:`"
                ));
            };
            if !KEYS.contains(&key) {
                return Err(format!("line {place}: `{key}` is not a key of a proof"));
            }
            if value.is_empty() {
                return Err(format!("line {place}: `{key}` has no value"));
            }
            if !steps.is_empty() {
                return Err(format!("line {place}: a key after the steps"));
            }
            header.push((key, value.to_owned()));
        }
        let value = |at: usize| header.get(at).map_or("", |(_, value)| value.as_str());
        for ((key, _), expected) in header.iter().zip(KEYS) {
            if *key != expected {
                return Err(format!("the key `{key}` stands where `{expected}` is due"));
            }
        }
        if header.len() != KEYS.len() {
            return Err(format!(
                "the header names {} keys, not {}",
                header.len(),
                KEYS.len()
            ));
        }
        let proof = Proof {
            tree: value(0).to_owned(),
            commit: value(1).to_owned(),
            date: value(2).to_owned(),
            toolchain: value(3).to_owned(),
            adapter: value(4).to_owned(),
            list: value(5).to_owned(),
            steps,
        };
        if !is_id(&proof.tree) || !is_id(&proof.commit) {
            return Err("the tree and the commit are not each 40 lower-case hex digits".to_owned());
        }
        if !is_date(&proof.date) {
            return Err(format!(
                "the date `{}` is not YYYY-MM-DDTHH:MM:SSZ",
                proof.date
            ));
        }
        if version_of(&proof.toolchain).is_none() {
            return Err(format!(
                "the toolchain `{}` does not start with `rustc x.y.z`",
                proof.toolchain
            ));
        }
        if !is_id(&proof.list) {
            return Err("the hash of the list is not 40 lower-case hex digits".to_owned());
        }
        if proof.steps.is_empty() {
            return Err("no step is named".to_owned());
        }
        Ok(proof)
    }
}

/// A `step:` line's value: the name of the step, its exit code, the tests that ran, the ones
/// that failed and the ones the harness ignored.
fn parse_step(value: &str) -> Result<(String, StepResult), String> {
    let mut words = value.split(' ');
    let name = words
        .next()
        .filter(|name| !name.is_empty())
        .ok_or("no name")?;
    let number = |word: Option<&str>, what: &str| -> Result<u32, String> {
        word.ok_or_else(|| format!("`{name}` has no {what}"))?
            .parse::<u32>()
            .map_err(|_| format!("`{name}` has a {what} that is not a number"))
    };
    let exit = words
        .next()
        .ok_or_else(|| format!("`{name}` has no exit code"))?
        .parse::<i32>()
        .map_err(|_| format!("`{name}` has an exit code that is not a number"))?;
    let result = StepResult {
        exit,
        run: number(words.next(), "count of tests run")?,
        failed: number(words.next(), "count of tests failed")?,
        skipped: number(words.next(), "count of tests ignored")?,
    };
    if words.next().is_some() {
        return Err(format!("`{name}` has more than the four numbers of a step"));
    }
    if result.failed > result.run || result.skipped > result.run.saturating_sub(result.failed) {
        return Err(format!(
            "`{name}` says {result:?}: more tests failed or were ignored than ran"
        ));
    }
    Ok((name.to_owned(), result))
}

/// `YYYY-MM-DDTHH:MM:SSZ`: the shape of the date, its digits where digits belong and nothing
/// else. Whether it is a real instant is not the proof's to guard (it is written by `date`).
fn is_date(text: &str) -> bool {
    const SHAPE: &[u8] = b"0000-00-00T00:00:00Z";
    text.len() == SHAPE.len()
        && text.bytes().zip(SHAPE).all(|(byte, slot)| {
            if *slot == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == *slot
            }
        })
}

/// A fault of a proof, in a sentence.
type Fault = String;

/// The command line of a command cannot be read: exit 2, with the usage.
struct Usage(String);

impl From<String> for Usage {
    fn from(why: String) -> Self {
        Usage(why)
    }
}

/// Whether the proof stands for `tree`: the sentences of every fault there is, or the sentence
/// of the proof. `steps` is the list of today, the pin the toolchain the workflows name. Of the
/// adapter the proof has one word, and that is what is judged here; what the steps named is
/// known where they ran ([`adapters`]).
pub fn faults(proof: &Proof, tree: &str, steps: &[Step], pin: &str) -> (Vec<Fault>, String) {
    let (mut faults, sentence) = step_faults(proof, tree, steps, pin);
    if step_gpu(steps) && proof.adapter == NO_ADAPTER {
        faults.push(
            "the proof names no adapter, and a picture step opens one: a proof says which drew \
             its pictures."
                .to_owned(),
        );
    }
    (faults, sentence)
}

/// [`faults`] without the adapter: the tree, the list, every step and the toolchain.
fn step_faults(proof: &Proof, tree: &str, steps: &[Step], pin: &str) -> (Vec<Fault>, String) {
    let mut faults = Vec::new();
    if proof.tree != tree {
        faults.push(format!(
            "the proof is of tree {}, not of {tree}: one gate on one tree.",
            proof.tree
        ));
    }
    let Ok(hash) = list_hash(steps) else {
        faults
            .push("the list could not be hashed, so no proof can be compared with it.".to_owned());
        return (faults, String::new());
    };
    if proof.list != hash {
        faults.push(format!(
            "the proof is of another list ({}), not of this one ({hash}): a step was added, \
             removed or changed since it was made, or the file is of fewer steps (`--only`).",
            proof.list
        ));
    }
    let names: Vec<&str> = steps.iter().map(|step| step.name).collect();
    for (name, _) in &proof.steps {
        if !names.contains(&name.as_str()) {
            faults.push(format!("`{name}` is not a step of the gate."));
        }
    }
    for step in steps {
        match proof.steps.iter().find(|(name, _)| name == step.name) {
            None => faults.push(format!(
                "no result for `{}`: the proof names every step.",
                step.name
            )),
            Some((_, result)) => {
                if result.exit == NOT_RUN {
                    faults.push(format!(
                        "`{}` did not run: a step it follows did not pass.",
                        step.name
                    ));
                } else if result.exit != 0 {
                    faults.push(format!(
                        "`{}` ended with exit code {}: it did not pass.",
                        step.name, result.exit
                    ));
                }
                if result.failed > 0 {
                    faults.push(format!(
                        "`{}` failed {} test{}.",
                        step.name,
                        result.failed,
                        if result.failed == 1 { "" } else { "s" }
                    ));
                }
                if step.tests && result.run == 0 {
                    faults.push(format!(
                        "`{}` ran no test although tests are due of it.",
                        step.name
                    ));
                }
            }
        }
    }
    if !proof.toolchain.starts_with(&format!("rustc {pin} ")) {
        faults.push(format!(
            "the proof was made with `{}`, and the workflows pin Rust {pin}.",
            proof.toolchain
        ));
    }
    let count = proof.steps.len();
    let sentence = format!(
        "The proof stands for tree {}: {} step{}, made with {} on {}, adapter: {}.",
        proof.tree,
        count,
        if count == 1 { "" } else { "s" },
        version_of(&proof.toolchain).unwrap_or("?"),
        proof.date,
        proof.adapter
    );
    (faults, sentence)
}

/// Whether a step of the list opens an adapter.
fn step_gpu(steps: &[Step]) -> bool {
    steps.iter().any(|step| step.gpu)
}

/// The proof in the file: not there, not text, or far too large is a fault named so.
fn read_proof(path: &Path) -> Result<Proof, Fault> {
    let size = std::fs::metadata(path)
        .map_err(|error| format!("{} cannot be read: {error}.", path.display()))?
        .len();
    if size > MAX_BYTES {
        return Err(format!(
            "{} is far too large for a proof ({} bytes over {}): not read.",
            path.display(),
            size,
            MAX_BYTES
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|error| format!("{} cannot be read: {error}.", path.display()))?;
    let text = String::from_utf8(bytes).map_err(|_| {
        format!(
            "{} is not text (UTF-8): a proof is a small text file.",
            path.display()
        )
    })?;
    Proof::parse(&text)
        .map_err(|why| format!("{} is not a proof of format 1: {why}.", path.display()))
}

/// `cargo xtask gate-proof check <file> --tree <id>`: [`Ended::Ok`] with the proof's sentence
/// when it stands, [`Ended::Faults`] with a sentence a fault otherwise.
fn check(args: impl Iterator<Item = String>) -> Result<Ended, Usage> {
    let mut file = None;
    let mut tree = None;
    let mut rest = args.peekable();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--tree" => {
                if tree.is_some() || rest.peek().is_none() {
                    return Err(Usage("--tree is given once, with the id.".to_owned()));
                }
                tree = rest.next();
            }
            other if file.is_none() => file = Some(other.to_owned()),
            other => return Err(Usage(format!("unknown argument `{other}`."))),
        }
    }
    let (Some(file), Some(tree)) = (file, tree) else {
        return Err(Usage("a proof and a tree are needed.".to_owned()));
    };
    if !is_id(&tree) {
        return Err(Usage(format!(
            "`{tree}` is not the id of a tree (40 lower-case hex digits)."
        )));
    }
    let steps = steps();
    let pin = pinned_toolchain().map_err(Usage)?;
    Ok(match read_proof(Path::new(&file)) {
        Ok(proof) => {
            let (faults, sentence) = faults(&proof, &tree, &steps, &pin);
            Ended::from(faults, sentence)
        }
        Err(fault) => Ended::Faults(vec![fault]),
    })
}

/// What `run` was asked.
struct RunOptions {
    out: PathBuf,
    jobs: usize,
    /// `None`: every step; `Some`: a try with those.
    only: Option<Vec<String>>,
}

fn parse_run(args: impl Iterator<Item = String>) -> Result<RunOptions, Usage> {
    let mut out = None;
    let mut jobs = 1usize;
    let mut only = Vec::new();
    let mut rest = args.peekable();
    while let Some(arg) = rest.next() {
        let take = |what: &str, rest: &mut std::iter::Peekable<_>| -> Result<String, String> {
            rest.next()
                .ok_or_else(|| format!("{what} needs a value. {USAGE}"))
        };
        match arg.as_str() {
            "--out" => {
                if out.is_some() {
                    return Err(Usage("--out is given once.".to_owned()));
                }
                out = Some(PathBuf::from(take("--out", &mut rest)?));
            }
            "--jobs" => {
                let value = take("--jobs", &mut rest)?;
                let parsed: usize = value
                    .parse()
                    .map_err(|_| Usage(format!("`{value}` is not a number of jobs.")))?;
                if parsed == 0 || parsed > MAX_JOBS {
                    return Err(Usage(format!("--jobs takes 1 to {MAX_JOBS}.")));
                }
                jobs = parsed;
            }
            "--only" => {
                let value = take("--only", &mut rest)?;
                only.push(value);
            }
            other => return Err(Usage(format!("unknown argument `{other}`."))),
        }
    }
    let Some(out) = out else {
        return Err(Usage("--out names the file of the proof.".to_owned()));
    };
    Ok(RunOptions {
        out,
        jobs,
        only: (!only.is_empty()).then_some(only),
    })
}

/// Git in `dir`, and what it printed; a failure names the command.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|error| format!("could not start git: {error}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed in {}:\n{}",
            args.join(" "),
            dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Whether the tracked files of `dir` differ from HEAD, and which.
fn dirty_files(dir: &Path) -> Result<Vec<String>, String> {
    let out = Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=no"])
        .current_dir(dir)
        .output()
        .map_err(|error| format!("could not start git: {error}"))?;
    if !out.status.success() {
        return Err(format!(
            "`git status` failed in {}:\n{}",
            dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.get(3..).map(str::to_owned))
        .collect())
}

/// The folder of a proof's run inside the target directory, and the tree and the commit of
/// HEAD, after the refusals: a dirty tree, an out file that is there, and a folder of this
/// tree that is there.
fn prepare(root: &Path, out: &Path) -> Result<(PathBuf, String, String), String> {
    let dirty = dirty_files(root)?;
    if !dirty.is_empty() {
        let shown = dirty.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let more = dirty.len().saturating_sub(5);
        return Err(format!(
            "the tree is dirty, and a proof is of a tree as it is committed: {shown}{}",
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        ));
    }
    if out.exists() {
        return Err(format!(
            "{} is there: a proof is never written over; remove it or name another file.",
            out.display()
        ));
    }
    let tree = git(root, &["rev-parse", "HEAD^{tree}"])?;
    let commit = git(root, &["rev-parse", "HEAD"])?;
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let target = crate::wasm_hash::target_dir(&cargo)?;
    // The folder of an earlier run of this tree is xtask's own, inside the target directory:
    // a run that was cut short left it, and it is made again. A proof that was written is the
    // out file, which is never written over.
    let folder = target.join("gate-proof").join(&tree);
    match std::fs::remove_dir_all(&folder) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!("cannot remove {}: {error}", folder.display()));
        }
    }
    Ok((folder, tree, commit))
}

/// Makes `checkout` the tree, and only that: `git archive` of it, written to a file of the
/// proof's folder and unpacked there. A file nobody committed is not in it, and nothing of git
/// is. The archive goes through a file, not a pipe: a step that ends too soon then says why,
/// instead of a broken pipe.
fn clean_checkout(root: &Path, tree: &str, checkout: &Path, archive: &Path) -> Result<(), String> {
    std::fs::create_dir_all(checkout)
        .map_err(|error| format!("cannot create {}: {error}", checkout.display()))?;
    let said = |out: std::process::Output, what: &str| -> Result<(), String> {
        if out.status.success() {
            return Ok(());
        }
        Err(format!(
            "{what} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    };
    let output = format!("--output={}", archive.display());
    let packed = Command::new("git")
        .args(["archive", "--format=tar", &output, tree])
        .current_dir(root)
        .output()
        .map_err(|error| format!("could not start git: {error}"))?;
    said(packed, "git archive")?;
    let unpacked = Command::new("tar")
        .arg("-x")
        .arg(format!("--file={}", archive.display()))
        .arg(format!("--directory={}", checkout.display()))
        .output()
        .map_err(|error| format!("could not start tar: {error}"))?;
    said(unpacked, "tar")
}

/// A step's run.
struct Ran {
    result: StepResult,
    adapter: Option<String>,
}

/// Counts what the test harness printed: every `test result: <ok|FAILED>. <passed> passed;
/// <failed> failed; <ignored> ignored; ...` line a program. What ran is what passed, failed or
/// was ignored; a program that ended without the line ran none.
fn count_tests(log: &str, result: &mut StepResult) {
    for line in log.lines() {
        let Some(rest) = line.trim().strip_prefix("test result:") else {
            continue;
        };
        // The first three numbers of the line are the ones counted.
        let numbers: Vec<u32> = rest
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .filter_map(|digits| digits.parse().ok())
            .take(3)
            .collect();
        if let [passed, failed, ignored] = numbers.as_slice() {
            // Saturating: the numbers are words of a log, and three near the end of a u32 in
            // one line do not end the run in a panic of the sum.
            result.run = result
                .run
                .saturating_add(passed.saturating_add(failed.saturating_add(*ignored)));
            result.failed = result.failed.saturating_add(*failed);
            result.skipped = result.skipped.saturating_add(*ignored);
        }
    }
}

/// The adapter a log names, as `headless_device` prints it on standard error:
/// `adapter: AdapterInfo { name: "llvmpipe (LLVM 20.1.8, 256 bits)", vendor: 0, … }`. The name
/// is what stands between `name: "` and the next quote, brackets, commas and colons as they
/// are; a quote of its own ends it. A name that is empty names nothing: a proof cannot say one.
fn adapter_of(log: &str) -> Option<String> {
    log.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("adapter: ")?;
        let start = rest.find("name: \"")? + 7;
        let end = start + rest[start..].find('"')?;
        let name = &rest[start..end];
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// The adapter the proof names, and the faults among what the picture steps named: every
/// picture step that ran names one adapter in its log, and all name the same one, for a proof
/// is of one machine. A step that did not run has no log, and [`step_faults`] says it did not
/// run. [`NO_ADAPTER`] when they do not agree on one, with a fault that says which step named
/// none and which named what. The sentence of the first real proof run (2026-12-27) said the
/// picture tests "skipped themselves", which `GAMECRAFT_REQUIRE_GPU=1` makes impossible: every
/// step had passed, and no log held the line ([`SHOW_OUTPUT`]).
fn adapters(steps: &[Step], results: &BTreeMap<String, Ran>) -> (String, Vec<Fault>) {
    // Each name, and the steps whose log says it.
    let mut named: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut nameless: Vec<&str> = Vec::new();
    for step in steps.iter().filter(|step| step.gpu) {
        let Some(ran) = results.get(step.name) else {
            continue;
        };
        if ran.result.exit == NOT_RUN {
            continue;
        }
        match &ran.adapter {
            Some(name) => named.entry(name.clone()).or_default().push(step.name),
            None => nameless.push(step.name),
        }
    }
    let mut faults = Vec::new();
    if !nameless.is_empty() {
        faults.push(format!(
            "no adapter was named in the {}: the picture tests print the adapter they open, and \
             a step's log holds it only where the harness shows what a passing test printed.",
            in_the_logs_of(&nameless)
        ));
    }
    if named.len() > 1 {
        let each: Vec<String> = named
            .iter()
            .map(|(name, steps)| format!("`{name}` in the {}", in_the_logs_of(steps)))
            .collect();
        faults.push(format!(
            "{} adapters are named, {}: a proof is of one machine, and names one adapter.",
            small_count(named.len()),
            joined(&each)
        ));
    }
    let one = if named.len() == 1 {
        named.keys().next().cloned()
    } else {
        None
    };
    (one.unwrap_or_else(|| NO_ADAPTER.to_owned()), faults)
}

/// `log of \`a\``, or `logs of \`a\` and \`b\``: where a sentence says a thing was named, or
/// was not.
fn in_the_logs_of(steps: &[&str]) -> String {
    format!(
        "{}{}",
        if steps.len() == 1 {
            "log of "
        } else {
            "logs of "
        },
        listed(steps)
    )
}

/// `a`, `b` and `c`, each in backticks: a list of names in a sentence.
fn listed(names: &[&str]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    joined(&quoted)
}

/// `a`, `a and b`, `a, b and c`: parts of a list in a sentence.
fn joined(parts: &[String]) -> String {
    match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, first)) => format!("{} and {last}", first.join(", ")),
        None => String::new(),
    }
}

/// Two, three, four: a count as a sentence says it while it is small, digits after.
fn small_count(count: usize) -> String {
    match count {
        2 => "two".to_owned(),
        3 => "three".to_owned(),
        4 => "four".to_owned(),
        count => count.to_string(),
    }
}

/// The signal that ended `status`, on a system that has them.
#[cfg(unix)]
fn signal_of(status: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.signal().unwrap_or(0)
}

/// On a system without signals (Windows) a process ends with a code always, so there is no
/// signal to add: 0. Until 2026-12-27 the function existed under unix only while its caller
/// was compiled everywhere, and xtask did not build for Windows (a release's job was red on
/// `cargo xtask export --list`).
#[cfg(not(unix))]
fn signal_of(_status: &std::process::ExitStatus) -> i32 {
    0
}

/// Runs `command` in `checkout` with `env` ([`step_env`]), its output kept in `log`; the exit
/// code (a signal is 128 and its number), the tests that ran and the adapter it named.
fn run_step(
    command: &str,
    checkout: &Path,
    env: &[(String, String)],
    log: &Path,
) -> Result<Ran, String> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|error| format!("cannot write {}: {error}", log.display()))?;
    let mut child = Command::new("sh")
        .args(["-c", command])
        .current_dir(checkout)
        .envs(env.iter().map(|(key, value)| (key, value)))
        .stdout(Stdio::from(
            file.try_clone().map_err(|error| error.to_string())?,
        ))
        .stderr(Stdio::from(file))
        .spawn()
        .map_err(|error| format!("cannot start `{command}`: {error}"))?;
    let status = child
        .wait()
        .map_err(|error| format!("`{command}` did not end: {error}"))?;
    // The log is bytes a machine wrote, child processes among them: what is not UTF-8 is read
    // as U+FFFD, so one such byte does not hide every `test result:` line and the adapter of
    // the whole log.
    let text = std::fs::read(log)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let mut result = StepResult {
        exit: match status.code() {
            Some(code) => code,
            // Ended by a signal: 128 and its number, as a shell reports it.
            None => 128i32.saturating_add(signal_of(&status)),
        },
        ..StepResult::default()
    };
    count_tests(&text, &mut result);
    Ok(Ran {
        result,
        adapter: adapter_of(&text),
    })
}

/// How `run` and `publish` failed.
enum RunError {
    /// The command line cannot be read.
    Usage(Usage),
    /// No proof stands: the report and a sentence a fault.
    Fault(String),
}

/// `cargo xtask gate-proof run --out <file> [--jobs N] [--only <step>]...`: every step runs,
/// a failure stops only what follows it, and the file is written when `check` would accept it.
fn run(args: impl Iterator<Item = String>) -> Result<String, RunError> {
    let fault = |why: String| RunError::Fault(why.clone());
    let options = parse_run(args).map_err(RunError::Usage)?;
    let here = std::env::current_dir().map_err(|e| fault(e.to_string()))?;
    let root = std::fs::canonicalize(&here).map_err(|e| fault(e.to_string()))?;
    let steps = steps();
    let selected = match &options.only {
        None => steps.clone(),
        Some(names) => select(&steps, names).map_err(fault)?,
    };
    let (folder, tree, commit) = prepare(&root, &options.out).map_err(fault)?;
    let pin = pinned_toolchain().map_err(fault)?;
    let toolchain = rustc_version().map_err(fault)?;
    if version_of(&toolchain) != Some(pin.as_str()) {
        return Err(RunError::Fault(format!(
            concat!(
                "this is Rust {}, and the workflows pin {pin}: a proof is made with the ",
                "compiler a release is built with. The tree was not checked out and nothing ",
                "was run."
            ),
            version_of(&toolchain).unwrap_or("?"),
            pin = pin
        )));
    }
    let (checkout, logs, gpu) = (
        folder.join("checkout"),
        folder.join("logs"),
        folder.join("gpu"),
    );
    std::fs::create_dir_all(&logs).map_err(|e| fault(e.to_string()))?;
    clean_checkout(&root, &tree, &checkout, &folder.join("tree.tar")).map_err(fault)?;
    let results = schedule(&selected, &checkout, &logs, &gpu, options.jobs);
    // The adapter is what the picture steps named in their logs, and all the same one: not a
    // step's that draws nothing, and not a guess of xtask's.
    let (adapter, adapter_faults) = adapters(&selected, &results);
    let proof = Proof {
        tree: tree.clone(),
        commit,
        date: utc_now().map_err(fault)?,
        toolchain,
        adapter,
        // A try's list is the steps it ran: `check` refuses its file as of another list.
        list: list_hash(&selected).map_err(fault)?,
        steps: selected
            .iter()
            .map(|step| {
                (
                    step.name.to_owned(),
                    results
                        .get(step.name)
                        .map_or(StepResult::default(), |ran| ran.result),
                )
            })
            .collect(),
    };
    let report = report(&selected, &results);
    // Judged on the steps that were selected: without `--only` that is the whole list; a try's
    // file is written when its steps passed, and `check` refuses it for the steps it lacks. Of
    // the adapter the logs are judged here ([`adapters`]), where they are; `check` has the
    // proof's one word of it.
    let (mut found, sentence) = step_faults(&proof, &tree, &selected, &pin);
    found.extend(adapter_faults);
    // `check` reads a file, and the file is written when `check` would accept it: so the proof
    // reads back, as `check` reads it, to what was written. An adapter's name a line of a proof
    // cannot hold (a control character in it, or longer than a line) is refused here, with the
    // sentence of the file format, instead of written for `check` to refuse.
    let text = proof.to_text();
    match Proof::parse(&text) {
        Ok(read) if read == proof => {}
        Ok(_) => found
            .push("the proof does not read back as it was written: nothing is written.".to_owned()),
        Err(why) => found.push(format!(
            "the proof does not read back as it was written ({why}): nothing is written."
        )),
    }
    if !found.is_empty() {
        return Err(RunError::Fault(format!(
            "{report}no proof written: {}\n",
            found.join(" ")
        )));
    }
    std::fs::write(&options.out, text.as_bytes()).map_err(|error| {
        RunError::Fault(format!("cannot write {}: {error}", options.out.display()))
    })?;
    let try_ = if options.only.is_some() {
        "a try with some of the steps: `check` refuses its file.\n"
    } else {
        ""
    };
    Ok(format!("{report}{try_}{sentence}"))
}

/// What each step came to, a step a line.
fn report(steps: &[Step], results: &BTreeMap<String, Ran>) -> String {
    steps
        .iter()
        .map(|step| {
            let ran = results
                .get(step.name)
                .map(|ran| ran.result)
                .unwrap_or_default();
            let said = match ran.exit {
                0 => format!(
                    "passed, {} test{}",
                    ran.run,
                    if ran.run == 1 { "" } else { "s" }
                ),
                NOT_RUN => "not run: a step it follows did not pass".to_owned(),
                code => format!("FAILED, exit code {code}"),
            };
            format!("{}: {said}\n", step.name)
        })
        .collect()
}

/// The steps `names` name, in the order of the list; a name that is not a step, or a shard
/// (the picture tests are one step), is refused naming what is.
fn select(steps: &[Step], names: &[String]) -> Result<Vec<Step>, String> {
    let mut selected = Vec::new();
    for name in names {
        let step = steps.iter().find(|step| step.name == name).ok_or_else(|| {
            let known: Vec<&str> = steps.iter().map(|step| step.name).collect();
            let shard = name.starts_with("gpu-tests ");
            format!(
                "`{name}` is not a step{}: {}",
                if shard {
                    " (the picture tests are one step, however ci.yml splits them)"
                } else {
                    ""
                },
                known.join(", ")
            )
        })?;
        if !selected.contains(step) {
            selected.push(step.clone());
        }
    }
    Ok(selected)
}

/// Runs `steps` in `checkout`, `jobs` at a time: a step starts when the steps it follows
/// passed; every result comes back. `{gpu}` in a command is `gpu`; a log a step is in `logs`;
/// the environment a step starts with is [`step_env`].
fn schedule(
    steps: &[Step],
    checkout: &Path,
    logs: &Path,
    gpu: &Path,
    jobs: usize,
) -> BTreeMap<String, Ran> {
    let mut done: BTreeMap<String, Ran> = BTreeMap::new();
    // The steps that were started, running or ended: a step starts once.
    let mut started: BTreeSet<String> = BTreeSet::new();
    let mut running = 0usize;
    let (send, results) = mpsc::channel::<(String, Result<Ran, String>)>();
    loop {
        // Start what may start while there is room: a step that did not end, whose steps
        // before it passed.
        let before = running;
        // The names of the steps that passed so far, and the room there is.
        let passed: BTreeSet<String> = done
            .iter()
            .filter(|(_, ran)| ran.result.exit == 0)
            .map(|(name, _)| name.clone())
            .collect();
        for step in steps.iter() {
            if running >= jobs || started.contains(step.name) {
                continue;
            }
            if !step.after.iter().all(|before| passed.contains(*before)) {
                continue;
            }
            let checkout = checkout.to_path_buf();
            let log = logs.join(format!("{}.log", step.name.replace('/', "_")));
            let gpu = gpu.to_path_buf();
            let command = step.command.replace("{gpu}", &gpu.display().to_string());
            // The one place a step's environment is made: the target directory of its chain
            // is in it, whatever the caller had set.
            let env = step_env(step, &checkout);
            let send = send.clone();
            let name = step.name.to_owned();
            started.insert(name.clone());
            running += 1;
            // The thread's handle is not kept: its result comes over the channel.
            let spawned = thread::Builder::new().name(name.clone()).spawn(move || {
                let ran = run_step(&command, &checkout, &env, &log);
                let _ = send.send((name, ran));
            });
            if let Err(error) = spawned {
                running -= 1;
                done.insert(
                    step.name.to_owned(),
                    Ran {
                        result: StepResult {
                            exit: NOT_STARTED,
                            ..StepResult::default()
                        },
                        adapter: None,
                    },
                );
                eprintln!("`{}` could not be started: {error}", step.name);
            }
        }
        // Nothing runs and nothing was started: what is left follows a step that did not
        // pass, and never runs.
        if running == 0 && before == 0 {
            break;
        }
        // Wait for one to end.
        let Some((name, ran)) = results.recv().ok() else {
            break;
        };
        running -= 1;
        done.insert(
            name,
            match ran {
                Ok(ran) => ran,
                // The step could not be run at all: said on stderr, and by its code.
                Err(why) => {
                    eprintln!("{why}");
                    Ran {
                        result: StepResult {
                            exit: NOT_STARTED,
                            ..StepResult::default()
                        },
                        adapter: None,
                    }
                }
            },
        );
    }
    // What never ran, for what follows it not passing: named so in the report.
    for step in steps {
        done.entry(step.name.to_owned()).or_insert(Ran {
            result: StepResult {
                exit: NOT_RUN,
                ..StepResult::default()
            },
            adapter: None,
        });
    }
    done
}

/// The exit code of a step that could not be started, and of one that was not run.
const NOT_STARTED: i32 = 127;
const NOT_RUN: i32 = -1;

/// `cargo xtask gate-proof publish <file> [--force]`: the git commands that put the proof on
/// `refs/gate-proofs/<tree>`, printed for the one who pushes; nothing is run here. The proof is
/// checked first: one that does not stand for its own tree is not published. `--force` lets a
/// proof made again for the same tree replace the one on the ref.
fn publish(args: impl Iterator<Item = String>) -> Result<String, RunError> {
    let mut file = None;
    let mut force = false;
    for arg in args {
        match arg.as_str() {
            "--force" => force = true,
            other if file.is_none() => file = Some(other.to_owned()),
            other => {
                return Err(RunError::Usage(Usage(format!(
                    "unknown argument `{other}`."
                ))));
            }
        }
    }
    let Some(file) = file else {
        return Err(RunError::Usage(Usage(
            "the file of the proof is needed.".to_owned(),
        )));
    };
    let pin = pinned_toolchain().map_err(RunError::Fault)?;
    let refuse = |why: String| RunError::Fault(format!("{why} Nothing is printed to run."));
    let proof = read_proof(Path::new(&file)).map_err(refuse)?;
    let (faults, _) = faults(&proof, &proof.tree, &steps(), &pin);
    if !faults.is_empty() {
        return Err(refuse(faults.join(" ")));
    }
    // The path as a shell takes it: single quotes, and a quote of its own escaped.
    let quoted = format!("'{}'", file.replace('\'', "'\\''"));
    let push = if force {
        "git push --force origin"
    } else {
        "git push origin"
    };
    Ok(format!(
        "# In a clone of the repository, with the proof file at hand. The proof is one commit \
         with no parent on a ref of its own: it is on no branch and changes no history. The \
         release reads `gate-proof.txt` of that ref.\n\
         blob=$(git hash-object -w {quoted}) &&\n\
         tree=$(printf '100644 blob %s\tgate-proof.txt\n' \"$blob\" | git mktree) &&\n\
         commit=$(git commit-tree \"$tree\" -m '{MESSAGE}') &&\n\
         {push} \"$commit\":refs/gate-proofs/{tree}\n",
        tree = proof.tree
    ))
}

/// The message of the commit that holds a proof.
const MESSAGE: &str = "gate-proof: the full gate ran on this tree";

/// `cargo xtask gate-proof list`: the Rust version, the hash of the list, and a step a line.
pub fn list() -> Result<String, String> {
    let steps = steps();
    Ok(format!(
        "toolchain: {}\nlist: {}\n{}",
        pinned_toolchain()?,
        list_hash(&steps)?,
        steps
            .iter()
            .map(|step| format!(
                "{}\t{}\t{}\ttests {}\tadapter {}\t{}\t{}",
                step.job,
                step.name,
                step.command,
                if step.tests { "due" } else { "none" },
                if step.gpu { "yes" } else { "no" },
                step.env
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(","),
                step.after.join(","),
            ))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

/// `cargo xtask gate-proof <command>`: exit 0 when the proof stands (its sentence printed),
/// 1 for a proof that does not stand or a run that made none (a sentence a fault), and 2
/// for a command line that cannot be read.
pub fn main(args: impl Iterator<Item = String>) -> std::process::ExitCode {
    match command(args) {
        Ended::Ok(said) => {
            println!("{said}");
            std::process::ExitCode::SUCCESS
        }
        Ended::Usage(Usage(why)) => {
            let gap = if why.is_empty() { "" } else { "\n" };
            eprintln!("{why}{gap}{USAGE}");
            std::process::ExitCode::from(2)
        }
        Ended::Faults(faults) => {
            for fault in faults {
                eprintln!("{fault}");
            }
            std::process::ExitCode::FAILURE
        }
    }
}

/// How a command ended.
enum Ended {
    /// What it has to say: a proof that stands, the list, the commands of a publish.
    Ok(String),
    /// The command line cannot be read.
    Usage(Usage),
    /// A proof that does not stand, or a run that made none: a sentence a fault.
    Faults(Vec<String>),
}

impl Ended {
    /// The faults when there are any, else `ok`.
    fn from(faults: Vec<String>, ok: String) -> Self {
        if faults.is_empty() {
            Ended::Ok(ok)
        } else {
            Ended::Faults(faults)
        }
    }
}

fn command(args: impl Iterator<Item = String>) -> Ended {
    let mut args = args.peekable();
    match args.next().as_deref() {
        Some("list") if args.peek().is_none() => match list() {
            Ok(said) => Ended::Ok(said),
            Err(why) => Ended::Faults(vec![why]),
        },
        Some("run") => match run(args) {
            Ok(said) => Ended::Ok(said),
            Err(RunError::Usage(why)) => Ended::Usage(why),
            Err(RunError::Fault(why)) => Ended::Faults(why.lines().map(str::to_owned).collect()),
        },
        Some("check") => match check(args) {
            Ok(ended) => ended,
            Err(why) => Ended::Usage(why),
        },
        Some("publish") => match publish(args) {
            Ok(said) => Ended::Ok(said),
            Err(RunError::Usage(why)) => Ended::Usage(why),
            Err(RunError::Fault(why)) => Ended::Faults(vec![why]),
        },
        _ => Ended::Usage(Usage(String::new())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The step of the list named `name`.
    fn step<'a>(steps: &'a [Step], name: &str) -> &'a Step {
        steps
            .iter()
            .find(|step| step.name == name)
            .unwrap_or_else(|| panic!("no step named `{name}`"))
    }

    /// Whether `a` must pass before `b` runs, from what each step of the list follows: `b`
    /// follows `a`, or follows a step that must. `seen` bounds a list whose steps follow each
    /// other round.
    fn follows(steps: &[Step], a: &str, b: &str, seen: &mut BTreeSet<String>) -> bool {
        if !seen.insert(b.to_owned()) {
            return false;
        }
        step(steps, b)
            .after
            .iter()
            .copied()
            .any(|before| before == a || follows(steps, a, before, seen))
    }

    /// Whether two steps can run at the same time: neither must pass before the other.
    fn beside(steps: &[Step], a: &str, b: &str) -> bool {
        !follows(steps, a, b, &mut BTreeSet::new()) && !follows(steps, b, a, &mut BTreeSet::new())
    }

    /// Every pair of steps that can run at the same time.
    fn beside_pairs(steps: &[Step]) -> Vec<(&'static str, &'static str)> {
        let mut pairs = Vec::new();
        for (index, a) in steps.iter().enumerate() {
            for b in steps.iter().skip(index + 1) {
                if beside(steps, a.name, b.name) {
                    pairs.push((a.name, b.name));
                }
            }
        }
        pairs
    }

    /// No two steps that can run at the same time share a target directory but in one chain:
    /// then a step that must pass before both builds there too, the build whose programs they
    /// run. Read from what each step follows, not from names: on one machine a step would
    /// otherwise link a program again while another runs it. The picture steps are such a chain
    /// with `gpu-build`, and cannot run beside it; the steps with nothing before them (`check`,
    /// `gpu-build`, `wasm-hash`, `deny`) all run beside each other, each in a directory of its
    /// own.
    #[test]
    fn steps_beside_each_other_share_a_target_directory_only_within_one_chain() {
        let steps = steps();
        let pairs = beside_pairs(&steps);
        assert!(!pairs.is_empty());
        for &(a, b) in &pairs {
            let (x, y) = (step(&steps, a), step(&steps, b));
            if x.target != y.target {
                continue;
            }
            let root = steps.iter().any(|r| {
                r.target == x.target
                    && follows(&steps, r.name, x.name, &mut BTreeSet::new())
                    && follows(&steps, r.name, y.name, &mut BTreeSet::new())
            });
            assert!(
                root,
                "`{a}` and `{b}` can run at the same time and both build in `{}`, and no step \
                 that must pass before both builds there",
                x.target
            );
        }
        let roots: Vec<&str> = steps
            .iter()
            .filter(|s| s.after.is_empty())
            .map(|s| s.name)
            .collect();
        for (index, a) in roots.iter().copied().enumerate() {
            for b in roots.iter().copied().skip(index + 1) {
                assert!(
                    beside(&steps, a, b),
                    "`{a}` and `{b}` do not run beside each other"
                );
                assert_ne!(
                    step(&steps, a).target,
                    step(&steps, b).target,
                    "`{a}` and `{b}` run beside each other and both build in `{}`",
                    step(&steps, a).target
                );
            }
        }
        let build = step(&steps, "gpu-build");
        let pictures: Vec<&str> = steps
            .iter()
            .filter(|s| s.job == "gpu-tests")
            .map(|s| s.name)
            .collect();
        assert!(pictures.len() >= 2, "one step is no chain");
        for picture in pictures.iter().copied() {
            assert_eq!(
                step(&steps, picture).target,
                build.target,
                "`{picture}` does not build in the directory of the programs it runs"
            );
            assert!(
                !beside(&steps, build.name, picture),
                "`{picture}` can run beside the build whose programs it runs"
            );
            for root in roots.iter().copied().filter(|r| *r != build.name) {
                assert!(beside(&steps, root, picture), "`{root}` and `{picture}`");
            }
            for other in pictures.iter().copied().filter(|o| *o != picture) {
                assert!(beside(&steps, picture, other), "`{picture}` and `{other}`");
            }
        }
    }

    /// The environment a step starts with holds the target directory of its chain, once, and
    /// what ci.yml gives it: an inherited `CARGO_TARGET_DIR` is thereby never used.
    #[test]
    fn the_environment_a_step_starts_with_holds_the_target_directory_of_its_chain() {
        for step in steps() {
            let env = step_env(&step, Path::new("/proof/checkout"));
            let held: Vec<String> = env
                .iter()
                .filter(|(key, _)| key == "CARGO_TARGET_DIR")
                .map(|(_, value)| value.clone())
                .collect();
            assert_eq!(
                held,
                [format!("/proof/checkout/target/{}", step.target)],
                "{}",
                step.name
            );
            for &(key, value) in step.env {
                assert!(
                    env.contains(&(key.to_owned(), value.to_owned())),
                    "`{}` starts without {key}={value}",
                    step.name
                );
            }
            assert_eq!(env.len(), step.env.len() + 1, "{}", step.name);
        }
    }

    /// The hash of the list says what runs, not where a step builds: the directory of a chain
    /// is not in the list's text, so a directory renamed leaves every proof standing.
    #[test]
    fn the_hash_of_the_list_says_what_runs_not_where_a_step_builds() {
        let steps = steps();
        let mut moved = steps.clone();
        for step in &mut moved {
            step.target = "somewhere-else";
        }
        assert_eq!(list_text(&steps), list_text(&moved));
        let text = list_text(&steps);
        assert!(
            !text.contains("CARGO_TARGET_DIR") && !text.contains("/target/"),
            "{text}"
        );
    }

    /// A log as the harness of a picture step writes it with `--show-output` (a real picture
    /// program with the flag, 2026-12-27, is where the line is from): the captured output of
    /// every test that passed follows the results, each after `---- <test> stdout ----`, and
    /// one `test result:` line ends a program. The counts are the summary lines alone, over
    /// as many programs as a picture step runs, and the adapter is the first line that names
    /// one, with its brackets, commas and colons as they are.
    #[test]
    fn a_log_of_the_harness_counts_its_summaries_and_names_its_adapter() {
        let program = |name: &str, adapter: Option<&str>, result: &str| {
            let mut text = format!("\nRunning gamecraft-render::{name}\n\nrunning 2 tests\n");
            text.push_str(&format!("test {name}::a ... ok\ntest {name}::b ... ok\n"));
            if let Some(adapter) = adapter {
                text.push_str(&format!(
                    "\nsuccesses:\n\n---- {name}::b stdout ----\nadapter: AdapterInfo {{ name: \
                     \"{adapter}\", vendor: 65541, device: 0, device_type: Cpu, \
                     device_pci_bus_id: \"\", driver: \"llvmpipe\", driver_info: \"Mesa 26.1.8 \
                     (LLVM 22.1.8)\", backend: Vulkan, subgroup_min_size: 8, subgroup_max_size: \
                     8, transient_saves_memory: Some(false), limit_bucket: None \
                     }}\n\nsuccesses:\n    \
                     {name}::b\n"
                ));
            }
            text.push_str(&format!("\ntest result: {result}\n"));
            text
        };
        let log = format!(
            "{}{}{}",
            program(
                "anim_play",
                None,
                "ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.50s"
            ),
            program(
                "animation",
                Some("llvmpipe (LLVM 20.1.8, 256 bits)"),
                "ok. 9 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.00s"
            ),
            program(
                "walkers_bench",
                Some("llvmpipe (LLVM 20.1.8, 256 bits)"),
                "ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s"
            ),
        );
        let mut result = StepResult::default();
        count_tests(&log, &mut result);
        assert_eq!(
            result,
            StepResult {
                exit: 0,
                run: 13,
                failed: 1,
                skipped: 1
            }
        );
        assert_eq!(
            adapter_of(&log).as_deref(),
            Some("llvmpipe (LLVM 20.1.8, 256 bits)")
        );
        // A step runs forty programs and more: they all count.
        let many: String = (0..40)
            .map(|n| format!("\nRunning p::{n}\n\ntest result: ok. 10 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n"))
            .collect();
        let mut result = StepResult::default();
        count_tests(&many, &mut result);
        assert_eq!(
            result,
            StepResult {
                exit: 0,
                run: 440,
                failed: 0,
                skipped: 40
            }
        );
        // Words that start like a summary are none: the line is the harness's only at its start.
        let mut result = StepResult::default();
        count_tests(
            "it says test result: ok. 5 passed;\n  test result: FAILED. 1 passed; 2 failed; 0 ignored;\n",
            &mut result,
        );
        assert_eq!(
            result,
            StepResult {
                exit: 0,
                run: 3,
                failed: 2,
                skipped: 0
            }
        );
    }

    /// The numbers are a log's words: three near the end of a u32 do not end the run in a panic
    /// of the sum.
    #[test]
    fn the_counts_of_a_log_do_not_overflow() {
        let line = "test result: ok. 4294967295 passed; 4294967295 failed; 4294967295 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        let mut result = StepResult::default();
        count_tests(&format!("{line}{line}"), &mut result);
        assert_eq!(
            result,
            StepResult {
                exit: 0,
                run: u32::MAX,
                failed: u32::MAX,
                skipped: u32::MAX
            }
        );
    }

    /// An adapter with no name names none (a proof cannot say an empty value), a quote in a name
    /// ends it, and a line that only talks of an adapter is not one.
    #[test]
    fn an_adapter_with_no_name_is_none() {
        assert_eq!(
            adapter_of("adapter: AdapterInfo { name: \"\", vendor: 0 }"),
            None
        );
        assert_eq!(
            adapter_of("adapter: AdapterInfo { name: \"a \"quoted\" one\", vendor: 0 }").as_deref(),
            Some("a ")
        );
        assert_eq!(adapter_of("no adapter: the device is software"), None);
        assert_eq!(adapter_of(""), None);
    }

    /// A step's log is bytes a machine wrote, child processes among them: what is not UTF-8 is
    /// read as U+FFFD, so one such byte does not hide every `test result:` line and the adapter
    /// of the whole log.
    #[test]
    fn a_log_that_is_not_all_text_is_still_counted() {
        let dir = std::env::temp_dir().join(format!("gamecraft-xtask-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("step.log");
        std::fs::write(&log, [0xff, 0xfe, b'\n']).unwrap();
        let ran = run_step(
            "echo 'adapter: AdapterInfo { name: \"llvmpipe (LLVM 20.1.8, 256 bits)\", vendor: 0 }'; \
             echo 'test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; \
             finished in 0.01s'",
            &dir,
            &[],
            &log,
        )
        .unwrap();
        assert_eq!(
            ran.result,
            StepResult {
                exit: 0,
                run: 3,
                failed: 0,
                skipped: 0
            }
        );
        assert_eq!(
            ran.adapter.as_deref(),
            Some("llvmpipe (LLVM 20.1.8, 256 bits)")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
