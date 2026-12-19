#!/usr/bin/env bash
# Writes the world from build.json: `world.gamecraft`, what `run --new` builds from it, and
# the project's world files (`worlds/island`: world.json and one layer) that `project.new` makes
# of it. The rest of the pack (pack.json with its sounds and HUD, hud/, menus/, lang/,
# assets/) is written by hand and by tools/make_sounds.py, and is untouched here.
#
#   bash examples/lanterns/tools/make_project.sh
#
# Run it on a build server: it builds with cargo. `GAMECRAFT_CLI=/path/to/gamecraft-cli`
# runs a binary that is built already.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/lanterns
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
tmp="$here/.tmp-project"
rm -rf "$tmp" "$here/worlds"
mkdir -p "$tmp"
"${gc[@]}" run --new '{"name": "Lanterns", "seed": 11}' --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$tmp/build.log"
# `run` may not write a project, so it is made over the control protocol of the world already
# open, which may.
echo "{\"id\": 1, \"method\": \"engine.execute\", \"params\": {\"command\": \"project.new\", \"params\": {\"path\": \"$tmp/lanterns\", \"id\": \"lanterns\", \"name\": \"Lanterns\", \"world\": \"island\"}}}" \
  | "${gc[@]}" serve --file "$here/world.gamecraft" --automation-write-root . > "$tmp/new.log"
grep -q '"ok":false' "$tmp/new.log" && { cat "$tmp/new.log"; exit 1; }
[ -d "$tmp/lanterns/worlds/island" ] || { cat "$tmp/new.log"; echo "project.new made no worlds/island" >&2; exit 1; }
rm -rf "$here/worlds"
cp -r "$tmp/lanterns/worlds" "$here/worlds"
rm -rf "$tmp"
ls "$here/worlds/island" "$here/worlds/island/layers"
