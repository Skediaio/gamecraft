#!/usr/bin/env bash
# Writes the world from build.json: `world.gamecraft`, what `run --new` builds from it, and
# the project's world files (`worlds/yard`: world.json and one layer) that `project.new` makes
# of it. The rest of the pack (pack.json with its sounds and HUD, hud/, menus/, lang/,
# assets/) is written by hand and by tools/make_sounds.py, and is untouched here.
#
#   bash examples/tumble/tools/make_project.sh
#
# Run it on a build server: it builds with cargo. `GAMECRAFT_CLI=/path/to/gamecraft-cli`
# runs a binary that is built already.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/tumble
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
tmp="$here/.tmp-project"
rm -rf "$tmp"
mkdir -p "$tmp"
"${gc[@]}" run --new '{"name": "Tumble", "seed": 3}' --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$tmp/build.log"
# `run` may not write, so the project is made over the control protocol, which may.
{
  echo "{\"id\": 1, \"method\": \"engine.execute\", \"params\": {\"command\": \"file.open\", \"params\": {\"path\": \"$PWD/$here/world.gamecraft\"}}}"
  echo "{\"id\": 2, \"method\": \"engine.execute\", \"params\": {\"command\": \"project.new\", \"params\": {\"path\": \"$tmp/tumble\", \"id\": \"tumble\", \"name\": \"Tumble\", \"world\": \"yard\"}}}"
} | "${gc[@]}" serve --file "$here/world.gamecraft" --automation-write-root . > "$tmp/new.log"
grep -q '"ok":true' "$tmp/new.log" || { cat "$tmp/new.log"; exit 1; }
rm -rf "$here/worlds"
cp -r "$tmp/tumble/worlds" "$here/worlds"
rm -rf "$tmp"
ls "$here/worlds/yard" "$here/worlds/yard/layers"
