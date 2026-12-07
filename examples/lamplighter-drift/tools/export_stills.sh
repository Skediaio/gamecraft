#!/usr/bin/env bash
# Exports the game for Linux (an AppImage in dist/lamplighter-drift) and renders its stills
# from that bundle with tools/shots.sh into dist/lamplighter-drift/shots. Run on a build
# server: the export builds the release binaries.
#
#   bash examples/lamplighter-drift/tools/export_stills.sh [OUT_DIR]
set -euo pipefail
cd "$(dirname "$0")/../../.."
dist="dist/lamplighter-drift"
rm -rf "$dist"
cargo xtask export --project examples/lamplighter-drift/project --world drift --target linux \
  --out "$dist"
appimage="$(ls "$dist"/*.AppImage)"
GAMECRAFT_APPIMAGE="$appimage" bash examples/lamplighter-drift/tools/shots.sh "${1:-$dist/shots}"
