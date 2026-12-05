#!/usr/bin/env bash
# Builds the Courier's world and writes the patrol timetable beside the other scratch files,
# in one go on a build host (through remote-build): `tools/make_world.sh`, then
# `tools/timetable.py` for 300 s. Run from anywhere; `GAMECRAFT_CLI` as for make_world.sh.
set -euo pipefail
cd "$(dirname "$0")/../../.."
export GAMECRAFT_CLI="${GAMECRAFT_CLI:-target/debug/gamecraft-cli}"
# A pool slot is shared by every worktree of the repository, so its binary may be another
# branch's: build the CLI first (SKIP_BUILD=1 to trust it).
# (a pool slot is shared by every worktree of the repository, so its binary may be another
# branch's or missing: SKIP_BUILD=1 only trusts a binary that is there)
if [ -z "${SKIP_BUILD:-}" ] || [ ! -x "$GAMECRAFT_CLI" ]; then
  if [ "$GAMECRAFT_CLI" = target/debug/gamecraft-cli ]; then cargo build -p gamecraft-cli; fi
fi
ls -la "$GAMECRAFT_CLI"
bash examples/courier/tools/make_world.sh > /dev/null
python3 examples/courier/tools/timetable.py "$GAMECRAFT_CLI" examples/courier/world.gamecraft \
  examples/courier/.scratch/timetable.json 330
