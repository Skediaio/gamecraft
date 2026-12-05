#!/usr/bin/env bash
# Builds the Courier's world from its script: the world `build.json` makes from nothing, with
# the name and seed its README gives. Run from anywhere:
#
#   bash examples/courier/tools/make_world.sh
#
# The CLI: `GAMECRAFT_CLI="/path/to/gamecraft-cli"` to run a built binary, else `cargo run`.
# A step that fails ends the run with its error line (exit 1); nothing is written then.
set -euo pipefail
cd "$(dirname "$0")/../../.."
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else gc=(cargo run -q -p gamecraft-cli --); fi
"${gc[@]}" run --new '{"name": "Courier", "seed": 5}' \
  --script examples/courier/build.json --out examples/courier/world.gamecraft \
  > /dev/null
ls -la examples/courier/world.gamecraft
