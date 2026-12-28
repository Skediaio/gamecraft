//! What CI must keep true of the workflow files in `.github/workflows`, read as text (xtask has
//! no YAML parser, and the files are small and written by hand): GitHub runs only the light jobs
//! on a pull request and nothing on a push, the matrix of the picture shards is the shard count
//! of `gpu_tests`, a release publishes only after its gate and the check of its page passed,
//! nothing cancels a run of the gate the release pipeline calls, a job that tests the
//! window on its own builds the command line its relay tests start, and the scripts that
//! check a release's page import what the repository has.

use crate::gate_proof::{InCi, Step};
use crate::gpu_tests::SHARD_COUNT;
use crate::workflow_expr::{Run, job_runs};
use crate::{WINDOWS_STEP, WINDOWS_STEP_APP, WINDOWS_TARGET};
use std::collections::{BTreeMap, BTreeSet};

const CI: &str = include_str!("../../.github/workflows/ci.yml");
const RELEASE: &str = include_str!("../../.github/workflows/release.yml");

/// The block of `key` in a workflow file, the key indented by `indent` spaces: from the line
/// after `key:` up to the next key at that indentation or the end of the file.
fn block<'a>(workflow: &'a str, indent: usize, key: &str) -> &'a str {
    block_of(workflow, indent, key).unwrap_or_else(|| panic!("no `{key}` in the workflow"))
}

/// [`block`] for a key that may be absent. The key is a line of its own: at the start of the
/// slice (the first key of a block) or after a newline.
fn block_of<'a>(workflow: &'a str, indent: usize, key: &str) -> Option<&'a str> {
    let spaces = " ".repeat(indent);
    let head = format!("{spaces}{key}:\n");
    let at = if workflow.starts_with(&head) {
        0
    } else {
        workflow.find(&format!("\n{head}"))? + 1
    };
    let rest = &workflow[at + head.len()..];
    let mut end = rest.len();
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        if trimmed.len() > indent
            && trimmed.starts_with(&spaces)
            && !trimmed[indent..].starts_with([' ', '#'])
        {
            end = at;
            break;
        }
        at += line.len();
    }
    Some(&rest[..end])
}

/// Every job of ci.yml: the two a pull request runs, then those of the full gate. The window's
/// sound (`native-audio`) is a job of release.yml since 2026-12-27: a proof of the gate stands
/// in for this workflow, never for that job.
const JOBS: [&str; 7] = [
    "quick",
    "quick-tests",
    "check",
    "gpu-build",
    "gpu-tests",
    "wasm-hash",
    "deny",
];

/// The jobs a pull request runs, draft or ready.
const ON_A_PULL_REQUEST: [&str; 2] = ["quick", "quick-tests"];

/// The keys at `indent` spaces in a block, in its order: a line that starts with exactly that
/// indentation, is no comment or list item, and has a key before its colon.
fn keys(block: &str, indent: usize) -> Vec<&str> {
    let spaces = " ".repeat(indent);
    block
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix(&spaces)?;
            if rest.is_empty() || rest.starts_with([' ', '#', '-']) {
                return None;
            }
            rest.split_once(':').map(|(key, _)| key)
        })
        .collect()
}

/// A job's own `if:`, `None` when it has none: the line indented by four spaces, as GitHub
/// reads it (a condition folded over several lines is joined, and its `${{ }}` goes). A
/// step's `if:` is deeper, and says when the step runs, not the job.
fn condition(job: &str) -> Option<String> {
    condition_of(job)
}

/// The jobs a job's `needs: [a, b]` names.
fn needs(job: &str) -> Vec<&str> {
    let line = job
        .lines()
        .find(|line| line.trim_start().starts_with("needs:"))
        .unwrap_or_else(|| panic!("no `needs:` in the job:\n{job}"));
    let list = line.trim()[("needs:".len())..].trim();
    let inner = list
        .strip_prefix('[')
        .and_then(|list| list.strip_suffix(']'))
        .unwrap_or(list);
    inner
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect()
}

