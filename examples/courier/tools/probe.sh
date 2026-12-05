#!/usr/bin/env bash
# Plays the Courier's world on a build host and summarises the final state: a development
# probe. Run through remote-build from the root of the repository:
#
#   remote-build --pool --pull examples/courier/.scratch/ env GAMECRAFT_CLI=target/release/gamecraft-cli \
#       bash examples/courier/tools/probe.sh [SCRIPT.json] [SECONDS] [TAG]
#
# Writes examples/courier/.scratch/<tag>.json (the state) and prints its summary
# (tools/summarize.py) with every character. Without a script the courier stands still.
set -euo pipefail
cd "$(dirname "$0")/../../.."
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else gc=(cargo run -q -p gamecraft-cli --); fi
script="${1:-}"
seconds="${2:-200}"
tag="${3:-probe}"
out="examples/courier/.scratch/$tag.json"
mkdir -p examples/courier/.scratch
if [ -n "$script" ] && [ "$script" != "-" ]; then
  "${gc[@]}" play examples/courier/world.gamecraft --script "$script" --seconds "$seconds" \
    --out-state "$out" > "$out.log"
else
  "${gc[@]}" play examples/courier/world.gamecraft --seconds "$seconds" --out-state "$out" > "$out.log"
fi
python3 examples/courier/tools/summarize.py "$out" --characters
