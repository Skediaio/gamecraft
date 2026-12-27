//! `cargo xtask gate-proof list | run | check | publish`: the proof that the full gate ran on a
//! tree before its release, so that the release need not run it again on GitHub
//! (docs/releasing.md, *The gate proof*).
//!
//! [`steps`] is the one list of what the gate is: the steps of the jobs of ci.yml that are not
//! a pull request's, which a test keeps equal to the file (`workflows.rs`). `run` makes the
//! proof of HEAD's tree in a clean checkout; `check` says whether a proof stands for a tree;
//! `publish` prints the git commands that put a good proof on `refs/gate-proofs/<tree>`. The
//! proof is bound to the tree and names no host, path, user or job: it has the trust of a push
//! and guards against honest mistakes (docs/decisions.md, 2026-12-26).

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
there and keeps all the results, and writes the file only when all passed; --jobs runs \
independent steps side by side, N at a time; --only is a try with some of them, whose file \
`check` refuses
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

/// How a step runs on GitHub: the text of its `run:` lines in ci.yml (the picture shards'
/// matrix expanded, as one step), or the action that runs it. A test keeps this equal to the
/// file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InCi {
    /// What the `run:` line says, once the job's environment is set.
    Run(String),
    /// The picture shards: `cargo xtask gpu-tests --shard N/M --prebuilt <dir>` for every N.
    Shards,
    /// `cargo deny` through the cargo-deny action, with the arguments of its defaults.
    DenyAction,
}

impl InCi {
    fn text(&self) -> String {
        match self {
            InCi::Run(text) => text.clone(),
            InCi::Shards => {
                let mut lines: Vec<String> = Vec::new();
                for n in 1..=SHARD_COUNT {
                    lines.push(format!(
                        "./gpu-artifacts/xtask gpu-tests --shard {n}/{SHARD_COUNT} --prebuilt \
                         gpu-artifacts"
                    ));
                }
                lines.join("\n")
            }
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
    /// binaries. The picture tests run whole: the shards are a way to spread work over
    /// machines, and the list names what is tested, not how it is split.
    pub command: String,
    /// Test programs run in it: a proof where it ran none is refused.
    pub tests: bool,
    /// It opens a graphics adapter: a proof that names none is refused.
    pub gpu: bool,
    /// Its environment, as ci.yml sets it.
    pub env: &'static [(&'static str, &'static str)],
    /// The steps that must pass before it runs.
    pub after: &'static [&'static str],
}

const REQUIRE_BOTH: &[(&str, &str)] = &[
    ("GAMECRAFT_REQUIRE_CLI", "1"),
    ("GAMECRAFT_REQUIRE_GPU", "1"),
];
const SHARD: &[(&str, &str)] = &[("GAMECRAFT_REQUIRE_GPU", "1"), ("RUST_TEST_THREADS", "2")];

/// The gate the proof covers: the steps of the jobs of ci.yml that are not a pull request's,
/// minus `native-audio`, which stays a job of the release (docs/decisions.md, 2026-12-27). The
/// picture shards run the copy of xtask that `gpu-build` puts beside the binaries, as the job
/// does, without cargo.
pub fn steps() -> Vec<Step> {
    vec![
        Step {
            job: "check",
            name: "check",
            ci: InCi::Run("cargo xtask ci --no-gpu-tests".to_owned()),
            command: "cargo xtask ci --no-gpu-tests".to_owned(),
            tests: true,
            gpu: false,
            env: REQUIRE_BOTH,
            after: &[],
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
        },
        Step {
            job: "gpu-tests",
            name: "gpu-tests",
            ci: InCi::Shards,
            command: format!("{{gpu}}/xtask gpu-tests --shard 1/{SHARD_COUNT} --prebuilt {{gpu}}"),
            tests: true,
            gpu: true,
            env: SHARD,
            after: &["gpu-build"],
        },
        Step {
            job: "wasm-hash",
            name: "wasm-hash",
            ci: InCi::Run("cargo xtask wasm-hash".to_owned()),
            command: "cargo xtask wasm-hash".to_owned(),
            tests: false,
            gpu: false,
            env: &[],
            after: &[],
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
        },
    ]
}

/// The text the hash of the list is taken over: every step with what the proof claims of it
/// (its job, its name, how ci.yml runs it, whether tests are due, whether it opens an adapter,
/// its environment and what it follows), and nothing of a machine.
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
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                step.job,
                step.name,
                step.ci.text(),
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

/// `YYYY-MM-DDTHH:MM:SSZ`, a real instant.
fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digits = |from: usize, to: usize| {
        bytes
            .get(from..to)
            .is_some_and(|part| part.len() == to - from && part.iter().all(u8::is_ascii_digit))
    };
    let b = |at: usize| bytes.get(at).copied();
    let shape = bytes.len() == 20
        && digits(0, 4)
        && b(4) == Some(b'-')
        && digits(5, 7)
        && b(7) == Some(b'-')
        && digits(8, 10)
        && b(10) == Some(b'T')
        && digits(11, 13)
        && b(13) == Some(b':')
        && digits(14, 16)
        && b(16) == Some(b':')
        && digits(17, 19)
        && b(19) == Some(b'Z');
    if !shape {
        return false;
    }
    let number = |from: usize, to: usize| -> i64 {
        text.get(from..to)
            .and_then(|part| part.parse().ok())
            .unwrap_or(-1)
    };
    let (year, month, day) = (number(0, 4), number(5, 7), number(8, 10));
    let (hour, minute, second) = (number(11, 13), number(14, 16), number(17, 19));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let days_ok = (1..=12).contains(&month)
        && month_days
            .get(usize::try_from(month - 1).unwrap_or(usize::MAX))
            .is_some_and(|days| (1..=*days).contains(&day));
    year >= 2000 && days_ok && hour < 24 && minute < 60 && second < 60
}