#[test]
fn gpu_matrix_is_the_shard_count() {
    let job = block(CI, 2, "gpu-tests");
    let matrix = format!(
        "shard: [{}]",
        (1..=SHARD_COUNT)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(
        job.contains(&matrix),
        "ci.yml: the gpu-tests matrix is not {matrix}"
    );
    let command = format!("--shard ${{{{ matrix.shard }}}}/{SHARD_COUNT} --prebuilt");
    assert!(
        job.contains(&command),
        "ci.yml: gpu-tests does not run `{command}`"
    );
    for (at, _) in job.match_indices("matrix.shard }}/") {
        let digits: String = job[at + "matrix.shard }}/".len()..]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        assert_eq!(
            digits,
            SHARD_COUNT.to_string(),
            "ci.yml: a shard count other than {SHARD_COUNT}"
        );
    }
}

#[test]
fn a_release_publishes_only_after_the_gate_and_the_page_s_check() {
    let mut publish = needs(block(RELEASE, 2, "publish"));
    publish.sort();
    assert_eq!(
        publish,
        [
            "build",
            "build-windows",
            "export-games",
            "gate",
            "native-audio",
            "page",
            "proof"
        ]
    );
    // Beside the gate: the binaries need the verified tag only, the Linux ones and the
    // Windows zips both; the games need both, since the sums cover both.
    assert_eq!(needs(block(RELEASE, 2, "build")), ["verify"]);
    assert_eq!(needs(block(RELEASE, 2, "build-windows")), ["verify"]);
    let mut games = needs(block(RELEASE, 2, "export-games"));
    games.sort();
    assert_eq!(games, ["build", "build-windows"]);
    let mut gate = needs(block(RELEASE, 2, "gate"));
    gate.sort();
    assert_eq!(gate, ["proof", "verify"]);
    assert_eq!(needs(block(RELEASE, 2, "proof")), ["verify"]);
    assert_eq!(needs(block(RELEASE, 2, "page")), ["export-games"]);
    // The gate is the ci workflow, on the tag verify checked, without build caches.
    let gate = block(RELEASE, 2, "gate");
    assert!(gate.contains("uses: ./.github/workflows/ci.yml"));
    assert!(gate.contains("ref: ${{ needs.verify.outputs.tag }}"));
    assert!(gate.contains("no_cache: true"));
    // The binaries and the games are made of that same commit.
    for job in ["build", "build-windows", "export-games", "page"] {
        assert!(
            block(RELEASE, 2, job).contains("ref: ${{ env.RELEASE_TAG }}"),
            "{job} does not check out the tag"
        );
    }
    // A job with `needs` runs when they succeeded, unless its `if` says always, also on failure
    // or on cancellation: publish says none of those. `!cancelled()` it does say, and must: a
    // skipped need (the gate, when a proof stood in) would skip it otherwise (the scenario test
    // reads its text under every run).
    let publish = block(RELEASE, 2, "publish").replace("!cancelled()", "");
    for condition in ["always()", "failure()", "cancelled()"] {
        assert!(
            !publish.contains(condition),
            "publish runs on `{condition}`"
        );
    }
    // A job skipped by its own `if` would let publish wait for nothing.
    // `gate` and `native-audio` have a condition, and it is never one of these: the proof
    // decides whether the gate runs, and a cancellation stops both (the scenario test reads
    // their text).
    for job in [
        "verify",
        "proof",
        "build",
        "build-windows",
        "export-games",
        "page",
    ] {
        assert!(condition(block(RELEASE, 2, job)).is_none(), "{job}");
    }
    for job in ["gate", "native-audio"] {
        let text = condition(block(RELEASE, 2, job)).unwrap_or_default();
        assert!(
            text.starts_with("!cancelled()") && !text.contains("always()"),
            "{job}: {text}"
        );
    }
    // Only publish writes to the repository.
    for job in [
        "verify",
        "proof",
        "gate",
        "native-audio",
        "build",
        "build-windows",
        "export-games",
        "page",
    ] {
        assert!(
            !block(RELEASE, 2, job).contains("contents: write"),
            "{job} may write"
        );
    }
    assert!(publish.contains("contents: write"));
}

/// The page is checked as it is published: the web zip of a game of the list, handed over by the
/// job that made it with the sums it wrote, compared with them, unpacked and played. Nothing is
/// built for the check. Both scripts run and neither may fail unnoticed.
#[test]
fn the_page_a_release_ships_is_the_page_that_is_played() {
    let job = block(RELEASE, 2, "page");
    let game = job
        .lines()
        .find_map(|line| line.trim().strip_prefix("PAGE_GAME: "))
        .unwrap_or_else(|| panic!("no PAGE_GAME:\n{job}"));
    let games = include_str!("../../examples/exports.json");
    assert!(
        games.contains(&format!("\"id\": \"{game}\"")),
        "`{game}` is no game of the release"
    );
    let handed = "name: gamecraft-${{ env.RELEASE_TAG }}-page";
    assert!(job.contains(handed), "{job}");
    let made = block(RELEASE, 2, "export-games");
    let at = made.find(handed).expect("export-games hands the page over");
    for file in [
        format!("dist/{game}-${{{{ env.RELEASE_TAG }}}}-web.zip"),
        "dist/SHA256SUMS".to_owned(),
    ] {
        assert!(made[at..].contains(&file), "`{file}` is not handed over");
    }
    assert!(made.find("sha256sum -- *").is_some_and(|sums| sums < at));
    let steps = [
        "sha256sum -c --ignore-missing SHA256SUMS",
        "unzip -q \"dist/${PAGE_GAME}-${RELEASE_TAG}-web.zip\"",
        "browser-smoke/smoke.mjs",
        "browser-smoke/plants-smoke.mjs",
    ];
    let places: Vec<_> = steps.iter().map(|step| job.find(step)).collect();
    assert!(places.iter().all(Option::is_some), "{places:?}\n{job}");
    assert!(places.is_sorted(), "{places:?}\n{job}");
    for build in ["trunk", "cargo ", "rust-toolchain"] {
        assert!(!job.contains(build), "the page is built again: `{build}`");
    }
    // Only the pictures are kept whatever happened.
    assert_eq!(job.matches("always()").count(), 1, "{job}");
}

/// The page job runs its two scripts from the checkout of the tag, and they wait on what the
/// page says through a module beside them (`page-wait.mjs`): a `./` import of a script of
/// `apps/gamecraft/browser-smoke` must name a file that is in the repository too, or the page
/// a release ships is not checked. Every script of the folder is read, the helper's with it.
#[test]
fn the_browser_checks_import_what_the_repository_has() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("apps/gamecraft/browser-smoke");
    let scripts: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap_or_else(|e| panic!("{e}")).path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "mjs"))
        .collect();
    assert!(scripts.len() >= 6, "{scripts:?}");
    for script in &scripts {
        let text =
            std::fs::read_to_string(script).unwrap_or_else(|e| panic!("{}: {e}", script.display()));
        for line in text.lines().filter(|line| line.contains(" from './")) {
            let name = line
                .rsplit_once(" from './")
                .map_or(line, |(_, rest)| rest)
                .trim_end_matches("';");
            assert!(
                dir.join(name).is_file(),
                "{} imports `{name}`, which is not beside it",
                script.display()
            );
        }
    }
}

/// What a run leaves on GitHub goes after a few days: what is published is on the release page.
#[test]
fn no_artefact_is_kept_longer_than_a_week() {
    for (name, workflow) in [("ci.yml", CI), ("release.yml", RELEASE)] {
        let uploads = workflow.split("uses: actions/upload-artifact@").skip(1);
        let mut count = 0;
        for upload in uploads {
            let step = upload.split("\n      - ").next().unwrap_or(upload);
            let days: u32 = step
                .lines()
                .find_map(|line| line.trim().strip_prefix("retention-days: "))
                .and_then(|days| days.trim().parse().ok())
                .unwrap_or_else(|| panic!("{name}: an artefact without a last day:\n{step}"));
            assert!((1..=7).contains(&days), "{name}: {days} days:\n{step}");
            count += 1;
        }
        assert!(count > 0, "{name}");
    }
}

/// The Windows export is made where a linker is (roadmap, M11): a Windows runner, whose
/// toolchain is x86_64-pc-windows-msvc. Nothing is cross-built any more and no step is
/// allowed to fail: a release ships the Windows zip of every game or is not published.
#[test]
fn the_windows_export_is_made_on_a_windows_runner_and_nothing_is_cross_built() {
    let job = block(RELEASE, 2, "build-windows");
    assert!(job.contains("runs-on: windows-latest"), "{job}");
    // Both programs of the release for the runner's own toolchain, with the window's sound as
    // on Linux (`build`).
    let build = "cargo build --locked --release -p gamecraft-cli -p gamecraft --features gamecraft/native-audio";
    assert!(job.contains(build), "{job}");
    // Every game of the list as a Windows zip around the window it built, named as the
    // release names them (docs/releasing.md, The games of a release).
    assert!(job.contains("cargo xtask export --list"), "{job}");
    let export =
        "cargo xtask export --no-build --project \"$project\" --world \"$world\" --target windows";
    assert!(job.contains(export), "{job}");
    assert!(job.contains("${game}-${RELEASE_TAG}-windows.zip"), "{job}");
    // Its zips are one artefact, which export-games takes in before the sums are written, so
    // SHA256SUMS covers them; export-games needs it, and publish needs export-games.
    assert!(
        job.contains("name: gamecraft-${{ env.RELEASE_TAG }}-windows"),
        "{job}"
    );
    assert!(
        block(RELEASE, 2, "export-games")
            .contains("name: gamecraft-${{ env.RELEASE_TAG }}-windows"),
        "export-games does not take the Windows zips"
    );
    assert!(
        !RELEASE.contains("x86_64-pc-windows-gnu") && !RELEASE.contains("mingw"),
        "a Windows cross-build is back"
    );
    assert!(
        !RELEASE.contains("continue-on-error"),
        "a step of the release may fail unnoticed"
    );
    // Nothing checks the programs for Windows before this job: it is where a change that breaks
    // them is seen, and publish needs it. It builds xtask there too, by running it. The gate's
    // check of its own (`check-windows`) compiled the same programs with the same features and
    // went (2026-12-26).
    assert!(!CI.contains("runs-on: windows"), "{CI}");
    assert!(needs(block(RELEASE, 2, "publish")).contains(&"build-windows"));
}

