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
    assert_eq!(publish, ["build", "export-games", "gate"]);
    // Beside the gate: the binaries need the verified tag only, the games the binaries.
    assert_eq!(needs(block(RELEASE, 2, "build")), ["verify"]);
    assert_eq!(needs(block(RELEASE, 2, "export-games")), ["build"]);
    assert_eq!(needs(block(RELEASE, 2, "gate")), ["verify"]);
    // The gate is the ci workflow, on the tag verify checked, without build caches.
    let gate = block(RELEASE, 2, "gate");
    assert!(gate.contains("uses: ./.github/workflows/ci.yml"));
    assert!(gate.contains("ref: ${{ needs.verify.outputs.tag }}"));
    assert!(gate.contains("no_cache: true"));
    // The binaries and the games are made of that same commit.
    for job in ["build", "export-games"] {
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
    for job in ["verify", "gate", "build", "export-games"] {
        assert!(
            !block(RELEASE, 2, job).contains("contents: write"),
            "{job} may write"
        );
    }
    assert!(publish.contains("contents: write"));
}

#[test]
fn a_push_cancels_the_run_it_supersedes_and_never_a_release() {
    let concurrency = block(CI, 0, "concurrency");
    // The gate the release pipeline calls is known by the ref the release passed in (only a
    // workflow_call sets `inputs`): a group of its own, named after the tag, so no push to main
    // is in it.
    assert!(concurrency.contains("(inputs.ref || '') != '' && format('release-{0}', inputs.ref)"));
    // Only a push to main cancels the run before it; a called run never does, whatever its
    // event.
    assert!(concurrency.contains(
        "cancel-in-progress: ${{ (inputs.ref || '') == '' && github.event_name == 'push' }}"
    ));
    // Workflow level, so the group is the run's, not each job's: the shards still run at once.
    assert!(block_of(CI, 4, "concurrency").is_none());
    // The release workflow itself has no group: nothing cancels a release run.
    assert!(!RELEASE.contains("\nconcurrency:"));
}
