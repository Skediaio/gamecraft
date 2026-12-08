//! What CI must keep true of the workflow files in `.github/workflows`, read as text (xtask has
//! no YAML parser, and the files are small and written by hand): the matrix of the picture
//! shards is the shard count of `gpu_tests`, a release publishes only after its gate passed, and
//! no push cancels a run of the gate the release pipeline calls.

use crate::gpu_tests::SHARD_COUNT;

const CI: &str = include_str!("../../.github/workflows/ci.yml");
const RELEASE: &str = include_str!("../../.github/workflows/release.yml");

/// The block of `key` in a workflow file, the key indented by `indent` spaces: from the line
/// after `key:` up to the next key at that indentation or the end of the file.
fn block<'a>(workflow: &'a str, indent: usize, key: &str) -> &'a str {
    block_of(workflow, indent, key).unwrap_or_else(|| panic!("no `{key}` in the workflow"))
}

/// [`block`] for a key that may be absent.
fn block_of<'a>(workflow: &'a str, indent: usize, key: &str) -> Option<&'a str> {
    let spaces = " ".repeat(indent);
    let head = format!("\n{spaces}{key}:\n");
    let at = workflow.find(&head)?;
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
fn a_release_publishes_only_after_the_gate() {
    let mut publish = needs(block(RELEASE, 2, "publish"));
    publish.sort();
    assert_eq!(publish, ["build", "build-windows", "export-games", "gate"]);
    // Beside the gate: the binaries need the verified tag only, the Linux ones and the
    // Windows zips both; the games need both, since the sums cover both.
    assert_eq!(needs(block(RELEASE, 2, "build")), ["verify"]);
    assert_eq!(needs(block(RELEASE, 2, "build-windows")), ["verify"]);
    let mut games = needs(block(RELEASE, 2, "export-games"));
    games.sort();
    assert_eq!(games, ["build", "build-windows"]);
    assert_eq!(needs(block(RELEASE, 2, "gate")), ["verify"]);
    // The gate is the ci workflow, on the tag verify checked, without build caches.
    let gate = block(RELEASE, 2, "gate");
    assert!(gate.contains("uses: ./.github/workflows/ci.yml"));
    assert!(gate.contains("ref: ${{ needs.verify.outputs.tag }}"));
    assert!(gate.contains("no_cache: true"));
    // The binaries and the games are made of that same commit.
    for job in ["build", "build-windows", "export-games"] {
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
    // Only publish writes to the repository.
    for job in ["verify", "gate", "build", "build-windows", "export-games"] {
        assert!(
            !block(RELEASE, 2, job).contains("contents: write"),
            "{job} may write"
        );
    }
    assert!(publish.contains("contents: write"));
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
    // ci.yml checks the programs for Windows on every run, so a change that breaks Windows is
    // seen before a release builds it: checked, not linked, no tests and no pictures. xtask
    // too, since `build-windows` runs `cargo xtask export` there.
    let check = block(CI, 2, "check-windows");
    assert!(check.contains("runs-on: windows-latest"), "{check}");
    let check_command = "cargo check --locked --target x86_64-pc-windows-msvc -p gamecraft-cli -p gamecraft -p xtask --features gamecraft/native-audio";
    assert!(check.contains(check_command), "{check}");
    assert!(check.contains("ref: ${{ inputs.ref || '' }}"), "{check}");
    assert!(check.contains("if: inputs.no_cache != true"), "{check}");
    assert!(!check.contains("contents: write"), "{check}");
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

#[test]
fn a_push_cancels_the_run_it_supersedes_and_never_a_release() {
    let concurrency = block(CI, 0, "concurrency");
    // The gate the release pipeline calls is known by the ref the release passed in (only a
    // workflow_call sets `inputs`): a group of its own, named after the tag, so no push to main
    // is in it.
    assert!(concurrency.contains("(inputs.ref || '') != '' && format('release-{0}', inputs.ref)"));
    // A push, or a pull request's next push or its being marked ready, cancels the run before
    // it; a called run never does, whatever its event.
    assert!(concurrency.contains(
        "cancel-in-progress: ${{ (inputs.ref || '') == '' && (github.event_name == 'push' || \
         github.event_name == 'pull_request') }}"
    ));
    // A pull request's runs are one group, by its number.
    assert!(concurrency.contains(
        "github.event_name == 'pull_request' && format('pr-{0}', github.event.pull_request.number)"
    ));
    // Workflow level, so the group is the run's, not each job's: the shards still run at once.
    assert!(block_of(CI, 4, "concurrency").is_none());
    // The release workflow itself has no group: nothing cancels a release run.
    assert!(!RELEASE.contains("\nconcurrency:"));
}