/// Every action the release uses is pinned to the commit its version resolves to
/// (docs/releasing.md): a release is built by the actions the developer read.
#[test]
fn every_action_of_the_release_is_pinned_to_a_commit() {
    let mut used = 0;
    for line in RELEASE.lines() {
        let Some(at) = line.find("uses: ") else {
            continue;
        };
        let action = line[at + "uses: ".len()..]
            .split_whitespace()
            .next()
            .unwrap_or("");
        // The workflow of this repository is called by its path, not by a version.
        if action.starts_with("./") {
            continue;
        }
        let Some((name, pin)) = action.rsplit_once('@') else {
            panic!("`{action}` is not pinned: {line}");
        };
        assert!(
            pin.len() == 40 && pin.bytes().all(|b| b.is_ascii_hexdigit()),
            "`{name}` is pinned to `{pin}`, not a commit: {line}"
        );
        used += 1;
    }
    assert!(used >= 10, "the release uses {used} actions");
}

/// GitHub runs as little as possible, and only on pull requests (owner, 2026-12-16): nothing
/// runs on a push, not to main and not to a `gate/<name>` branch. The full gate is `cargo xtask
/// ci` on the build server before a merge; on GitHub it runs only where the release pipeline
/// calls this workflow, on the tagged commit (`a_release_publishes_only_after_the_gate_and_the_page_s_check`).
#[test]
fn nothing_runs_on_a_push() {
    let on = block(CI, 0, "on");
    assert_eq!(
        keys(on, 2),
        ["pull_request", "workflow_call"],
        "ci.yml: a trigger other than a pull request and a release's call is back:\n{on}"
    );
    // Opened, on every push to it, reopened and marked ready: a ready pull request runs the
    // same light jobs as a draft, once more against main as it is at that moment.
    let pull_request = block(on, 2, "pull_request");
    assert!(
        pull_request.contains("types: [opened, synchronize, reopened, ready_for_review]"),
        "ci.yml: the pull request events changed:\n{pull_request}"
    );
    // What the release passes in: the commit to check out (empty is the event's own) and
    // whether to skip the build caches. release.yml names both.
    assert_eq!(
        keys(block(on, 2, "workflow_call"), 4),
        ["inputs"],
        "ci.yml: workflow_call has more than its inputs"
    );
    assert_eq!(
        keys(block(on, 4, "inputs"), 6),
        ["ref", "no_cache"],
        "ci.yml: the inputs of the gate changed"
    );
    let ref_input = block(on, 6, "ref");
    assert!(
        ref_input.contains("type: string") && ref_input.contains("default: \"\""),
        "ci.yml: the `ref` input changed:\n{ref_input}"
    );
    let no_cache = block(on, 6, "no_cache");
    assert!(
        no_cache.contains("type: boolean") && no_cache.contains("default: false"),
        "ci.yml: the `no_cache` input changed:\n{no_cache}"
    );
}

/// On a pull request, draft or ready, only the two light jobs run. Every other job is the full
/// gate's and runs when this is not a pull request: in a workflow that is called the `github`
/// context is the caller's, so its event cannot say `workflow_call`
/// (`a_run_that_is_not_a_pull_request_is_a_release`), and "not a pull request" is a release's
/// call while nothing else can start ci.yml. A pull request never starts the GPU shards, the
/// browser, a Windows runner or any other heavy job on GitHub.
#[test]
fn only_the_quick_jobs_run_on_a_pull_request() {
    let jobs = block(CI, 0, "jobs");
    let mut names = keys(jobs, 2);
    names.sort_unstable();
    let mut all = JOBS;
    all.sort_unstable();
    assert_eq!(
        names, all,
        "ci.yml: a job was added or removed; give it its event here and in the file"
    );
    for name in all {
        let job = block(CI, 2, name);
        let expected = if ON_A_PULL_REQUEST.contains(&name) {
            "github.event_name == 'pull_request'"
        } else {
            "github.event_name != 'pull_request'"
        };
        assert_eq!(
            condition(job).as_deref(),
            Some(expected),
            "ci.yml: `{name}` does not run on `{expected}` only:\n{job}"
        );
    }
}

