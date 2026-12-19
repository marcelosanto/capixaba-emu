#!/bin/bash
# Adaptador para Zig 0.13 e o alvo Cortex-A35 do script build-r36s.
set -eu
args=()
while (( $# )); do
    case "$1" in
        -Wl,--fix-cortex-a53-843419|-Wl,-O1|-Wl,--strip-debug) ;;
        -u) shift; args+=("-Wl,-u,$1") ;;
        *) args+=("$1") ;;
    esac
    shift
done
exec "${ZIG:-zig}" cc -target aarch64-linux-gnu.2.30 "${args[@]}"
