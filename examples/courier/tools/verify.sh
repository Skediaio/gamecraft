#!/usr/bin/env bash
# Plays a plan (a play script `tools/plan_search.py --write` made) on a build host and keeps
# its trace in .scratch/plan.log: `tools/run_plan.py --quiet-steps` over the built world.
# Run from anywhere through remote-build: `bash examples/courier/tools/verify.sh [PLAN.json]`;
# with `AI=ID FROM=S TO=S` the steps in that window go in 10-tick pieces with `ai.inspect` of
# the patrol after each (when does the watch notice the courier?).
set -euo pipefail
cd "$(dirname "$0")/../../.."
export GAMECRAFT_CLI="${GAMECRAFT_CLI:-target/debug/gamecraft-cli}"
# (a pool slot is shared by every worktree of the repository, so its binary may be another
# branch's or missing: SKIP_BUILD=1 only trusts a binary that is there)
if [ -z "${SKIP_BUILD:-}" ] || [ ! -x "$GAMECRAFT_CLI" ]; then
  if [ "$GAMECRAFT_CLI" = target/debug/gamecraft-cli ]; then cargo build -p gamecraft-cli; fi
fi
plan="${1:-examples/courier/playthrough.json}"
bash examples/courier/tools/make_world.sh > /dev/null
python3 examples/courier/tools/run_plan.py "$GAMECRAFT_CLI" examples/courier/world.gamecraft "$plan" --quiet-steps ${AI:+--ai "$AI" --from "$FROM" --to "$TO"} \
  > examples/courier/.scratch/plan.log 2>&1 || true
tail -3 examples/courier/.scratch/plan.log
