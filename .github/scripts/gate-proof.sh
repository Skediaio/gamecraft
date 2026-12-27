#!/bin/sh
# The shell of the `proof` job of release.yml (docs/releasing.md, *The gate proof*): does a
# proof of the full gate stand for the tagged commit's tree?
#
#   GITHUB_OUTPUT      the file the job's outputs are written to (`good`, `stood_in`)
#   GATE_PROOF_TREE    the tree the tag's commit gives
#   GATE_PROOF_XTASK   the xtask to run (`cargo xtask` by hand, the built binary on a runner)
#
# Fetches `refs/gate-proofs/<tree>` and reads `gate-proof.txt` of it. A proof that is missing,
# of another tree, of another list, failed, skipped or unreadable is `good=false`: the gate
# then runs in full, as before. The script itself ends 0 for every one of those; it ends 1
# only when it could not decide (the tree is not given, xtask could not start).
set -u

# GATE_PROOF_TREE is not given: the tree of the checkout the job is in.
tree=${GATE_PROOF_TREE:-$(git rev-parse 'HEAD^{tree}' 2>/dev/null)}
output=${GITHUB_OUTPUT:-/dev/null}
xtask=${GATE_PROOF_XTASK:-cargo xtask}

[ -n "$tree" ] || { echo "no tree: GATE_PROOF_TREE is not given and this is no git checkout." >&2; exit 1; }

good=false
stood_in="none"
file=$(mktemp)
trap 'rm -f "$file"' EXIT

# The fetch says on stderr why it failed (a ref that is not there): the job's log keeps it.
if git fetch --quiet --depth=1 origin "refs/gate-proofs/$tree" \
    && git show "FETCH_HEAD:gate-proof.txt" > "$file"; then
    # Only standard output is the sentence (one line): standard error is cargo's building and
    # the faults of the proof, for the log.
    if text=$($xtask gate-proof check "$file" --tree "$tree"); then
        good=true
        stood_in=$text
    fi
else
    text="No proof is on refs/gate-proofs/$tree."
fi

{
    echo "good=$good"
    echo "stood_in=$stood_in"
} >> "$output"
printf '%s\n' "$text"
[ "$good" = true ] && echo "The proof stands in for the gate of tree $tree." \
    || echo "No good proof for tree $tree: the gate runs in full."
exit 0
