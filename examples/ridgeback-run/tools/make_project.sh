#!/usr/bin/env bash
# Builds the pack's world from build.json and writes the project's world files and the
# example's fixed scripts from it. Run from anywhere, on a build server (it builds with cargo):
#
#   bash examples/ridgeback-run/tools/make_project.sh
#
# `world.gamecraft` is what `run --new` builds from `build.json` (tools/generate.py writes
# that, with the slopes tools/slopes.py measures in a first build); `project new` then writes `project/worlds/course` (world.json and its layers) from
# it, and tools/plays.py the scripts that need the world's ground. The rest of the project
# (pack.json, controls.json, hud/, menus/, lang/) is written by tools/generate.py, the car's
# model by tools/make_car.py; neither is touched here.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# `GAMECRAFT_CLI=/path/to/gamecraft-cli` runs a binary that is built already.
here=examples/ridgeback-run
tmp="$here/.tmp-project"
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
rm -rf "$tmp" "$here/.slopes.before"
run() {
  "${gc[@]}" run --new '{"name": "Ridgeback Run", "seed": 12}' --script "$here/build.json" \
    --out "$here/world.gamecraft" > "$here/.build.log"
}
run
# The reset rule stands the car level with the road: tools/slopes.py measures the road under
# its wheels in the world just built; when a measurement is new, tools/generate.py writes it
# into build.json and the world is built again (with it).
[ -f "$here/slopes.json" ] && cp "$here/slopes.json" "$here/.slopes.before"
python3 "$here/tools/slopes.py" > "$here/.slopes.log"
if ! cmp -s "$here/slopes.json" "$here/.slopes.before"; then
  python3 "$here/tools/generate.py" > /dev/null
  run
fi
rm -f "$here/.slopes.before"
rm -rf "$here/project/worlds" "$here/project/prefabs" "$tmp"
"${gc[@]}" project new "$tmp" --id ridgeback-run --name "Ridgeback Run" --world course \
  --from "$here/world.gamecraft" > /dev/null
mkdir -p "$here/project"
cp -r "$tmp/worlds" "$here/project/"
if [ -d "$tmp/prefabs" ]; then cp -r "$tmp/prefabs" "$here/project/"; fi
rm -rf "$tmp"
python3 "$here/tools/plays.py"
ls "$here/project/worlds/course" "$here/project/worlds/course/layers" 2>/dev/null || true
