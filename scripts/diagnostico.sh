#!/bin/sh
# Executar na raiz do projeto ou passar o binário como primeiro argumento.
set -eu
emu=${1:-target/release/capixaba-emu}
test -x "$emu" || { echo "Binário ausente: $emu" >&2; exit 1; }
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
uname -smr
for ext in gb gbc gba; do
    rom="$dir/loop.$ext"
    dd if=/dev/zero of="$rom" bs=32768 count=1 2>/dev/null
    case "$ext" in
        gba) printf '\376\377\377\352' | dd of="$rom" conv=notrunc 2>/dev/null ;;
        gb|gbc)
            printf '\030\376' | dd of="$rom" bs=1 seek=256 conv=notrunc 2>/dev/null
            if [ "$ext" = gbc ]; then
                printf '\200' | dd of="$rom" bs=1 seek=323 conv=notrunc 2>/dev/null
            fi ;;
    esac
    echo "== $ext =="
    for run in 1 2 3; do "$emu" bench "$rom" 600; done
    if [ "${SDL_TEST:-0}" = 1 ]; then
        "$emu" play "$rom" --frames 120 --perf-log "$rom.csv"
        cat "$rom.csv"
    fi
done
