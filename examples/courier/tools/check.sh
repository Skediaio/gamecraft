#!/usr/bin/env bash
# Rebuilds the world and the CLI, regenerates the patrol timetable, searches a playthrough
# with tools/plan_search.py (into examples/courier/playthrough.json) and runs it in the
# engine (tools/verify.sh), in one pool slot so the CLI is built once:
#
#   remote-build --pool --pull examples/courier/.scratch/ --pull examples/courier/playthrough.json \
#     bash examples/courier/tools/check.sh
#
# The search's options go in SEARCH; SKIP_SEARCH=1 only plays the playthrough there; AI, FROM
# and TO go to verify.sh. Its trace comes back in .scratch/plan.log.
# Run from the repository root (remote-build does; `$0` is not the script there, so no cd).
set -euo pipefail
export GAMECRAFT_CLI=target/debug/gamecraft-cli
bash examples/courier/tools/timetable.sh
if [ -z "${SKIP_SEARCH:-}" ]; then
  python3 examples/courier/tools/plan_search.py ${SEARCH:---write} | tee examples/courier/.scratch/search.txt
fi
SKIP_BUILD=1 bash examples/courier/tools/verify.sh
