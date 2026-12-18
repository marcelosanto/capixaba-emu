#!/bin/sh
# Empacota os zips da release (usado pelo GitHub Actions e localmente).
# Uso: sh scripts/empacotar-release.sh <versao> <bin-r36s|-> <bin-pc|-> [saida] [bin-windows|-] [SDL2.dll]
# Gera os zips R36S, PC Linux e/ou Windows (portátil, SDL2.dll junto)
# com SHA-256 impresso no fim.
# Não exige cheats/ nem docs/ commitados: se o banco de cheats não
# estiver gerado, tenta gerar (scripts/gerar-banco-cheats.sh; no
# Actions isso já roda como passo próprio e falha alto se der erro).
# Sem rede, empacota com o que houver e avisa. docs/ entra só se existir.
# CAPIXABA_SEM_BANCO=1 pula a geração (teste/simulação).
set -eu
cd "$(dirname "$0")/.."
version=${1:?versao, ex.: 0.18.4}
bin_r36s=${2:--}
bin_pc=${3:--}
out=${4:-dist}
bin_windows=${5:--}
sdl2_dll=${6:-}
mkdir -p "$out"
out=$(cd "$out" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ ! -s cheats/indice.txt ] && [ "${CAPIXABA_SEM_BANCO:-}" != "1" ]; then
    echo "Banco de cheats não gerado; tentando gerar..."
    sh scripts/gerar-banco-cheats.sh || \
        echo "Aviso: não consegui gerar o banco de cheats; empacotando sem ele." >&2
fi

zip_dir() {
    # zip_dir <pasta> <arquivo.zip> (a partir de $tmp)
    if command -v zip >/dev/null 2>&1; then
        (cd "$tmp" && zip -qr "$2" "$1")
    else
        python3 - "$tmp" "$1" "$2" <<'PYEOF'
import os, sys, zipfile
base, folder, out = sys.argv[1:4]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for root, _dirs, files in os.walk(os.path.join(base, folder)):
        for name in files:
            full = os.path.join(root, name)
            z.write(full, os.path.relpath(full, base))
PYEOF
    fi
}

copiar_cheats() {
    if [ -d cheats ]; then
        cp -r cheats "$1/"
    else
        echo "Aviso: pasta cheats/ ausente; pacote sem banco de cheats." >&2
        mkdir -p "$1/cheats"
        : > "$1/cheats/indice.txt"
    fi
}

if [ "$bin_r36s" != "-" ]; then
    dir="$tmp/capixaba-emu-r36s"
    mkdir -p "$dir"
    cp "$bin_r36s" "$dir/capixaba-emu"
    # Release pública limpa: só execução normal, sem treino/log.
    cp scripts/instalar-archr.sh "$dir/"
    cp LEIA-ME.md LICENSE novidades.md "$dir/"
    copiar_cheats "$dir"
    chmod 755 "$dir/capixaba-emu" "$dir/instalar-archr.sh"
    zip_dir capixaba-emu-r36s "$out/capixaba-emu-r36s-v$version.zip"
fi

if [ "$bin_pc" != "-" ]; then
    dir="$tmp/capixaba-emu-pc"
    mkdir -p "$dir"
    cp "$bin_pc" "$dir/capixaba-emu"
    cp README.md LICENSE novidades.md "$dir/"
    copiar_cheats "$dir"
    if [ -d docs ]; then
        cp -r docs "$dir/"
    else
        echo "Aviso: pasta docs/ ausente; pacote PC sem screenshots." >&2
    fi
    chmod 755 "$dir/capixaba-emu"
    zip_dir capixaba-emu-pc "$out/capixaba-emu-pc-linux-v$version.zip"
fi

if [ "$bin_windows" != "-" ]; then
    dir="$tmp/capixaba-emu-windows"
    mkdir -p "$dir"
    cp "$bin_windows" "$dir/capixaba-emu.exe"
    [ -n "$sdl2_dll" ] && [ -f "$sdl2_dll" ] || {
        echo "SDL2.dll não informada/achada: $sdl2_dll" >&2; exit 1; }
    cp "$sdl2_dll" "$dir/SDL2.dll"
    cp README.md LICENSE novidades.md "$dir/"
    copiar_cheats "$dir"
    if [ -d docs ]; then
        cp -r docs "$dir/"
    fi
    zip_dir capixaba-emu-windows "$out/capixaba-emu-windows-v$version.zip"
fi

cd "$out" && sha256sum capixaba-emu-*-v"$version".zip
