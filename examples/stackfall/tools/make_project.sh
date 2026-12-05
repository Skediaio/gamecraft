#!/usr/bin/env bash
# Writes the project's world files from the world build.json builds: `project new` over
# world.gamecraft (one world, `well`, its entities on one layer). Run from anywhere:
#
#   bash examples/stackfall/tools/make_project.sh
#
# What it writes under worlds/ replaces examples/stackfall/project/worlds; the rest of the
# project (pack.json, controls.json, hud/, menus/, lang/) is written by hand and untouched.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# The CLI: `GAMECRAFT_CLI="/path/to/gamecraft-cli"` to run a built binary.
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else gc=(cargo run -q -p gamecraft-cli --); fi
here=examples/stackfall
tmp="$here/.tmp-project"
rm -rf "$tmp"
"${gc[@]}" project new "$tmp" --id stackfall --name Stackfall --world well \
  --from "$here/world.gamecraft" > /dev/null
rm -rf "$here/project/worlds"
mkdir -p "$here/project/worlds"
cp -r "$tmp/worlds/well" "$here/project/worlds/"
rm -rf "$tmp"
ls "$here/project/worlds/well" "$here/project/worlds/well/layers"