/// A fault of a proof, in a sentence.
type Fault = String;

/// Whether the proof stands for `tree`: the sentences of every fault there is, or the sentence
/// of the proof. `steps` is the list of today, the pin the toolchain the workflows name.
pub fn faults(proof: &Proof, tree: &str, steps: &[Step], pin: &str) -> (Vec<Fault>, String) {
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
    if step_gpu(steps) && proof.adapter == NO_ADAPTER {
        faults.push(
            "no adapter was named, and the picture tests need one: they skipped themselves."
                .to_owned(),
        );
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

/// `cargo xtask gate-proof check <file> --tree <id>`: a sentence per fault on stderr and exit
/// 1; the sentence of the proof on stdout and exit 0. A bad command line is exit 2.
pub fn check(args: impl Iterator<Item = String>) -> Result<Result<String, Vec<Fault>>, String> {
    let mut file = None;
    let mut tree = None;
    let mut rest = args.peekable();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--tree" => {
                if tree.is_some() || rest.peek().is_none() {
                    return Err(format!("--tree is given once, with the id. {USAGE}"));
                }
                tree = rest.next();
            }
            other if file.is_none() => file = Some(other.to_owned()),
            other => return Err(format!("unknown argument `{other}`. {USAGE}")),
        }
    }
    let (Some(file), Some(tree)) = (file, tree) else {
        return Err(format!("a proof and a tree are needed. {USAGE}"));
    };
    if !is_id(&tree) {
        return Err(format!(
            "`{tree}` is not the id of a tree (40 lower-case hex digits)."
        ));
    }
    let steps = steps();
    let pin = pinned_toolchain()?;
    match read_proof(Path::new(&file)) {
        Ok(proof) => {
            let (faults, sentence) = faults(&proof, &tree, &steps, &pin);
            Ok(if faults.is_empty() {
                Ok(sentence)
            } else {
                Err(faults)
            })
        }
        Err(fault) => Ok(Err(vec![fault])),
    }
}

/// What `run` was asked.
struct RunOptions {
    out: PathBuf,
    jobs: usize,
    /// `None`: every step; `Some`: a try with those.
    only: Option<Vec<String>>,
}

fn parse_run(args: impl Iterator<Item = String>) -> Result<RunOptions, String> {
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
                    return Err(format!("--out is given once. {USAGE}"));
                }
                out = Some(PathBuf::from(take("--out", &mut rest)?));
            }
            "--jobs" => {
                let value = take("--jobs", &mut rest)?;
                let parsed: usize = value
                    .parse()
                    .map_err(|_| format!("`{value}` is not a number of jobs. {USAGE}"))?;
                if parsed == 0 || parsed > MAX_JOBS {
                    return Err(format!("--jobs takes 1 to {MAX_JOBS}. {USAGE}"));
                }
                jobs = parsed;
            }
            "--only" => {
                let value = take("--only", &mut rest)?;
                only.push(value);
            }
            other => return Err(format!("unknown argument `{other}`. {USAGE}")),
        }
    }
    let Some(out) = out else {
        return Err(format!("--out names the file of the proof. {USAGE}"));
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

/// A step's run: its result and the adapter it named.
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
            result.run += passed + failed + ignored;
            result.failed += failed;
            result.skipped += ignored;
        }
    }
}

