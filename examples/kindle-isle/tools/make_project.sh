#!/usr/bin/env bash
# Writes the world from build.json: `world.gamecraft`, what `run --new` builds from it, and
# the project's world files that `project.new` makes of it: `worlds/island` (world.json and
# one layer) and `prefabs/` (a file a prefab: the lantern). The rest of the pack (pack.json
# with its sounds and HUD, hud/, menus/, lang/, assets/) is written by hand and by
# tools/make_sounds.py, and is untouched here.
#
#   bash examples/kindle-isle/tools/make_project.sh
#
# Run it on a build server: it builds with cargo. `GAMECRAFT_CLI=/path/to/gamecraft-cli`
# runs a binary that is built already.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/kindle-isle
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
tmp="$here/.tmp-project"
rm -rf "$tmp" "$here/worlds"
mkdir -p "$tmp"
"${gc[@]}" run --new '{"name": "Kindle Isle", "seed": 11}' --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$tmp/build.log"
# `run` may not write a project, so it is made over the control protocol of the world already
# open, which may.
echo "{\"id\": 1, \"method\": \"engine.execute\", \"params\": {\"command\": \"project.new\", \"params\": {\"path\": \"$tmp/kindle-isle\", \"id\": \"kindle-isle\", \"name\": \"Kindle Isle\", \"world\": \"island\"}}}" \
  | "${gc[@]}" serve --file "$here/world.gamecraft" --automation-write-root . > "$tmp/new.log"
grep -q '"ok":false' "$tmp/new.log" && { cat "$tmp/new.log"; exit 1; }
[ -d "$tmp/kindle-isle/worlds/island" ] || { cat "$tmp/new.log"; echo "project.new made no worlds/island" >&2; exit 1; }
# The prefabs the script made are files of the project, beside `worlds`: without them the
# project's world has no lantern for the judge to spawn.
[ -f "$tmp/kindle-isle/prefabs/lantern.json" ] || { ls -R "$tmp/kindle-isle"; echo "project.new made no prefabs/lantern.json" >&2; exit 1; }
rm -rf "$here/worlds" "$here/prefabs"
cp -r "$tmp/kindle-isle/worlds" "$here/worlds"
cp -r "$tmp/kindle-isle/prefabs" "$here/prefabs"
rm -rf "$tmp"
ls "$here/worlds/island" "$here/worlds/island/layers" "$here/prefabs"
