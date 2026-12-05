#!/usr/bin/env bash
# Writes the project's world files from the build script: the world build.json builds, made a
# project with `project.new` (one world, `cave`, its entities on one layer). Run from anywhere:
#
#   bash examples/hollow-bell/tools/make_project.sh
#
# What `project.new` writes under worlds/ replaces examples/hollow-bell/project/worlds; the
# rest of the project (pack.json with its sounds and HUD, controls.json, hud/, assets/) is
# written by hand and untouched here.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# The CLI: `GAMECRAFT_CLI="/path/to/gamecraft-cli"` to run a built binary.
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else gc=(cargo run -q -p gamecraft-cli --); fi
tmp="examples/hollow-bell/.tmp-project"
rm -rf "$tmp"
mkdir -p "$tmp"
"${gc[@]}" run --new '{"name": "Hollow Bell", "seed": 8}' \
  --script examples/hollow-bell/build.json --out "$tmp/world.gamecraft" > /dev/null
# `run` may not write, so the project is made over the control protocol, which may.
{
  echo "{\"id\": 1, \"method\": \"engine.execute\", \"params\": {\"command\": \"file.open\", \"params\": {\"path\": \"$PWD/$tmp/world.gamecraft\"}}}"
  echo "{\"id\": 2, \"method\": \"engine.execute\", \"params\": {\"command\": \"project.new\", \"params\": {\"path\": \"$tmp/hollow-bell\", \"id\": \"hollow-bell\", \"name\": \"Hollow Bell\", \"world\": \"cave\"}}}"
} | "${gc[@]}" serve --file "$tmp/world.gamecraft" --automation-write-root . > "$tmp/new.log"
grep -q '"ok":true' "$tmp/new.log" || { cat "$tmp/new.log"; exit 1; }
rm -rf examples/hollow-bell/project/worlds
cp -r "$tmp/hollow-bell/worlds" examples/hollow-bell/project/worlds
rm -rf "$tmp"
ls examples/hollow-bell/project/worlds/cave examples/hollow-bell/project/worlds/cave/layers
