#!/usr/bin/env bash
# Exports Courier as a Linux AppImage and proves the bundle plays: the AppImage's own command
# line (`AppRun cli`) opens the game it carries, plays the playthrough and draws the three
# pictures over the control protocol, from the files in the bundle only. Run from the root of
# the repository, on a build machine with a GPU and the release binaries built (the export
# builds them unless `--no-build`; pass extra options in `EXPORT_OPTS`):
#
#   bash examples/courier/tools/export-proof.sh [OUT_DIR]   (default: examples/courier/.scratch/export)
#
# Leaves `courier-<version>-x86_64.AppImage`, `squashfs-root/` (the AppImage extracted: it
# needs no FUSE), `proof/shots.log` and the pictures `proof/*.png` in OUT_DIR. A picture is
# drawn with `view.render` exactly as tools/shots.sh draws it, so the two logs agree on every
# hash and every draw when the bundle is the committed game.
set -euo pipefail
cd "$(dirname "$0")/../../.."
out="${1:-examples/courier/.scratch/export}"
rm -rf "$out"
cargo xtask export --project examples/courier/project --world town --target linux --out "$out" \
  ${EXPORT_OPTS:-}
cd "$out"
appimage="$(ls ./*.AppImage)"
"$appimage" --appimage-extract > /dev/null
mkdir -p proof
# The bundle's own command line, on the game it carries (`game`, the folder the marker names).
sed "s#\"shots/#\"$PWD/proof/#g" ../../tools/shots.jsonl \
  | ./squashfs-root/AppRun cli serve --file "$PWD/squashfs-root/game" --automation-write-root . \
    > proof/shots.log
python3 - proof/shots.log <<'PY'
import json, pathlib, sys

log = pathlib.Path(sys.argv[1])
pictures = 0
bad = 0
for line in log.read_text().splitlines():
    if not line.startswith("{"):
        if line.strip():
            print(line)
        continue
    reply = json.loads(line)
    if not reply.get("ok"):
        bad += 1
        print(f"id {reply['id']}: {reply.get('error')}")
        continue
    result = reply["result"]
    if "path" in result and "width" in result:
        pictures += 1
        print(
            f"id {reply['id']}: {pathlib.Path(result['path']).name} {result['width']}x{result['height']}, "
            f"{result['renderer']}, draws {result['stats']['draws']}, ui {result.get('ui')}, "
            f"hud {result.get('hud')}, problems {result['problems']}"
        )
    elif "tick" in result and result["tick"] in (0, 16640, 17400):
        print(f"id {reply['id']}: tick {result['tick']}, hash {result.get('hash', '-')}")
assert pictures == 3, f"{pictures} pictures"
assert bad == 0, f"{bad} refused requests"
PY
echo "won: $(grep -c '"status":"done"' proof/shots.log) done statuses in the log"
