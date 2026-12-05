#!/usr/bin/env bash
# Builds the pack's world from build.json and writes the project's world files from it.
# Run from anywhere:
#
#   bash examples/skyllop/tools/make_project.sh
#
# `world.gamecraft` is what `run --new` builds from `build.json`; `project new` then writes
# `project/worlds/climb` (world.json and one layer) from it. The rest of the project
# (pack.json, controls.json, hud/, menus/, lang/, assets/) is written by tools/generate.py
# and tools/make_sounds.py and is untouched here.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# `GAMECRAFT_CLI=/path/to/gamecraft-cli` runs a built binary (else cargo run, which on a
# build server is the way: never cargo on orca-server).
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else gc=(cargo run -q -p gamecraft-cli --); fi
here=examples/skyllop
tmp="$here/.tmp-project"
rm -rf "$tmp"
"${gc[@]}" run --new "{\"name\": \"Skyllop\", \"seed\": 11}" --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$here/.build.log"
rm -rf "$here/project/worlds" "$tmp"
"${gc[@]}" project new "$tmp" --id skyllop --name Skyllop --world climb \
  --from "$here/world.gamecraft" > /dev/null
mkdir -p "$here/project/worlds"
cp -r "$tmp/worlds/climb" "$here/project/worlds/"
rm -rf "$tmp"
ls "$here/project/worlds/climb" "$here/project/worlds/climb/layers"
