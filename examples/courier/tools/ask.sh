#!/usr/bin/env bash
# Runs the requests of a JSONL file over the control protocol against the built world and
# keeps the replies in a log (a development probe). Run from the repository root:
#
#   bash examples/courier/tools/ask.sh            # .scratch/ask.jsonl -> .scratch/ask.log
#   ASK_FILE=... ASK_LOG=... bash examples/courier/tools/ask.sh
#
# On a build machine (a shared build directory may hold another branch's binary or none, so
# the CLI is built there unless SKIP_BUILD=1 and it is there). The world is rebuilt first; a project
# may be opened by the requests themselves (`project.open`). Writes go to the repository root.
set -euo pipefail
export GAMECRAFT_CLI="${GAMECRAFT_CLI:-target/debug/gamecraft-cli}"
if [ -z "${SKIP_BUILD:-}" ] || [ ! -x "$GAMECRAFT_CLI" ]; then
  if [ "$GAMECRAFT_CLI" = target/debug/gamecraft-cli ]; then cargo build -p gamecraft-cli; fi
fi
bash examples/courier/tools/make_world.sh > /dev/null
"$GAMECRAFT_CLI" serve --file examples/courier/world.gamecraft --automation-read-root . --automation-write-root . \
  < "${ASK_FILE:-examples/courier/.scratch/ask.jsonl}" > "${ASK_LOG:-examples/courier/.scratch/ask.log}"
