#!/usr/bin/env bash
# Builds the Courier's world and writes the patrol timetable beside the other scratch files
# (`.scratch/timetable.json`, 330 s of the idle world), in one go on a build machine:
# `tools/make_world.sh`, then `tools/timetable.py`. Run from anywhere; `GAMECRAFT_CLI` as for
# make_world.sh.
set -euo pipefail
cd "$(dirname "$0")/../../.."
export GAMECRAFT_CLI="${GAMECRAFT_CLI:-target/debug/gamecraft-cli}"
# (a shared build directory may hold another branch's binary or none: SKIP_BUILD=1 only
# trusts a binary that is there)
if [ -z "${SKIP_BUILD:-}" ] || [ ! -x "$GAMECRAFT_CLI" ]; then
  if [ "$GAMECRAFT_CLI" = target/debug/gamecraft-cli ]; then cargo build -p gamecraft-cli; fi
fi
ls -la "$GAMECRAFT_CLI"
bash examples/courier/tools/make_world.sh > /dev/null
python3 examples/courier/tools/timetable.py "$GAMECRAFT_CLI" examples/courier/world.gamecraft \
  examples/courier/.scratch/timetable.json 330
