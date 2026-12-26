//! What CI must keep true of the workflow files in `.github/workflows`, read as text (xtask has
//! no YAML parser, and the files are small and written by hand): GitHub runs only the light jobs
//! on a pull request and nothing on a push, the matrix of the picture shards is the shard count
//! of `gpu_tests`, a release publishes only after its gate and the check of its page passed,
//! nothing cancels a run of the gate the release pipeline calls, and a job that tests the
//! window on its own builds the command line its relay tests start.

use crate::gpu_tests::SHARD_COUNT;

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

/// Every job of ci.yml: the two a pull request runs, then those of the full gate.
const JOBS: [&str; 8] = [
    "quick",
    "quick-tests",
    "check",
    "gpu-build",
    "gpu-tests",
    "wasm-hash",
    "native-audio",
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

/// A job's own `if:`, `None` when it has none: the line indented by four spaces. A step's `if:`
/// is deeper, and says when the step runs, not the job.
fn condition(job: &str) -> Option<&str> {
    job.lines().find_map(|line| line.strip_prefix("    if: "))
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
        ["build", "build-windows", "export-games", "gate", "page"]
    );
    // Beside the gate: the binaries need the verified tag only, the Linux ones and the
    // Windows zips both; the games need both, since the sums cover both.
    assert_eq!(needs(block(RELEASE, 2, "build")), ["verify"]);
    assert_eq!(needs(block(RELEASE, 2, "build-windows")), ["verify"]);
    let mut games = needs(block(RELEASE, 2, "export-games"));
    games.sort();
    assert_eq!(games, ["build", "build-windows"]);
    assert_eq!(needs(block(RELEASE, 2, "gate")), ["verify"]);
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
    // or on cancellation: publish says none of them.
    let publish = block(RELEASE, 2, "publish");
    for condition in ["always()", "!cancelled()", "failure()", "cancelled()"] {
        assert!(
            !publish.contains(condition),
            "publish runs on `{condition}`"
        );
    }
    // A job skipped by its own `if` would let publish wait for nothing.
    for job in [
        "verify",
        "gate",
        "build",
        "build-windows",
        "export-games",
        "page",
    ] {
        assert_eq!(condition(block(RELEASE, 2, job)), None, "{job}");
    }
    // Only publish writes to the repository.
    for job in [
        "verify",
        "gate",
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
            condition(job),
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
            "ci.yml: {job_name} does not build the command line (`{CLI_BUILD}`) before `{after}`:\n{job}"
        );
    };
    let Some(after_at) = job.find(after) else {
        panic!("ci.yml: {job_name} does not run `{after}`:\n{job}");
    };
    assert!(
        build_at < after_at,
        "ci.yml: {job_name} runs `{after}` before it builds the command line:\n{job}"
    );
}

/// Every job that may test the window on its own builds the command line first (showcase.42's
/// release gate, 2026-12-20): `native-audio`, always, and `quick-tests` when the window is
/// among the crates the pull request changes (its list is one `-p <crate>` a changed crate, each
/// followed by a space, so `-p gamecraft ` names the window and never `gamecraft-cli`). No
/// other job names the window's tests without the workspace, and the release workflow tests
/// nothing: a job that would is added here.
#[test]
fn a_job_that_tests_the_window_on_its_own_builds_the_command_line_first() {
    builds_the_cli_before(
        block(CI, 2, "native-audio"),
        "native-audio",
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
    // The window's tests alone are named once, by `native-audio`; nowhere else.
    assert_eq!(
        CI.matches("cargo test -p gamecraft ").count(),
        1,
        "ci.yml: another job runs `cargo test -p gamecraft` alone: give it the command line's \
         build first, and say so in this test"
    );
    assert!(
        !RELEASE.contains("cargo test"),
        "release.yml runs tests: {}",
        RELEASE
            .lines()
            .find(|line| line.contains("cargo test"))
            .unwrap_or("")
    );
}
