#!/usr/bin/env bash
# Builds the example from its sources, with the CLI of this checkout: the world from
# `build.json` (written by `tools/garden.py`, with the playthroughs), then the project's world
# folder from the world. Run from anywhere, on a machine that may build:
#
#   bash examples/mirror-garden/tools/build.sh
#
# `GAMECRAFT_CLI=/path/to/gamecraft-cli` uses a built binary (an exported bundle's `cli` too).
# The rest of the project (pack.json, controls.json, hud/, menus/, lang/) is written by hand.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/mirror-garden
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("${GAMECRAFT_CLI}"); else gc=(cargo run -q -p gamecraft-cli --); fi
# The generator needs only Python; where there is none, `build.json` is the committed one.
if command -v python3 > /dev/null; then python3 "$here/tools/garden.py"; fi
"${gc[@]}" run --new '{"name": "Mirror Garden", "seed": 11}' \
  --script "$here/build.json" --out "$here/world.gamecraft"
tmp="$here/.tmp-project"
rm -rf "$tmp"
"${gc[@]}" project new "$tmp" --id mirror-garden --name Mirror-Garden --world garden \
  --from "$here/world.gamecraft" > /dev/null
rm -rf "$here/project/worlds"
mkdir -p "$here/project/worlds"
cp -r "$tmp/worlds/garden" "$here/project/worlds/"
rm -rf "$tmp"
echo "built $here/world.gamecraft and $here/project/worlds/garden"