/// The jobs of the full gate run when this is not a pull request, since a call cannot be read
/// from the event: in a workflow that is called the `github` context is the caller's (the event
/// payload, `GITHUB_SHA` and `GITHUB_REF` are: GitHub docs, *Events that trigger workflows*,
/// `workflow_call`), so `github.event_name` is `push` there for a tag and `workflow_dispatch` by
/// hand, never `workflow_call`. "Not a pull request" means a release only while nothing else can
/// start ci.yml, and this keeps it so: no trigger but a pull request and the call; one workflow
/// calls it, release.yml, in its `gate` job; and release.yml starts from a pushed `v*` tag or by
/// hand. The first version of 2026-12-16 read `workflow_call` there instead, which would have
/// skipped every job of a release's gate and published a release ungated (the review of that
/// day).
#[test]
fn a_run_that_is_not_a_pull_request_is_a_release() {
    assert_eq!(
        keys(block(CI, 0, "on"), 2),
        ["pull_request", "workflow_call"],
        "ci.yml: a trigger besides a pull request and the call makes `!= 'pull_request'` mean \
         more than a release"
    );
    // release.yml starts from a pushed tag, or by hand: never from a branch.
    let on = block(RELEASE, 0, "on");
    assert_eq!(
        keys(on, 2),
        ["push", "workflow_dispatch"],
        "release.yml: its triggers changed:\n{on}"
    );
    let push = block(on, 2, "push");
    assert!(
        push.contains("tags: [\"v*\"]") && !push.contains("branches"),
        "release.yml: a release starts from another push than a tag:\n{push}"
    );
    // The gate of release.yml is the one job that calls ci.yml, and no other workflow of the
    // repository calls it.
    let uses = "uses: ./.github/workflows/ci.yml";
    assert_eq!(
        RELEASE.matches(uses).count(),
        1,
        "release.yml calls ci.yml {n} times, not once",
        n = RELEASE.matches(uses).count()
    );
    assert!(
        block(RELEASE, 2, "gate").contains(uses),
        "the `gate` of release.yml is not what calls ci.yml"
    );
    let mut callers = Vec::new();
    // One level up from xtask's manifest: the repository's `.github/workflows`. (The
    // `include_str!` above is relative to this file, one level deeper.)
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../.github/workflows");
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {dir}: {e}"));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("cannot list {dir}: {e}"))
            .path();
        let is_workflow = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e == "yml" || e == "yaml");
        if !is_workflow {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        if text.contains(uses) {
            callers.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    callers.sort();
    assert_eq!(
        callers,
        ["release.yml"],
        "another workflow calls ci.yml: `!= 'pull_request'` would be more than a release"
    );
}

#[test]
fn a_pull_request_cancels_the_run_before_it_and_never_a_release() {
    let concurrency = block(CI, 0, "concurrency");
    // A pull request's runs are one group, by its number: its next push, or its being marked
    // ready, cancels the run before it.
    assert!(concurrency.contains(
        "github.event_name == 'pull_request' && format('pr-{0}', github.event.pull_request.number)"
    ));
    assert!(concurrency.contains("cancel-in-progress: ${{ github.event_name == 'pull_request' }}"));
    // The gate the release pipeline calls is known by the ref the release passed in (a call is
    // what fills `inputs`): a group of its own, named after the tag, and never cancelled. A
    // called run that was given no ref has a group of its run alone: nothing shares it, so
    // nothing cancels it either.
    assert!(concurrency.contains("format('release-{0}', inputs.ref || github.run_id)"));
    // No push is left to cancel a run or to be cancelled by one.
    assert!(
        !concurrency.contains("'push'"),
        "ci.yml: the concurrency names a push:\n{concurrency}"
    );
    // Workflow level, so the group is the run's, not each job's: the shards still run at once.
    assert!(block_of(CI, 4, "concurrency").is_none());
    // The release workflow itself has no group: nothing cancels a release run.
    assert!(!RELEASE.contains("\nconcurrency:"));
}

/// The full gate on GitHub (`check`) is `cargo xtask ci --no-gpu-tests`, which builds the
/// command line before its tests, and it requires it: xtask's tests of the export list open the
/// example games with the CLI, and skip, saying why, when the target directory holds none this
/// tree can use (none, or one older than the tree, as a warm build folder shared between
/// checkouts gives). A gate that forgot the build learns it loudly (AGENTS.md, rule 11):
/// `GAMECRAFT_REQUIRE_CLI=1` turns that skip into a failure, as `GAMECRAFT_REQUIRE_GPU=1` does a
/// missing adapter. The jobs of a pull request do not set it: `quick` builds no command line
/// and its xtask tests skip, and `quick-tests` builds one only for the window's relay tests.
#[test]
fn the_gate_requires_the_command_line_and_a_pull_request_does_not() {
    let check = block(CI, 2, "check");
    assert!(check.contains("cargo xtask ci --no-gpu-tests"), "{check}");
    let env = block(check, 8, "env");
    for name in ["GAMECRAFT_REQUIRE_GPU", "GAMECRAFT_REQUIRE_CLI"] {
        assert!(
            env.contains(&format!("{name}: 1")),
            "ci.yml: `check` does not set `{name}: 1`:\n{env}"
        );
    }
    for name in ON_A_PULL_REQUEST {
        let job = block(CI, 2, name);
        assert!(
            !job.contains("GAMECRAFT_REQUIRE_CLI"),
            "ci.yml: `{name}` requires a command line its xtask tests may not have:\n{job}"
        );
    }
    assert_eq!(
        CI.matches("GAMECRAFT_REQUIRE_CLI").count(),
        1,
        "ci.yml: GAMECRAFT_REQUIRE_CLI is set outside the `check` job"
    );
}

/// The step that builds the command line for the window's tests: `kindle_isle_peers` and
/// `relay_page` (`apps/gamecraft/tests`) start `gamecraft-cli` beside the window's own binary.
/// `cargo test --workspace` builds it for the command line's own tests; a job that tests the
/// window on its own does not, so each builds it first, in the same debug profile and with the
/// lock as it is. The release of showcase.42 failed its gate's `native-audio` job on this
/// (`.../target/debug/gamecraft-cli is not there: build the command line first`).
const CLI_BUILD: &str = "cargo build --locked -p gamecraft-cli";

/// The command line's build in `job` and where it stands against the line `after`: the build is
/// in the job and comes before it.
fn builds_the_cli_before(job: &str, job_name: &str, after: &str) {
    let Some(build_at) = job.find(CLI_BUILD) else {
        panic!(
            "{job_name} does not build the command line (`{CLI_BUILD}`) before `{after}`:\n{job}"
        );
    };
    let Some(after_at) = job.find(after) else {
        panic!("{job_name} does not run `{after}`:\n{job}");
    };
    assert!(
        build_at < after_at,
        "{job_name} runs `{after}` before it builds the command line:\n{job}"
    );
}

/// Every job that may test the window on its own builds the command line first (showcase.42's
/// release gate, 2026-12-20): `native-audio` of release.yml, always, and `quick-tests` when the
/// window is among the crates the pull request changes (its list is one `-p <crate>` a changed
/// crate, each followed by a space, so `-p gamecraft ` names the window and never
/// `gamecraft-cli`). No other job names the window's tests without the workspace: a job that
/// would is added here.
#[test]
fn a_job_that_tests_the_window_on_its_own_builds_the_command_line_first() {
    builds_the_cli_before(
        block(RELEASE, 2, "native-audio"),
        "release.yml: native-audio",
        "cargo test -p gamecraft --features native-audio",
    );
    let quick = block(CI, 2, "quick-tests");
    let step = concat!(
        "- name: The command line the window's relay tests start\n",
        "        if: contains(steps.crates.outputs.pkgs, '-p gamecraft ')\n",
        "        run: cargo build --locked -p gamecraft-cli\n"
    );
    assert!(
        quick.contains(step),
        "ci.yml: quick-tests lacks the step that builds the command line when the window is among \
         the changed crates:\n{quick}"
    );
    // The list that step reads: every changed crate as `-p <crate>`, a space after each.
    assert!(
        quick.contains("sed 's/^/-p /' | tr '\\n' ' '"),
        "ci.yml: the changed crates are no longer listed as `-p <crate>`, a space after each:\n{quick}"
    );
    builds_the_cli_before(
        quick,
        "quick-tests",
        "cargo test --no-fail-fast ${{ steps.crates.outputs.pkgs }}",
    );
    // The window's tests alone are named once, by `native-audio`; nowhere else, in either file.
    for (name, text) in [("ci.yml", CI), ("release.yml", RELEASE)] {
        assert_eq!(
            text.matches("cargo test -p gamecraft ").count(),
            usize::from(name == "release.yml"),
            "{name}: another job runs `cargo test -p gamecraft` alone: give it the command \
             line's build first, and say so in this test"
        );
    }
    // The release workflow tests the window's sound, and nothing else.
    assert_eq!(
        RELEASE.matches("cargo test").count(),
        1,
        "release.yml runs other tests than the window's sound: {}",
        RELEASE
            .lines()
            .filter(|line| line.contains("cargo test"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    // That job always runs: it needs the verified tag, and is skipped by no proof.
    let sound = block(RELEASE, 2, "native-audio");
    assert_eq!(
        condition(sound).as_deref(),
        Some("!cancelled() && needs.verify.result == 'success'")
    );
    assert_eq!(needs(sound), ["verify"]);
    // And publish needs it.
    assert!(needs(block(RELEASE, 2, "publish")).contains(&"native-audio"));
}

/// The `if:` of a job as GitHub reads it: a one-line condition as it stands, and one folded over
/// several lines (`>-`) with its lines joined by a space, as YAML folds them. The optional
/// `${{ }}` around it goes.
fn condition_of(job: &str) -> Option<String> {
    let mut lines = job.lines();
    let line = lines.find(|line| line.starts_with("    if: "))?;
    let rest = line.strip_prefix("    if: ")?.trim();
    let unfold = |text: &str| {
        text.trim()
            .strip_prefix("${{")
            .and_then(|text| text.strip_suffix("}}"))
            .unwrap_or(text)
            .trim()
            .to_owned()
    };
    if !matches!(rest, ">" | ">-" | "|" | "|-") {
        return Some(unfold(rest));
    }
    let mut parts = Vec::new();
    for line in lines {
        let indent = line.len() - line.trim_start().len();
        if line.trim().is_empty() || indent < 6 {
            break;
        }
        parts.push(line.trim());
    }
    Some(unfold(&parts.join(" ")))
}

/// The `env:` of a job itself (four spaces in: the job's, not a step's), `None` when it has
/// none: its keys and values as `KEY: value`.
fn job_env(job: &str) -> Option<Vec<String>> {
    let env = block_of(job, 4, "env")?;
    Some(
        env.lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .filter_map(|line| {
                line.trim()
                    .split_once(": ")
                    .map(|(k, v)| format!("{k}: {v}"))
            })
            .collect(),
    )
}

/// A job whose steps run tests of the workspace's crates builds test programs on a hosted
/// machine: the window's and gamecraft-render's are 370 to 520 MB each with line tables, 225
/// files over 50 MB, and the build directory stood at 76 GB while the linker was still at it
/// (`quick-tests` lost its machine 58 minutes in, 2026-12-27). The gate's shards build with
/// `CARGO_PROFILE_DEV_DEBUG=0` (xtask's `compile`) and so does every such job: as the `env:` of
/// the job, so that a command line built first and the tests that start it match. Every job
/// that runs the tests is found from the files themselves, so a job added to either is caught.
#[test]
fn every_job_that_runs_cargo_test_builds_without_debug_information() {
    const SETTING: &str = "CARGO_PROFILE_DEV_DEBUG: \"0\"";
    // Whether a job's steps run tests of the workspace's crates: `cargo test` for anything but
    // xtask alone (`quick` runs xtask's own, one small program), or `cargo xtask ci`, which
    // runs `cargo test --workspace` inside.
    let runs_tests = |job: &str| {
        job.lines().any(|line| {
            let indent = line.len() - line.trim_start().len();
            let trimmed = line.trim_start();
            // A step's `run:` line: `- run: cargo ...` at six spaces, or `run: cargo ...`
            // at eight under a `name:` and an `if:`.
            ((indent == 6 && trimmed.starts_with("- run: cargo "))
                || (indent == 8 && trimmed.starts_with("run: cargo ")))
                && (trimmed.contains("cargo test") || trimmed.contains("cargo xtask ci"))
                && !trimmed.contains("cargo test -p xtask")
        })
    };
    let mut tested = Vec::new();
    for (name, text) in [("ci.yml", CI), ("release.yml", RELEASE)] {
        let all = block(text, 0, "jobs");
        for job in keys(all, 2) {
            let block = block(all, 2, job);
            if !runs_tests(block) {
                continue;
            }
            tested.push(format!("{name}: {job}"));
            assert!(
                job_env(block).is_some_and(|env| env.iter().any(|pair| pair == SETTING)),
                "{name}: `{job}` runs the tests and builds them with debug information; give the \
                 job `env: {SETTING}`:\n{block}"
            );
        }
    }
    // The jobs there are, today: a job that starts running the tests is seen above, and this
    // says their number did not change unnoticed.
    let mut sorted = tested.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [
            "ci.yml: check",
            "ci.yml: quick-tests",
            "release.yml: native-audio"
        ],
        "the jobs that run the tests changed"
    );
    // And nowhere is the setting a step's own, where a command line built in another step
    // would not match the tests that start it.
    for (name, text) in [("ci.yml", CI), ("release.yml", RELEASE)] {
        for line in text.lines() {
            if line.contains("CARGO_PROFILE_DEV_DEBUG") {
                let indent = line.len() - line.trim_start().len();
                assert_eq!(
                    indent, 6,
                    "{name}: the setting is not the job's own:\n{line}"
                );
            }
        }
    }
}

const OK: &str = "success";
const FAILED: &str = "failure";
const SKIPPED: &str = "skipped";

/// A run of the release as its jobs before `publish` ended, and what `gate` and `publish` must
/// do in it. `good` is what `proof` wrote to its output: `None` when the job ended before it
/// wrote, as a job that failed on its fetch does.
struct Scenario<'a> {
    name: &'a str,
    cancelled: bool,
    /// `inputs.dry_run` of a run started by hand; `None` for a pushed tag.
    dry_run: Option<bool>,
    results: &'a [(&'a str, &'a str)],
    good: Option<&'a str>,
    gate_runs: bool,
    publish_runs: bool,
}

fn scenarios() -> Vec<Scenario<'static>> {
    const BUILT: [(&str, &str); 4] = [
        ("build", OK),
        ("build-windows", OK),
        ("export-games", OK),
        ("page", OK),
    ];
    let mut all = Vec::new();
    for dry_run in [None, Some(true), Some(false)] {
        all.push(Scenario {
            name: "a good proof stands in: the gate is skipped and the release is published",
            cancelled: false,
            dry_run,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", SKIPPED),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: Some("true"),
            gate_runs: false,
            publish_runs: dry_run != Some(true),
        });
    }
    all.extend([
        Scenario {
            name: "no proof on the remote: the gate runs in full and the release is published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", OK),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: Some("false"),
            gate_runs: true,
            publish_runs: true,
        },
        Scenario {
            name: "the proof job itself failed (a ref it could not read): the gate runs in full",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", FAILED),
                ("gate", OK),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: None,
            gate_runs: true,
            publish_runs: true,
        },
        Scenario {
            name: "the gate ran, for want of a good proof, and failed: nothing is published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", FAILED),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: Some("false"),
            gate_runs: true,
            publish_runs: false,
        },
        Scenario {
            name: "the gate ran and the run was cancelled: nothing is published",
            cancelled: true,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", "cancelled"),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: Some("false"),
            gate_runs: false,
            publish_runs: false,
        },
        Scenario {
            name: "a good proof but a build failed: nothing is published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", SKIPPED),
                ("build", FAILED),
                ("build-windows", OK),
                ("export-games", SKIPPED),
                ("page", SKIPPED),
            ],
            good: Some("true"),
            gate_runs: false,
            publish_runs: false,
        },
        Scenario {
            name: "a good proof but the page's check failed: nothing is published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", SKIPPED),
                ("build", OK),
                ("build-windows", OK),
                ("export-games", OK),
                ("page", FAILED),
            ],
            good: Some("true"),
            gate_runs: false,
            publish_runs: false,
        },
        Scenario {
            name: "the tag was not verified: no proof, no gate, nothing built, nothing published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", FAILED),
                ("proof", SKIPPED),
                ("gate", SKIPPED),
                ("build", SKIPPED),
                ("build-windows", SKIPPED),
                ("export-games", SKIPPED),
                ("page", SKIPPED),
            ],
            good: None,
            gate_runs: false,
            publish_runs: false,
        },
        Scenario {
            name: "neither a good proof nor a passed gate: nothing is published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", FAILED),
                ("gate", FAILED),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: None,
            gate_runs: true,
            publish_runs: false,
        },
        Scenario {
            name: "the gate skipped on a proof that is not good, which cannot happen: still \
                   nothing is published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", SKIPPED),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: Some("false"),
            // Were it to happen, the gate's own condition would have run it; publish says no
            // whatever the gate did.
            gate_runs: true,
            publish_runs: false,
        },
        Scenario {
            name: "a good proof but the window's sound failed: nothing is published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", SKIPPED),
                ("native-audio", FAILED),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: Some("true"),
            gate_runs: false,
            publish_runs: false,
        },
        Scenario {
            name: "a good proof, and the gate's result a success all the same (a rerun): published",
            cancelled: false,
            dry_run: None,
            results: &[
                ("verify", OK),
                ("proof", OK),
                ("gate", OK),
                BUILT[0],
                BUILT[1],
                BUILT[2],
                BUILT[3],
            ],
            good: Some("true"),
            gate_runs: false,
            publish_runs: true,
        },
    ]);
    all
}

