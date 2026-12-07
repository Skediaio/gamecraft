#!/usr/bin/env bash
# Builds the pack's world from build.json and writes the project's world files from it.
# Run from anywhere:
#
#   bash examples/lamplighter-drift/tools/make_project.sh
#
# `world.gamecraft` is what `run --new` builds from `build.json`; `project new` then writes
# `project/worlds/drift` (world.json and its layers) and `project/prefabs/` from it. The rest
# of the project (pack.json, controls.json, hud/, menus/, lang/) is written by tools/generate.py,
# and the pictures by tools/make_sheets.py; neither is touched here.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# Run it on a build server: it builds with cargo. `GAMECRAFT_CLI=/path/to/gamecraft-cli`
# runs a binary that is built already.
here=examples/lamplighter-drift
tmp="$here/.tmp-project"
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
rm -rf "$tmp"
"${gc[@]}" run --new '{"name": "Lamplighter Drift", "seed": 6}' --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$here/.build.log"
rm -rf "$here/project/worlds" "$here/project/prefabs" "$tmp"
"${gc[@]}" project new "$tmp" --id lamplighter-drift --name "Lamplighter Drift" --world drift \
  --from "$here/world.gamecraft" > /dev/null
mkdir -p "$here/project"
cp -r "$tmp/worlds" "$here/project/"
if [ -d "$tmp/prefabs" ]; then cp -r "$tmp/prefabs" "$here/project/"; fi
rm -rf "$tmp"
ls "$here/project/worlds/drift" "$here/project/worlds/drift/layers" 2>/dev/null
