#!/usr/bin/env bash
# Renders the stills of Mirror Garden from its exported AppImage (docs/releasing.md, *What every
# export is*): the image is extracted beside itself and its `AppRun cli` plays the game over the
# project the bundle's marker names and draws the pictures through tools/shots.sh; so the
# pictures prove that the exported game opens its own world. Needs a GPU (or a software
# adapter). From anywhere, on a machine that may run it:
#
#   bash examples/mirror-garden/tools/from-bundle.sh PATH/mirror-garden-VERSION-x86_64.AppImage [OUT_DIR]
#
# (default OUT_DIR: a folder `shots` beside the image).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
image="$(readlink -f "$1")"
out="${2:-$(dirname "$image")/shots}"
cd "$(dirname "$image")"
if [ ! -x squashfs-root/AppRun ]; then "$image" --appimage-extract > /dev/null; fi
cd "$here/../../.."
GAMECRAFT_CLI="$(dirname "$image")/squashfs-root/AppRun" bash examples/mirror-garden/tools/shots.sh "$out"