/// release.yml, decided as GitHub decides it, under every run a release can be: `gate` runs
/// when no good proof stood for the tree, and `publish` demands "the proof is good or the gate
/// succeeded" and every build, the games and the page's check, and never runs on a gate that
/// failed or was cancelled (docs/releasing.md, *The gate proof*). GitHub's rules make it
/// intricate: a job with `needs` runs when they all succeeded and is skipped when one is
/// skipped, unless its `if` names a status function and asks for the rest itself; so `gate` and
/// `publish` name `!cancelled()` and every job they need, and this test evaluates exactly the
/// text of the file.
#[test]
fn the_release_publishes_on_a_good_proof_or_a_passed_gate_and_never_otherwise() {
    let gate = block(RELEASE, 2, "gate");
    let publish = block(RELEASE, 2, "publish");
    let gate_if = condition_of(gate);
    let publish_if = condition_of(publish);
    assert!(
        gate_if.is_some(),
        "release.yml: `gate` has no `if`, so it always runs, a good proof or not:\n{gate}"
    );
    assert!(
        publish_if.is_some(),
        "release.yml: `publish` has no `if`:\n{publish}"
    );
    for scenario in scenarios() {
        // The window's sound is a job of every release: it passed, unless the scenario says
        // it failed (`sound`).
        let mut results: BTreeMap<&str, &str> = scenario.results.iter().copied().collect();
        results.entry("native-audio").or_insert(OK);
        let run = Run {
            event: if scenario.dry_run.is_some() {
                "workflow_dispatch"
            } else {
                "push"
            },
            dry_run: scenario.dry_run,
            cancelled: scenario.cancelled,
            results,
            outputs: scenario
                .good
                .map(|good| vec![(("proof", "good"), good)])
                .unwrap_or_default()
                .into_iter()
                .collect(),
        };
        let gate_runs = job_runs(gate_if.as_deref(), &run);
        let publish_runs = job_runs(publish_if.as_deref(), &run);
        assert_eq!(
            (
                gate_runs.clone().unwrap_or(false),
                publish_runs.clone().unwrap_or(false)
            ),
            (scenario.gate_runs, scenario.publish_runs),
            "{}:\n  gate: {:?}\n  publish: {:?}",
            scenario.name,
            gate_if,
            publish_if
        );
        assert!(
            gate_runs.is_ok() && publish_runs.is_ok(),
            "{}",
            scenario.name
        );
    }
    // The conditions say so themselves, in so many words.
    let gate_if = gate_if.unwrap_or_default();
    let publish_if = publish_if.unwrap_or_default();
    for part in [
        "!cancelled()",
        "needs.verify.result == 'success'",
        "needs.proof.outputs.good != 'true'",
    ] {
        assert!(
            gate_if.contains(part),
            "release.yml: `gate` runs on `{gate_if}`, which does not say `{part}`"
        );
    }
    for part in [
        "!cancelled()",
        "needs.native-audio.result == 'success'",
        "needs.build.result == 'success'",
        "needs.build-windows.result == 'success'",
        "needs.export-games.result == 'success'",
        "needs.page.result == 'success'",
        "needs.gate.result == 'success'",
        "needs.proof.result == 'success'",
        "needs.proof.outputs.good == 'true'",
    ] {
        assert!(
            publish_if.contains(part),
            "release.yml: `publish` runs on `{publish_if}`, which does not demand `{part}`"
        );
    }
    assert!(!publish_if.contains("always()"), "{publish_if}");
    assert!(!gate_if.contains("always()"), "{gate_if}");
}

