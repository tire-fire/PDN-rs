#!/usr/bin/env bash
set -euo pipefail
base=${1:?pass the base revision}
python3 scripts/bench-commands.py
python3 scripts/check_style.py --strict --base "$base"
