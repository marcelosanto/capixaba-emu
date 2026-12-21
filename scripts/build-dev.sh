#!/bin/sh
# Pacote de DESENVOLVIMENTO (gerado no PC, não vai pra release):
# três binários separados da mesma versão —
#   capixaba-emu  normal, idêntico ao da release pública
#   treino        instrumentado (PGO), gera .profraw
#   log           normal + dev-tools, gera .csv de desempenho
# PGO e LOG são separados porque a instrumentação do treino
# interferiria nas medições. O instalador detecta treino/log e só
# então registra as opções PGO/LOG no EmulationStation.
#
# Uso: sh scripts/build-dev.sh r36s|pc [saida]
# Futuro binário otimizado por PGO pra distribuir: colete os
# .profraw com o treino, rode `sh scripts/pgo.sh r36s otimizado
# <perfis>` e empacote ESSE binário como capixaba-emu da release
# (scripts/empacotar-release.sh aceita qualquer binário) — sem
# treino/log/ferramentas no pacote público.
set -eu
cd "$(dirname "$0")/.."
alvo=${1:-}
case "$alvo" in
    r36s) target=aarch64-unknown-linux-gnu; profile=r36s ;;
    pc) target=$(rustc -vV | sed -n 's/^host: //p'); profile=release ;;
    *) echo "Uso: sh scripts/build-dev.sh r36s|pc [saida]" >&2; exit 2 ;;
esac
versao=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr -d '-')
saida=${2:-"target/dev/capixaba-emu-dev-$alvo-v$versao"}
mkdir -p "$saida"

# Normal e treino pelo fluxo PGO existente (builds isoladas).
sh scripts/pgo.sh "$alvo" normal >/dev/null
sh scripts/pgo.sh "$alvo" treino >/dev/null
cp "target/pgo/$alvo/normal" "$saida/capixaba-emu"
cp "target/pgo/$alvo/treino" "$saida/treino"

# LOG: mesma otimização do normal, sem instrumentação, com a
# feature dev-tools (--perf-log/diag). Build isolada pra não
# misturar com a pública.
export CARGO_TARGET_DIR="$PWD/target/dev/build-log-$alvo"
if [ "$alvo" = r36s ]; then
    sh scripts/build-r36s.sh --offline --features dev-tools
else
    cargo build --offline --locked --release --target "$target" --features dev-tools
fi
cp "$CARGO_TARGET_DIR/$target/$profile/capixaba-emu" "$saida/log"
unset CARGO_TARGET_DIR

cp scripts/instalar-archr.sh scripts/treinar-archr.py scripts/log-archr.py "$saida/"
cp README.md LEIA-ME.md LICENSE novidades.md "$saida/" 2>/dev/null || true
if [ -d cheats ]; then cp -r cheats "$saida/"; fi
cat > "$saida/LEIA-ME-DEV.md" <<EOF
# capixaba-emu $versao — pacote de desenvolvimento ($alvo)

Não é a release pública. Três binários separados, mesma versão:

- \`capixaba-emu\` — execução normal, igual à release pública
  (frameskip configurável no menu interno).
- \`treino\` — instrumentado pra PGO: gera \`.profraw\` em
  /storage/teste-emu/perfis-<versao>/, sessão isolada.
- \`log\` — sem instrumentação, com ferramentas de dev: gera
  \`.csv\` de desempenho em /storage/teste-emu/logs/.
  Separado do treino porque a instrumentação interferiria
  nas medições.

No R36S: copie a pasta, \`chmod +x capixaba-emu treino log\` e
\`sh instalar-archr.sh\`. O instalador detecta \`treino\`/\`log\` e
registra **capixaba_pgo-emu** e **capixaba_log-emu** além do
normal. Sem esses binários (release pública), só o normal.

Otimizado por PGO pra distribuir depois: colete os .profraw,
no PC rode \`sh scripts/pgo.sh $alvo otimizado <perfis>\` e
empacote o binário otimizado como o \`capixaba-emu\` da release
pública, sem ferramentas.
EOF
chmod +x "$saida/capixaba-emu" "$saida/treino" "$saida/log"
echo "$saida"
ls -la "$saida"
