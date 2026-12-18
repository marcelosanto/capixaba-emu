#!/bin/sh
# Empacota os zips da release (usado pelo GitHub Actions e localmente).
# Uso: sh scripts/empacotar-release.sh <versao> <bin-r36s|-> <bin-pc|-> [saida]
# Gera capixaba-emu-r36s-v<versao>.zip e/ou capixaba-emu-pc-linux-v<versao>.zip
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
mkdir -p "$out"
out=$(cd "$out" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ ! -s cheats/indice.txt ] && [ "${CAPIXABA_SEM_BANCO:-}" != "1" ]; then
    echo "Banco de cheats não gerado; tentando gerar..."
    sh scripts/gerar-banco-cheats.sh || \
        echo "Aviso: não consegui gerar o banco de cheats; empacotando sem ele." >&2
fi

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
    cp scripts/instalar-archr.sh scripts/treinar-archr.py "$dir/"
    cp LEIA-ME.md LICENSE novidades.md "$dir/"
    copiar_cheats "$dir"
    chmod 755 "$dir/capixaba-emu" "$dir/instalar-archr.sh"
    (cd "$tmp" && zip -qr "$out/capixaba-emu-r36s-v$version.zip" capixaba-emu-r36s)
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
    (cd "$tmp" && zip -qr "$out/capixaba-emu-pc-linux-v$version.zip" capixaba-emu-pc)
fi

cd "$out" && sha256sum capixaba-emu-*-v"$version".zip
