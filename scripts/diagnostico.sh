#!/bin/sh
# A CLI deve ser compilada com dev-tools. Cada sessão usa uma ROM sintética.
set -eu
emu=${1:-target/release/capixaba-emu}
test -x "$emu" || { echo "Binário ausente: $emu" >&2; exit 1; }
case "$emu" in /*) ;; *) emu="$PWD/$emu" ;; esac
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"
export HOME="$dir" XDG_CONFIG_HOME="$dir/config" XDG_DATA_HOME="$dir/data"
uname -smr
"$emu" --version
for scene in gb gb-janela gbc gbc-janela gbc-2x gbc-2x-janela gba; do
    ext=${scene%%-*}
    rom="$dir/$scene.$ext"
    dd if=/dev/zero of="$rom" bs=32768 count=1 2>/dev/null
    case "$ext" in
        gba) printf '\376\377\377\352' | dd of="$rom" conv=notrunc 2>/dev/null ;;
        gb|gbc)
            if [ "$ext" = gbc ]; then
                printf '\200' | dd of="$rom" bs=1 seek=323 conv=notrunc 2>/dev/null
            fi
            # KEY1=1, STOP. LCDC=0xb1, WX=7, WY=0 nas cenas com janela.
            {
                case "$scene" in *2x*) printf '\076\001\340\115\020\000';; esac
                case "$scene" in *janela*) printf '\076\007\340\113\076\261\340\100';; esac
                printf '\030\376'
            } | dd of="$rom" bs=1 seek=256 conv=notrunc 2>/dev/null
            ;;
    esac
    echo "== $scene =="
    reference=
    for run in 1 2 3; do
        result=$("$emu" bench-state "$rom" - 600 leve 0)
        row=$(printf '%s\n' "$result" | tail -1)
        hash=$(printf '%s\n' "$row" | cut -d, -f6)
        system=$(printf '%s\n' "$row" | cut -d, -f19)
        test "$system" = "${scene%-janela}" || { echo "Modo inesperado: $system" >&2; exit 1; }
        test -n "$hash" && test "${reference:-$hash}" = "$hash" || exit 1
        reference=$hash
        printf '%s\n' "$result"
    done
    if [ "${SDL_TEST:-0}" = 1 ]; then
        "$emu" play "$rom" --frames 120 --perf-log "$rom.csv"
        cat "$rom.csv"
    fi
done