/// The `run:` lines of a job's steps that are commands of the gate: those of cargo and of the
/// xtask beside the picture binaries (the `- run: cargo ...` and `- run: ./gpu-artifacts/xtask
/// ...` lines), in their order. A `run:` that is neither (the adapter's packages, the unpacking
/// of the pictures) is the runner's, and an `env:` block under a line is not a step.
fn gate_runs(job: &str) -> Vec<&str> {
    job.lines()
        .filter_map(|line| line.trim_start().strip_prefix("- run: "))
        .filter(|run| run.starts_with("cargo ") || run.starts_with("./gpu-artifacts/xtask "))
        .collect()
}

/// The `env:` block of the step whose `run:` line is `run`, as `KEY=value`: the step's own
/// environment, which the proof repeats.
fn env_of(job: &str, run: &str) -> Vec<String> {
    let line = format!("- run: {run}\n");
    let Some(at) = job.find(&line) else {
        return Vec::new();
    };
    let rest = &job[at + line.len()..];
    let mut env = Vec::new();
    let mut in_env = false;
    for line in rest.lines() {
        let indent = line.len() - line.trim_start().len();
        if line.trim() == "env:" && indent == 8 {
            in_env = true;
            continue;
        }
        if !in_env {
            continue;
        }
        // The variables of the block are indented by ten, comments beside them; the first
        // line of another indentation ends it.
        if indent != 10 {
            break;
        }
        if line.trim_start().starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.trim().split_once(": ") {
            env.push(format!("{key}={value}"));
        }
    }
    env
}

