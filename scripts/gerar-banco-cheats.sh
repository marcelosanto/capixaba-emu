#!/bin/sh
# Gera o banco de cheats (cheats/) a partir do libretro-database.
# Usado pelo GitHub Actions antes de empacotar a release e localmente
# pra regenerar/atualizar. O banco gerado NÃO precisa estar commitado:
# só cheats/README.md, indice.txt e LICENCA.txt são versionados; as
# pastas cheats/gb|gba|gbc estão no .gitignore.
# Uso: sh scripts/gerar-banco-cheats.sh
# Se já houver um clone em ./libretro-database (ou $LIBRETRO_DATABASE),
# ele é reaproveitado; senão clona raso e esparso num temporário.
set -eu
cd "$(dirname "$0")/.."

db=${LIBRETRO_DATABASE:-libretro-database}
tmp=""
if [ ! -d "$db/cht" ]; then
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    db="$tmp/libretro-database"
    echo "Clonando libretro-database (raso/esparso)..."
    if ! git clone --depth 1 --filter=blob:none --sparse \
            https://github.com/libretro/libretro-database "$db" 2>/dev/null; then
        git clone --depth 1 https://github.com/libretro/libretro-database "$db"
    else
        (cd "$db" && git sparse-checkout set \
            "cht/Nintendo - Game Boy Advance" \
            "cht/Nintendo - Game Boy" \
            "cht/Nintendo - Game Boy Color" \
            "metadat/no-intro")
    fi
fi

mkdir -p cheats
python3 scripts/converter-cheats.py \
    "$db/cht/Nintendo - Game Boy Advance" \
    "$db/cht/Nintendo - Game Boy" \
    "$db/cht/Nintendo - Game Boy Color" \
    --dat "$db/metadat/no-intro/Nintendo - Game Boy Advance.dat" \
    --dat "$db/metadat/no-intro/Nintendo - Game Boy.dat" \
    --dat "$db/metadat/no-intro/Nintendo - Game Boy Color.dat" \
    --saida cheats

test -s cheats/indice.txt || {
    echo "Banco de cheats vazio após a conversão" >&2; exit 1; }
echo "Banco de cheats gerado em cheats/ ($(wc -l < cheats/indice.txt) chaves no índice)."
