#!/usr/bin/env bash
# Cross-build for Windows from WSL using the host's VS Build Tools + Windows SDK libraries.
# Usage: ./build.sh [cargo args...]   e.g. ./build.sh build --release
#        ARCH=x86 ./build.sh build --release
set -euo pipefail
cd "$(dirname "$0")"
pf="/mnt/c/Program Files (x86)"
msvc=$(ls -d "$pf/Microsoft Visual Studio/2022/"*/VC/Tools/MSVC/* | sort -V | tail -1)
sdk=$(ls -d "$pf/Windows Kits/10/Lib/"* | sort -V | tail -1)
case "${ARCH:-x64}" in
  x64) triple=x86_64-pc-windows-msvc; d=x64 ;;
  x86) triple=i686-pc-windows-msvc; d=x86 ;;
  *) echo "ARCH must be x64 or x86" >&2; exit 2 ;;
esac
export LIB="$msvc/lib/$d;$sdk/um/$d;$sdk/ucrt/$d"
var="CARGO_TARGET_$(echo "$triple" | tr 'a-z-' 'A-Z_')"
export "${var}_LINKER=$(find "$(rustc --print sysroot)" -name rust-lld | head -1)"
export "${var}_RUSTFLAGS=-Clinker-flavor=lld-link -Ctarget-feature=+crt-static"
cmd=$1; shift
exec cargo "$cmd" --target "$triple" "$@"