/// The list of the proof (`gate_proof::steps`) is the gate of ci.yml: the `run:` lines of its
/// jobs that are not a pull request's, native-audio aside, which stays a job of the release. So
/// a step added to ci.yml only, or to the list only, fails here, as the shard count does.
#[test]
fn the_proof_s_list_is_the_gate_of_ci() {
    let steps = crate::gate_proof::steps();
    let proof_jobs: Vec<&str> = steps.iter().map(|step| step.job).collect();
    for job in ["check", "gpu-build", "gpu-tests", "wasm-hash", "deny"] {
        assert!(
            proof_jobs.contains(&job),
            "`{job}` is a job of the gate and not of the proof's list: {}",
            proof_jobs.join(", ")
        );
    }
    let mut listed = Vec::new();
    for step in &steps {
        let job = block(CI, 2, step.job);
        match &step.ci {
            InCi::Run(text) => {
                assert!(
                    gate_runs(job).contains(&text.as_str()),
                    "ci.yml: `{}` does not run `{text}`:\n{}",
                    step.job,
                    job
                );
                let mut env: Vec<String> = env_of(job, text)
                    .into_iter()
                    // The pictures a shard keeps are an artefact of the runner, not of the gate.
                    .filter(|pair| !pair.starts_with("GAMECRAFT_OUT_DIR="))
                    .collect();
                env.sort();
                let mut mine: Vec<String> = step
                    .env
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect();
                mine.sort();
                assert_eq!(
                    env, mine,
                    "the environment ci.yml gives `{text}` and the proof's step differ"
                );
                listed.push(step.name.to_owned());
            }
            InCi::DenyAction => {
                assert!(
                    job.contains("uses: EmbarkStudios/cargo-deny-action@")
                        && job.contains("command: check"),
                    "ci.yml: the `deny` job no longer runs cargo-deny with `check`:\n{job}"
                );
                listed.push(step.name.to_owned());
            }
        }
    }
    // Every cargo `run:` of every job that is not a pull request's is in the list: a step added
    // to ci.yml is added to the list too, or this fails.
    for job in JOBS
        .into_iter()
        .filter(|job| !ON_A_PULL_REQUEST.contains(job) && *job != "native-audio")
    {
        let block = block(CI, 2, job);
        for run in gate_runs(block) {
            let in_list = steps
                .iter()
                .any(|step| matches!(&step.ci, InCi::Run(text) if text == run));
            assert!(
                in_list,
                "ci.yml: `{job}` runs `{run}`, and the proof's list does not have it: a proof \
                 would stand in for a gate that does less"
            );
        }
    }
    // The list has no step that ci.yml does not have, and no step twice.
    let mut names: Vec<&str> = steps.iter().map(|step| step.name).collect();
    names.sort();
    let unique: BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(names.len(), unique.len(), "a step is in the list twice");
    assert_eq!(listed.len(), steps.len());
    // The Rust version is one, in both files, and the list's hash is git's over its text.
    let pin = crate::gate_proof::pinned_toolchain();
    assert!(pin.as_deref().is_ok_and(|pin| pin == "1.100.0"), "{pin:?}");
    let hash = crate::gate_proof::list_hash(&steps);
    // Git's id of the list's text: 40 hex digits.
    assert!(hash.as_deref().is_ok_and(is_id_text), "{hash:?}");
    // The text the hash is taken over: a step a line.
    let text = crate::gate_proof::list_text(&steps);
    assert_eq!(text.lines().count(), steps.len(), "{text}");
}

fn is_id_text(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

/// The picture tests of the proof: as many steps as the proof splits them into, each with its
/// `--shard N/M`, and together exactly the picture binaries of `gpu_tests`, each once (the
/// list of what is tested is the same on both sides; only the split differs). A proof that
/// ran one shard of sixteen, or a binary twice, stood for a gate that was not run.
#[test]
fn the_picture_steps_of_the_proof_together_are_every_picture_binary_once() {
    use crate::gpu_tests::{all as every_binary, shard_names};

    let steps = crate::gate_proof::steps();
    let picture: Vec<&Step> = steps
        .iter()
        .filter(|step| step.job == "gpu-tests")
        .collect();
    assert!(
        picture.len() >= 2,
        "the picture tests are {} step: they are the hours of the gate, and --jobs runs \
         independent steps side by side",
        picture.len()
    );
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for step in &picture {
        // `{gpu}/xtask gpu-tests --shard N/M --prebuilt {gpu}`
        let words: Vec<&str> = step.command.split_whitespace().collect();
        let n_m = words
            .iter()
            .position(|word| *word == "--shard")
            .and_then(|at| words.get(at + 1))
            .copied()
            .unwrap_or_else(|| {
                panic!(
                    "{} runs `{}`, which names no `--shard N/M`",
                    step.name, step.command
                )
            });
        let (n, m) = n_m
            .split_once('/')
            .unwrap_or_else(|| panic!("{}: `--shard {n_m}` is not `N/M`", step.name));
        let (n, m): (usize, usize) = n
            .parse()
            .ok()
            .zip(m.parse().ok())
            .unwrap_or_else(|| panic!("{}: `--shard {n_m}` is not two numbers", step.name));
        assert_eq!(
            m,
            picture.len(),
            "{} is one of {} steps, and says {n_m}",
            step.name,
            picture.len()
        );
        let all = shard_names(m);
        let mine = all
            .get(
                n.checked_sub(1)
                    .filter(|index| *index < m)
                    .unwrap_or(usize::MAX),
            )
            .unwrap_or_else(|| panic!("{}: shard {n_m} does not exist", step.name));
        assert!(!mine.is_empty(), "{} runs no binary", step.name);
        for name in mine {
            *seen.entry(name.clone()).or_insert(0) += 1;
        }
        assert_eq!(
            step.after,
            ["gpu-build"],
            "{} does not follow gpu-build",
            step.name
        );
    }
    for name in every_binary() {
        assert_eq!(
            seen.get(&name).copied().unwrap_or(0),
            1,
            "`{name}` is in the picture steps {} times: every picture binary exactly once",
            seen.get(&name).copied().unwrap_or(0)
        );
    }
    assert_eq!(
        seen.len(),
        every_binary().len(),
        "the picture steps name binaries that are not in the list: {:?}",
        seen.keys().collect::<Vec<_>>()
    );
}

/// The hash of the list is taken over what runs too: a step's `command` on the build server,
/// beside how ci.yml runs it. A command that changed while the hash stayed would let an old
/// proof stand for a gate that is no longer run the same way.
#[test]
fn the_hash_of_the_list_follows_the_command_of_a_step() {
    let steps = crate::gate_proof::steps();
    let hash = crate::gate_proof::list_hash(&steps);
    let mut changed = steps.clone();
    let picture = changed
        .iter_mut()
        .find(|step| step.job == "gpu-tests")
        .expect("a picture step");
    picture.command.push(' ');
    let other = crate::gate_proof::list_hash(&changed);
    assert_ne!(hash, other, "a changed command kept the hash of the list");
    let text = crate::gate_proof::list_text(&steps);
    for step in &steps {
        assert!(
            text.contains(&step.command),
            "the list's text does not name the command of `{}`",
            step.name
        );
    }
}

/// How the proof runs the picture steps beside ci.yml: the same command where the proof runs
/// it, and one thing more. `{gpu}` is the folder of the picture binaries, four shards are
/// sixteen (a way to spread the same tests over machines), and `-- --show-output` goes to the
/// harness of the picture binaries. That last is the proof's own: VisionCraft prints the
/// adapter a test opens with `eprintln!`, the harness captures what a passing test prints, and
/// only the flag puts it in the step's log, where the proof reads it (`gate_proof::adapter_of`).
/// ci.yml needs no name: nobody reads a shard's log for one. The first real proof run
/// (2026-12-27) passed every step and named no adapter.
#[test]
fn the_picture_steps_of_the_proof_run_what_ci_runs_with_the_output_shown() {
    use crate::gate_proof::PICTURE_STEPS;

    let steps = crate::gate_proof::steps();
    let mut pictures = 0;
    for step in steps.iter().filter(|step| step.job == "gpu-tests") {
        let InCi::Run(ci) = &step.ci else {
            panic!("{} is not run by a `run:` line", step.name);
        };
        let n = step
            .name
            .rsplit('-')
            .next()
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("{} names no shard number", step.name));
        let expected = ci
            .replace("./gpu-artifacts/xtask", "{gpu}/xtask")
            .replace(
                &format!("${{{{ matrix.shard }}}}/{SHARD_COUNT}"),
                &format!("{n}/{PICTURE_STEPS}"),
            )
            .replace("--prebuilt gpu-artifacts", "--prebuilt {gpu}")
            + " -- --show-output";
        assert_eq!(step.command, expected, "`{}`", step.name);
        pictures += 1;
    }
    assert_eq!(pictures, PICTURE_STEPS);
    // No other step hands anything to a harness: only the picture steps need a name in a log.
    for step in steps.iter().filter(|step| step.job != "gpu-tests") {
        assert!(
            !step.command.contains(" -- "),
            "`{}` hands `{}` to a harness",
            step.name,
            step.command
        );
    }
}

