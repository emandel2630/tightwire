#!/usr/bin/env bash
# Head-to-head on this PC. Usage: ./bench.sh <repeats> <spec>...   spec = us:64 | a4a:64 | rtk:0
set -euo pipefail
cd "$(dirname "$0")"; r=target/x86_64-pc-windows-msvc/release
export WSLENV=TIGHTWIRE_DEBUG:TIGHTWIRE_MODE:SPIN:STEREO_MIX:MIC
reps=$1; shift; s=()
for x in "$@"; do case $x in
  us:*)  s+=("$(wslpath -w $r/tightwire.dll)|5b0f7a52-3c1e-4d0b-9e6f-2a7c41d8e913|${x#*:}") ;;
  a4a:*) s+=("C:\\Program Files (x86)\\ASIO4ALL v2\\asio4all64.dll|232685C6-6548-49D8-846D-4141A3EF7560|${x#*:}") ;;
  rtk:*) s+=("C:\\windows\\system32\\rthdasio64.dll|A80362FF-CE76-4DD9-874A-704C57BF0D6A|${x#*:}") ;;
esac; done
exec "$r/bench.exe" "${LEVEL:--40}" "${SECS:-1.1}" "$reps" "${s[@]}"
