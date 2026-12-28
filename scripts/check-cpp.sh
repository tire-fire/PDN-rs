#!/usr/bin/env bash
set -euo pipefail
base=${1:?pass the base revision}
# The original C++ simulator arrived as one historical import, with its own
# pre-existing style debt. Check edits to it, including subsequent PR #1 edits.
import=f335202cd4d17a0e5ea52b8bc96f21d40bb0739e
if ! git cat-file -e "$base:bench/field3" 2>/dev/null && git merge-base --is-ancestor "$import" HEAD; then
  echo "Using imported C++ snapshot $import as the initial style baseline"
  base=$import
fi
python3 scripts/bench-commands.py
python3 scripts/check_style.py --strict --base "$base"
