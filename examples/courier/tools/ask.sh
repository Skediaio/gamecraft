#!/usr/bin/env bash
# Runs the requests of examples/courier/.scratch/ask.jsonl over the control protocol against
# the built world and keeps the replies in .scratch/ask.log (a development probe).
set -euo pipefail
cd "$(dirname "$0")/../../.."
gc=target/release/gamecraft-cli
"${gc}" serve --file examples/courier/world.gamecraft < examples/courier/.scratch/ask.jsonl > examples/courier/.scratch/ask.log
