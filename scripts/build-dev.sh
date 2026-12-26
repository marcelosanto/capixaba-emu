#!/bin/sh
# Pacote de DESENVOLVIMENTO (gerado no PC, não vai pra release):
# No PC, apenas ferramentas de diagnóstico sem janela. No R36S —
#   capixaba-emu  normal, idêntico ao da release pública
#   treino        instrumentado (PGO), gera .profraw
#   log           normal + dev-tools, gera .csv de desempenho
# PGO e LOG são separados porque a instrumentação do treino
# interferiria nas medições. O instalador detecta treino/log e só
# então registra as opções PGO/LOG no EmulationStation.
#
# Uso: sh scripts/build-dev.sh r36s|pc [saida]
# PERFIS=/pasta/com/profraw sh scripts/build-dev.sh r36s
set -eu
cd "$(dirname "$0")/.."
alvo=${1:-}
case "$alvo" in
    r36s) if [ -n "${ZIG:-}" ]; then
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$PWD/scripts/zig-r36s.sh"
    fi ;;
    pc) ;;
    *) echo "Uso: sh scripts/build-dev.sh r36s|pc [saida]" >&2; exit 2 ;;
esac
unset LOG_DEV
versao=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr -d '-')
modo=normal
sufixo=
if [ -n "${PERFIS:-}" ]; then
    modo=otimizado
    sufixo=-pgo
    test -d "$PERFIS" || { echo "Pasta de perfis ausente: $PERFIS" >&2; exit 1; }
fi
saida=${2:-"target/dev/capixaba-emu-dev-$alvo-v$versao$sufixo"}
dir="target/pgo/$alvo"
sh scripts/pgo.sh "$alvo" treino
LOG_DEV=1 sh scripts/pgo.sh "$alvo" normal
sh scripts/pgo.sh "$alvo" "$modo" "${PERFIS:-}"
if [ "$modo" = otimizado ]; then
    LOG_DEV=1 sh scripts/pgo.sh "$alvo" otimizado "$PERFIS"
fi
mkdir -p "$saida"
cp "$dir/$modo" "$saida/capixaba-emu"
cp "$dir/treino" "$saida/treino"
cp "$dir/log-$modo" "$saida/log"
for bin in capixaba-emu treino log; do
    test -s "$saida/$bin" || { echo "Binário ausente: $bin" >&2; exit 1; }
done
if [ "$modo" = otimizado ]; then
    cp "$dir/log-normal" "$saida/log-base"
    cp scripts/medir-ab.py "$saida/"
fi
if [ "$alvo" = pc ]; then
    for bin in capixaba-emu treino log; do
        actual=$(LLVM_PROFILE_FILE=/dev/null "$saida/$bin" --version)
        test "$actual" = "capixaba-emu $versao" || { echo "Versão incorreta em $bin: $actual" >&2; exit 1; }
    done
    cat > "$saida/LEIA-ME-DEV.md" <<EOF
# Diagnóstico do core $versao no PC

Neste pacote, os binários são ferramentas sem janela. Para jogar no PC, use o RetroNox desktop (repo retronox).
Use log para bench-state e treino para gerar o perfil com o mesmo conjunto de ROMs de teste.
EOF
    chmod +x "$saida/capixaba-emu" "$saida/treino" "$saida/log"
    echo "$saida"
    exit 0
fi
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

Modo do emulador e do LOG: $modo. Para otimizar, no PC use
\`PERFIS=/pasta/dos/profraw sh scripts/build-dev.sh $alvo\` com o mesmo código.
O pacote -pgo inclui log-base. Na pasta extraída, antes da instalação:
\`chmod +x log log-base\`
\`python3 medir-ab.py dev --rom "jogo.gba" --estado "jogo.state1"\`
São três rodadas alternadas de 3600 quadros e uma com contadores.
O teste compara hashes de imagem, áudio e estado. Use cópias da mesma cena.
EOF
chmod +x "$saida/capixaba-emu" "$saida/treino" "$saida/log"
echo "$saida"
ls -la "$saida"
