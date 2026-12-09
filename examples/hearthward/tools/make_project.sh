#!/usr/bin/env bash
# Writes the world from build.json: `world.gamecraft`, what `run --new` builds from it, and
# the project's world files (`project/worlds/commons`: world.json and one layer) that
# `project.new` makes of it. The rest of the pack (pack.json, hud/, menus/, lang/) is written
# by hand and is untouched here.
#
#   bash examples/hearthward/tools/make_project.sh
#
# Run it on a build server: it builds with cargo. `GAMECRAFT_CLI=/path/to/gamecraft-cli`
# runs a binary that is built already.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/hearthward
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
tmp="$here/.tmp-project"
rm -rf "$tmp"
mkdir -p "$tmp"
"${gc[@]}" run --new '{"name": "Hearthward", "seed": 11}' --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$tmp/build.log"
# `run` may not write, so the project is made over the control protocol, which may.
{
  echo "{\"id\": 1, \"method\": \"engine.execute\", \"params\": {\"command\": \"file.open\", \"params\": {\"path\": \"$PWD/$here/world.gamecraft\"}}}"
  echo "{\"id\": 2, \"method\": \"engine.execute\", \"params\": {\"command\": \"project.new\", \"params\": {\"path\": \"$tmp/hearthward\", \"id\": \"hearthward\", \"name\": \"Hearthward\", \"world\": \"commons\"}}}"
} | "${gc[@]}" serve --file "$here/world.gamecraft" --automation-write-root . > "$tmp/new.log"
grep -q '"ok":true' "$tmp/new.log" || { cat "$tmp/new.log"; exit 1; }
rm -rf "$here/project/worlds"
cp -r "$tmp/hearthward/worlds" "$here/project/worlds"
rm -rf "$tmp"
ls "$here/project/worlds/commons" "$here/project/worlds/commons/layers"
