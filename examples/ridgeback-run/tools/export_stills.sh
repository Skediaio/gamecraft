#!/usr/bin/env bash
# Exports the game for Linux (an AppImage in dist/ridgeback-run) and renders its stills from
# that bundle with tools/shots.sh into dist/ridgeback-run/shots. Run on a build server: the
# export builds the release binaries.
#
#   bash examples/ridgeback-run/tools/export_stills.sh [OUT_DIR]
set -euo pipefail
cd "$(dirname "$0")/../../.."
dist="dist/ridgeback-run"
rm -rf "$dist"
cargo xtask export --project examples/ridgeback-run/project --world course --target linux \
  --out "$dist"
appimage="$(ls "$dist"/*.AppImage)"
GAMECRAFT_APPIMAGE="$appimage" bash examples/ridgeback-run/tools/shots.sh "${1:-$dist/shots}"
