#!/bin/sh
# Empacota o zip R36S da release (usado pelo GitHub Actions e localmente).
# Uso: sh scripts/empacotar-release.sh <versao> <bin-r36s> [saida]
# Gera o zip R36S com SHA-256 impresso no fim.
# Android/desktop são empacotados no repo retronox.
# Não exige cheats/ nem docs/ commitados: se o banco de cheats não
# estiver gerado, tenta gerar (scripts/gerar-banco-cheats.sh; no
# Actions isso já roda como passo próprio e falha alto se der erro).
# Sem rede, empacota com o que houver e avisa. docs/ entra só se existir.
# CAPIXABA_SEM_BANCO=1 pula a geração (teste/simulação).
set -eu
cd "$(dirname "$0")/.."
version=${1:?versao, ex.: 0.18.4}
bin_r36s=${2:?binario r36s}
out=${3:-dist}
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
    rm -f "$2" # Evita manter entradas obsoletas ao recriar o ZIP.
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

dir="$tmp/capixaba-emu-r36s"
mkdir -p "$dir"
cp "$bin_r36s" "$dir/capixaba-emu"
# Release pública limpa: só execução normal, sem treino/log.
cp scripts/instalar-archr.sh "$dir/"
cp LEIA-ME.md LICENSE novidades.md "$dir/"
copiar_cheats "$dir"
chmod 755 "$dir/capixaba-emu" "$dir/instalar-archr.sh"
zip_dir capixaba-emu-r36s "$out/capixaba-emu-r36s-v$version.zip"

cd "$out" && sha256sum capixaba-emu-*-v"$version".zip