/// Nothing a proof says is expanded into a shell line: the adapter's name and the toolchain
/// are free text in a proof, and `${{ }}` in a `run:` is expanded before the shell reads it,
/// so a quote or a `$(...)` in a proof would run on the runner. The proof's outputs reach the
/// shell through `env:`, and are read as `"$NAME"`.
#[test]
fn what_a_proof_says_never_stands_in_a_shell_line() {
    let proof = block(RELEASE, 2, "proof");
    for line in proof.lines() {
        let trimmed = line.trim_start();
        let in_run = trimmed.starts_with("run:")
            || (trimmed.starts_with('-')
                && !trimmed.starts_with("- uses:")
                && !trimmed.starts_with("- name:")
                && !trimmed.starts_with("- id:"));
        if in_run && (trimmed.contains("steps.proof.outputs") || trimmed.contains("stood_in")) {
            panic!(
                "release.yml: the proof's output is expanded into a shell line; pass it \\
                 through `env:` and read `\"$STOOD_IN\":\\n{line}"
            );
        }
    }
    let summary = proof
        .lines()
        .find(|line| line.contains("GITHUB_STEP_SUMMARY"))
        .unwrap_or_else(|| panic!("no summary of the proof:\\n{proof}"));
    assert!(
        summary.contains("\"$STOOD_IN\""),
        "the summary reads the proof's sentence from the environment:\\n{summary}"
    );
    assert!(
        proof.contains("STOOD_IN: ${{ steps.proof.outputs.stood_in }}"),
        "the sentence is passed through `env:`:\\n{proof}"
    );
}

/// The Windows check runs on both sides (2026-12-27): xtask did not compile for
/// `x86_64-pc-windows-msvc` while a release's Windows job ran it there, and every release stood
/// still on `cargo xtask export --list`. So the job `quick` of ci.yml installs the target and
/// runs [`WINDOWS_STEP`], and `cargo xtask ci` runs the Windows check as its last step
/// ([`crate::run_ci`]). **They are not the same command since 2026-12-27**: the gate's adds
/// `--app`, which checks the window too, all its targets, warnings denied, because the first
/// that compiled the window for Windows was the release's own runner, after the tag. The job
/// `quick` keeps to xtask alone: it runs on every pull request, GitHub's minutes are scarce,
/// and the window's check is minutes against seconds. A target the job lacks fails the check
/// instead of skipping it.
#[test]
fn the_windows_check_runs_in_the_quick_job_and_in_ci_with_the_window() {
    let quick = block(CI, 2, "quick");
    let targets = quick
        .lines()
        .find(|line| line.trim_start().starts_with("targets:"))
        .unwrap_or_else(|| panic!("ci.yml: the job `quick` names no targets:\n{quick}"));
    let targets: Vec<&str> = targets
        .split_once(':')
        .map(|(_, list)| list)
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .collect();
    assert!(
        targets.contains(&WINDOWS_TARGET),
        "ci.yml: the job `quick` does not install `{WINDOWS_TARGET}` ({targets:?}); \
         the Windows check cannot run there"
    );
    let runs = |step: &str| {
        quick
            .lines()
            .any(|line| line.trim() == format!("- run: {step}"))
    };
    assert!(
        runs(WINDOWS_STEP),
        "ci.yml: the job `quick` does not run `{WINDOWS_STEP}`:\n{quick}"
    );
    assert!(
        !runs(WINDOWS_STEP_APP),
        "ci.yml: the job `quick` runs `{WINDOWS_STEP_APP}`: GitHub's minutes are scarce and it \
         runs on every pull request; the window's check belongs to `cargo xtask ci`:\n{quick}"
    );
    // The last step of `cargo xtask ci` is the one with the window, so the gate that a proof
    // stands for (the proof runs `ci` as its `check`) sees the window for Windows.
    let steps = crate::ci_steps(crate::CiFlags {
        with_gpu: false,
        nextest: false,
    });
    assert_eq!(
        steps.last().map(|(name, _)| *name),
        Some(WINDOWS_STEP_APP),
        "`cargo xtask ci` does not end with the Windows check of xtask and the window: {:?}",
        steps.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    // The two texts differ on the flag alone, and nothing else: one command, two widths.
    assert_eq!(
        WINDOWS_STEP_APP.strip_suffix(" --app"),
        Some(WINDOWS_STEP),
        "`{WINDOWS_STEP_APP}` is not `{WINDOWS_STEP}` with `--app`"
    );
}

/// The job `quick` is the gate of every pull request, and it ran a day (2026-12-28) on a lock
/// file that every `--locked` build refused: its steps format, lint and test without
/// `--locked`, and only a release's build said so. Its first step is the lock check of
/// `cargo xtask ci` and `cargo xtask check` ([`crate::check_lockfile`]), before the cache is
/// written, so a cache of the fault is not kept either.
#[test]
fn the_quick_job_begins_with_the_lockfile() {
    let quick = block(CI, 2, "quick");
    let steps: Vec<&str> = quick
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- run: "))
        .collect();
    let first = steps
        .first()
        .copied()
        .unwrap_or_else(|| panic!("ci.yml: the job `quick` runs no `- run:` step:\n{quick}"));
    assert_eq!(
        first,
        crate::LOCK_STEP,
        "ci.yml: the first `- run:` step of the job `quick` is `{first}`, and the lock file \
         is checked before all else:\n{quick}"
    );
}
