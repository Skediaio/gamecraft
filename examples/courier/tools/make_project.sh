#!/usr/bin/env bash
# Writes the project's world files from the build script: the world build.json builds, made a
  echo "{\"id\": 2, \"method\": \"engine.execute\", \"params\": {\"command\": \"project.new\", \"params\": {\"path\": \"$tmp/courier\", \"id\": \"courier\", \"name\": \"Courier\", \"world\": \"town\"}}}"
#
#   bash examples/courier/tools/make_project.sh
#
# What `project.new` writes under worlds/ replaces examples/courier/project/worlds; the
# rest of the project (pack.json with its sounds and HUD, controls.json, hud/, assets/) is
# written by hand and untouched here.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# The CLI: `GAMECRAFT_CLI="/path/to/gamecraft-cli"` to run a built binary.
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else gc=(cargo run -q -p gamecraft-cli --); fi
tmp="examples/courier/.tmp-project"
rm -rf "$tmp"
mkdir -p "$tmp"
"${gc[@]}" run --new '{"name": "Courier", "seed": 5}' \
  --script examples/courier/build.json --out "$tmp/world.gamecraft" > /dev/null
# `run` may not write, so the project is made over the control protocol, which may.
{
  echo "{\"id\": 1, \"method\": \"engine.execute\", \"params\": {\"command\": \"file.open\", \"params\": {\"path\": \"$PWD/$tmp/world.gamecraft\"}}}"
  echo "{\"id\": 2, \"method\": \"engine.execute\", \"params\": {\"command\": \"project.new\", \"params\": {\"path\": \"$tmp/courier\", \"id\": \"courier\", \"name\": \"Courier\", \"world\": \"town\"}}}"
} | "${gc[@]}" serve --file "$tmp/world.gamecraft" --automation-write-root . > "$tmp/new.log"
grep -q '"ok":true' "$tmp/new.log" || { cat "$tmp/new.log"; exit 1; }
rm -rf examples/courier/project/worlds
cp -r "$tmp/courier/worlds" examples/courier/project/worlds
rm -rf "$tmp"
ls examples/courier/project/worlds/town examples/courier/project/worlds/town/layers
