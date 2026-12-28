#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
unset KEEP_STALE RAW_HOST CLI_TIMING TRACE RESUME BASE
bash check-layers.sh
python3 -m unittest test_results
(cd cli-src; python3 fuzz/generate.py; mkdir -p target/original; bash build-native-cli.sh reference/pdn reference/deps target/original)
for s in power server ota;do bash field3/$s/run.sh;done
(cd field3/network
 bash build4.sh
 build/stress layout | cmp - <(tail -c56 ../../cli-src/layout.expected)
 python3 campaign.py
 BASE=1 python3 campaign.py
 python3 partitions.py)
python3 results.py
