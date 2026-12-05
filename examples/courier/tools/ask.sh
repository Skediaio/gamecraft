#!/usr/bin/env bash
# Runs the requests of examples/courier/.scratch/ask.jsonl over the control protocol against
# the built world and keeps the replies in .scratch/ask.log (a development probe).
set -euo pipefail
cd "$(dirname "$0")/../../.."
export GAMECRAFT_CLI="${GAMECRAFT_CLI:-target/release/gamecraft-cli}"
# The world is rebuilt first: a local world.gamecraft would otherwise be synced over the
# build host's (it is git-ignored, so never keep one locally).
bash examples/courier/tools/make_world.sh > /dev/null
"$GAMECRAFT_CLI" serve --file examples/courier/world.gamecraft < "${ASK_FILE:-examples/courier/.scratch/ask.jsonl}" > "${ASK_LOG:-examples/courier/.scratch/ask.log}"
