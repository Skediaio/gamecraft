#!/usr/bin/env bash
# On a build server: rebuilds the world and the project's world files from build.json, then
# probes the machines and writes the playthrough (tools/probe.py, tools/make_playthrough.py).
set -euo pipefail
cd "$(dirname "$0")/../../.."
# The slot's binary may be another worktree's: build this checkout's first.
cargo build -q -p gamecraft-cli
bash examples/spoilbank/tools/make_project.sh
python3 examples/spoilbank/tools/probe.py
python3 examples/spoilbank/tools/make_playthrough.py