/// The adapter a log names, as `headless_device` prints it on standard error.
fn adapter_of(log: &str) -> Option<String> {
    log.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("adapter: ")?;
        let start = rest.find("name: \"")? + 7;
        let end = start + rest[start..].find('"')?;
        Some(rest[start..end].to_owned())
    })
}

/// The signal that ended `status`, on a system that has them.
#[cfg(unix)]
fn signal_of(status: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.signal().unwrap_or(0)
}

/// Runs `command` in `checkout` with `env`, its output kept in `log`; the exit code (a signal
/// is 128 and its number), the tests that ran and the adapter it named.
fn run_step(
    command: &str,
    checkout: &Path,
    env: &[(&str, &str)],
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
        .envs(env.iter().copied())
        .stdout(Stdio::from(
            file.try_clone().map_err(|error| error.to_string())?,
        ))
        .stderr(Stdio::from(file))
        .spawn()
        .map_err(|error| format!("cannot start `{command}`: {error}"))?;
    let status = child
        .wait()
        .map_err(|error| format!("`{command}` did not end: {error}"))?;
    let text = std::fs::read_to_string(log).unwrap_or_default();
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

/// `cargo xtask gate-proof run --out <file> [--jobs N] [--only <step>]...`. Every step runs,
/// and one that fails does not stop the others: only what follows it is not run. The file is
/// written when the proof `check` accepts stands for the tree; a try (`--only`) says so.
pub fn run(args: impl Iterator<Item = String>) -> Result<String, String> {
    let options = parse_run(args)?;
    let here = std::env::current_dir()
        .map_err(|error| format!("cannot find the workspace directory: {error}"))?;
    let root = std::fs::canonicalize(&here).map_err(|error| {
        format!(
            "cannot find the workspace directory {}: {error}",
            here.display()
        )
    })?;
    let steps = steps();
    let selected = match &options.only {
        None => steps.clone(),
        Some(names) => select(&steps, names)?,
    };
    let (folder, tree, commit) = prepare(&root, &options.out)?;
    let pin = pinned_toolchain()?;
    let toolchain = rustc_version()?;
    if version_of(&toolchain) != Some(pin.as_str()) {
        return Err(format!(
            "this is Rust {}, and the workflows pin {pin}: a proof is made with the compiler a \\
             release is built with. The tree was not checked out and nothing was run.",
            version_of(&toolchain).unwrap_or("?")
        ));
    }
    let checkout = folder.join("checkout");
    let logs = folder.join("logs");
    let gpu = folder.join("gpu");
    std::fs::create_dir_all(&logs)
        .map_err(|error| format!("cannot create the logs' folder: {error}"))?;
    clean_checkout(&root, &tree, &checkout, &folder.join("tree.tar"))?;
    let results = schedule(&selected, &checkout, &logs, &gpu, options.jobs);
    let adapter = results
        .values()
        .filter_map(|ran| ran.adapter.clone())
        .next()
        .unwrap_or_else(|| NO_ADAPTER.to_owned());
    let proof = Proof {
        tree: tree.clone(),
        commit,
        date: utc_now()?,
        toolchain,
        adapter,
        // A try's list is the steps it ran: `check` refuses its file as of another list.
        list: list_hash(&selected)?,
        steps: selected
            .iter()
            .map(|step| {
                let name = step.name.to_owned();
                let result = results
                    .get(step.name)
                    .map_or(StepResult::default(), |ran| ran.result);
                (name, result)
            })
            .collect(),
    };
    let (found, sentence) = faults(&proof, &tree, &steps, &pin);
    let mut report = String::new();
    for step in &selected {
        let said = match results.get(step.name) {
            Some(ran) if ran.result.exit == 0 => format!(
                "passed, {} test{}",
                ran.result.run,
                if ran.result.run == 1 { "" } else { "s" }
            ),
            Some(ran) if ran.result.exit == NOT_RUN => {
                "not run: a step it follows did not pass".to_owned()
            }
            Some(ran) => format!("FAILED, exit code {}", ran.result.exit),
            None => "not run".to_owned(),
        };
        report.push_str(&format!("{}: {said}\n", step.name));
    }
    // A try names fewer steps: its file is written when those passed, and `check` refuses it
    // for the steps it lacks.
    let (found, sentence) = if options.only.is_some() {
        faults(&proof, &tree, &selected, &pin)
    } else {
        (found, sentence)
    };
    // The report's lines are counted without what is said of them after.
    if !found.is_empty() {
        let mut said = report;
        said.push_str("no proof written: ");
        said.push_str(
            &found
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        );
        said.push('\n');
        return Err(said);
    }
    std::fs::write(&options.out, proof.to_text())
        .map_err(|error| format!("cannot write {}: {error}", options.out.display()))?;
    Ok(format!(
        "{report}{}{}",
        if options.only.is_some() {
            "a try with some of the steps: `check` refuses its file.\n"
        } else {
            ""
        },
        sentence
    ))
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

/// Runs `steps` in `checkout`, `jobs` at a time, in threads: a step starts when every step
/// it follows passed, and one whose predecessor did not pass is not run. All results come
/// back, however they ended. A log of each step is kept in `logs` under its name; `{gpu}` in a
/// command is `gpu`.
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
            let env = step.env.to_vec();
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
pub fn publish(args: impl Iterator<Item = String>) -> Result<String, String> {
    let mut file = None;
    let mut force = false;
    for arg in args {
        match arg.as_str() {
            "--force" => force = true,
            other if file.is_none() => file = Some(other.to_owned()),
            other => return Err(format!("unknown argument `{other}`. {USAGE}")),
        }
    }
    let Some(file) = file else {
        return Err(format!("the file of the proof is needed. {USAGE}"));
    };
    let steps = steps();
    let pin = pinned_toolchain()?;
    let proof = read_proof(Path::new(&file)).map_err(|fault| {
        format!("{fault} Nothing is printed to run: the file is not published.")
    })?;
    let (faults, _) = faults(&proof, &proof.tree, &steps, &pin);
    if !faults.is_empty() {
        return Err(format!("nothing is printed to run: {}", faults.join(" ")));
    }
    // The path as a shell takes it: single quotes, and a quote of its own escaped.
    let quoted = format!("'{}'", file.replace('\'', "'\\''"));
    let push = if force {
        "git push --force origin".to_owned()
    } else {
        "git push origin".to_owned()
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
/// 1 for a proof that does not stand or a run that made none (a sentence per fault), and 2
/// for a command line that cannot be read.
pub fn main(args: impl Iterator<Item = String>) -> std::process::ExitCode {
    match command(args) {
        Ended::Ok(said) => {
            println!("{said}");
            std::process::ExitCode::SUCCESS
        }
        Ended::Usage(message) => {
            eprintln!("{message}");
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
    Usage(String),
    /// A proof that does not stand, or a run that made none: a sentence a fault.
    Faults(Vec<String>),
}

fn command(args: impl Iterator<Item = String>) -> Ended {
    let mut args = args.peekable();
    match args.next().as_deref() {
        Some("list") if args.peek().is_none() => match list() {
            Ok(said) => Ended::Ok(said),
            Err(why) => Ended::Usage(why),
        },
        Some("run") => match run(args) {
            Ok(said) => Ended::Ok(said),
            Err(why) if why.contains(USAGE) => Ended::Usage(why),
            Err(why) => Ended::Faults(why.lines().map(str::to_owned).collect()),
        },
        Some("check") => match check(args) {
            Ok(Ok(said)) => Ended::Ok(said),
            Ok(Err(faults)) => Ended::Faults(faults),
            Err(why) => Ended::Usage(why),
        },
        Some("publish") => match publish(args) {
            Ok(said) => Ended::Ok(said),
            Err(why) if why.contains(USAGE) => Ended::Usage(why),
            Err(why) => Ended::Faults(why.lines().map(str::to_owned).collect()),
        },
        _ => Ended::Usage(format!(
            "usage: cargo xtask gate-proof <list|run|check|publish>\n{USAGE}"
        )),
    }
}
