#!/bin/sh
# Registra o capixaba-emu como emulador EXTRA (gb/gbc/gba) no
# EmulationStation do Arch-R, sem remover nem trocar o RetroArch.
#
# Idempotente e atualizável: rodar de novo com uma versão/pasta nova
# SUBSTITUI o registro antigo do capixaba-emu (não duplica e não deixa
# o EmulationStation apontando pra um binário velho). Também garante
# .zip/.7z na lista de extensões de gb/gbc/gba, senão ROM compactada
# nem aparece na lista de jogos.
#
# Release pública registra SÓ a execução normal (frameskip é
# configurável no menu interno; diagnóstico/treinamento não são
# expostos):
#   capixaba-emu                    -> normal
# Instalação de desenvolvimento (pacote gerado no PC) ganha opções
# separadas conforme os binários presentes ao lado:
#   capixaba_pgo-emu -> binário `treino` (instrumentado, gera .profraw)
#   capixaba_log-emu -> binário `log` (sem instrumentação, gera .csv)
# PGO e LOG são separados porque a instrumentação do treino
# interferiria nas medições do LOG.
# Sempre faz backup antes de alterar. Se o seu es_systems.cfg fica em
# outro lugar: CAPIXABA_ES_CFG=/caminho/es_systems.cfg sh instalar-archr.sh
set -eu

DIR="$(cd "$(dirname "$0")" && pwd)"
BIN="$DIR/capixaba-emu"
[ -x "$BIN" ] || { echo "binário não encontrado/executável: $BIN"; exit 1; }

PGO=""
if [ -f "$DIR/treino" ]; then
  [ -x "$DIR/treino" ] && [ -r "$DIR/treinar-archr.py" ] || {
    echo "Confira treinar-archr.py e execute chmod +x treino"; exit 1;
  }
  version=$("$BIN" --version)
  tmp=$(mktemp -d)
  trap 'rm -f "$tmp/validacao.profraw"; rmdir "$tmp"' EXIT
  training=$(LLVM_PROFILE_FILE="$tmp/validacao.profraw" "$DIR/treino" --version)
  [ -s "$tmp/validacao.profraw" ] || { echo "Treino não gerou perfil de validação."; exit 1; }
  [ "$version" = "$training" ] && [ -n "$version" ] || {
    echo "Versões diferentes: $version / $training"; exit 1;
  }
  echo "${version##* }" > "$DIR/versao-pgo.txt"
  PGO="$DIR/treinar-archr.py"
fi

LOG=""
if [ -f "$DIR/log" ]; then
  [ -x "$DIR/log" ] && [ -r "$DIR/log-archr.py" ] || {
    echo "Confira log-archr.py e execute chmod +x log"; exit 1;
  }
  version=$("$BIN" --version)
  log_version=$("$DIR/log" --version)
  [ "$version" = "$log_version" ] && [ -n "$version" ] || {
    echo "Versões diferentes: $version / $log_version"; exit 1;
  }
  LOG="$DIR/log-archr.py"
fi

CFG="${CAPIXABA_ES_CFG:-}"
if [ -z "$CFG" ]; then
  for cand in \
    /storage/.config/emulationstation/es_systems.cfg \
    /home/ark/.emulationstation/es_systems.cfg \
    /storage/.emulationstation/es_systems.cfg \
    /etc/emulationstation/es_systems.cfg
  do
    if [ -f "$cand" ]; then CFG="$cand"; break; fi
  done
fi

if [ -z "$CFG" ] || [ ! -f "$CFG" ]; then
  echo "Não achei o es_systems.cfg nos lugares conhecidos."
  echo "Procure com: find /storage /etc /home -name es_systems.cfg 2>/dev/null"
  echo "E rode de novo apontando pra ele:"
  echo "  CAPIXABA_ES_CFG=/caminho/es_systems.cfg sh instalar-archr.sh"
  echo "Nada foi alterado."
  exit 1
fi

echo "systems.cfg: $CFG"
echo "binário:     $BIN"

if ! command -v python3 >/dev/null 2>&1; then
  echo "python3 não encontrado; não editei o arquivo."
  exit 1
fi

if ! command -v 7z >/dev/null 2>&1; then
  echo "Aviso: sem 7z no PATH. Use ROMs descompactadas ou ZIP."
fi

PGO="$PGO" LOG="$LOG" BIN="$BIN" CFG="$CFG" python3 - <<'PY'
import os, re, shlex, shutil, sys, time, tempfile
from xml.sax.saxutils import escape

cfg, bin_ = os.environ["CFG"], os.environ["BIN"]
src = open(cfg, encoding="utf-8", errors="surrogateescape").read()
def emu_block(name, command):
    command = escape(command, {'"': "&quot;"})
    return (
        f'    <emulator name="{name}">\n'
        '      <cores>\n'
        f'        <core command="{command}">{name}</core>\n'
        '      </cores>\n'
        '    </emulator>\n'
    )

# O runemu.sh do Arch-R ignora command e executa start_${CORE%-*}.sh.
# IDs sem espaços, com prefixos distintos antes do último hífen.
bindir = os.environ.get("CAPIXABA_ARCHR_BIN_DIR", "/usr/bin")
marker = "# Gerado por capixaba-emu para Arch-R"
# CAPIXABA_PLATFORM=r36s esconde "Trocar de jogo" no menu:
# no aparelho quem escolhe o jogo é o EmulationStation.
normal = f"env CAPIXABA_PLATFORM=r36s SDL_VIDEODRIVER=kmsdrm {shlex.quote(bin_)} play %ROM% --fullscreen"
commands = {"capixaba-emu": normal}
pgo = os.environ["PGO"]
if pgo:
    commands["capixaba_pgo-emu"] = f"python3 {shlex.quote(pgo)} %ROM%"
log = os.environ.get("LOG", "")
if log:
    commands["capixaba_log-emu"] = f"python3 {shlex.quote(log)} %ROM%"
NEW_EMUS = "".join(emu_block(name, cmd) for name, cmd in commands.items())
OLD_EMU = re.compile(
    r'[ \t]*<emulator name="capixaba(?:_auto|_pgo|_log)?-emu(?: \((?:frameskip auto|Treinamento PGO)\))?">.*?</emulator>\n?',
    re.S,
)

def install_launchers():
    pending = {}
    for core, command in commands.items():
        path = os.path.join(bindir, "start_" + core.rsplit("-", 1)[0] + ".sh")
        if os.path.lexists(path):
            if os.path.islink(path) or not os.path.isfile(path):
                sys.exit(f"Inicializador externo preservado: {path}")
            with open(path, "rb") as f:
                if f.readline() != b"#!/bin/sh\n" or f.readline() != (marker + "\n").encode():
                    sys.exit(f"Inicializador desconhecido preservado: {path}")
        # O argumento 2 é a plataforma. O primeiro já contém o caminho inteiro.
        prefix, suffix = command.rsplit("%ROM%", 1)
        pending[path] = (f"#!/bin/sh\n{marker}\nset -eu\n"
                         'test -f "${1:-}" || { echo "ROM ausente: ${1:-}" >&2; exit 1; }\n'
                         f'exec {prefix}"$1"{suffix}\n')
    # Remove inicializadores nossos de modos que não existem mais
    # nesta instalação (ex.: auto da versão antiga, PGO/LOG ao
    # voltar pra release pública). Só apaga com a marca do projeto.
    for stale in ("start_capixaba_auto.sh", "start_capixaba_pgo.sh",
                  "start_capixaba_log.sh"):
        path = os.path.join(bindir, stale)
        if path in pending or not os.path.isfile(path) or os.path.islink(path):
            continue
        with open(path, "rb") as f:
            if f.readline() == b"#!/bin/sh\n" and f.readline() == (marker + "\n").encode():
                os.unlink(path)
                print("Inicializador removido:", path)
    for path, content in pending.items():
        temp = None
        try:
            with tempfile.NamedTemporaryFile(dir=bindir, mode="w", delete=False) as f:
                temp = f.name
                f.write(content)
            os.chmod(temp, 0o755)
            os.replace(temp, path)
            print("Inicializador:", path)
        except OSError as exc:
            sys.exit(f"Não consegui instalar {path}: {exc}. Configuração do menu preservada.")
        finally:
            if temp and os.path.exists(temp):
                os.unlink(temp)

WANT_EXT = [".zip", ".ZIP", ".7z", ".7Z"]

out = src
matched = 0
changed_systems = []
for system in ("gb", "gbc", "gba"):
    for m in re.finditer(r"<system>.*?</system>", out, re.S):
        block = m.group(0)
        if not re.search(rf"<name>\s*{system}\s*</name>", block):
            continue
        if "</emulators>" not in block:
            print(f"aviso: sistema {system} sem <emulators>, pulado")
            break
        matched += 1
        new = OLD_EMU.sub("", block)
        # garante .zip/.7z visíveis na lista de jogos
        em = re.search(r"(<extension>)(.*?)(</extension>)", new, re.S)
        if em:
            exts = em.group(2).split()
            for e in WANT_EXT:
                if e not in exts:
                    exts.append(e)
            new = new[:em.start()] + em.group(1) + " ".join(exts) + em.group(3) + new[em.end():]
        new = re.sub(r"[ \t]*</emulators>", lambda _: NEW_EMUS + "  </emulators>", new, count=1)
        if new != block:
            out = out[:m.start()] + new + out[m.end():]
            changed_systems.append(system)
        break
    else:
        print(f"aviso: sistema {system} não encontrado no cfg")

if not matched:
    sys.exit("Nenhum sistema compatível encontrado. Configuração preservada.")
install_launchers()
print("Opções:", ", ".join(commands))
if out == src:
    print("capixaba-emu já registrado apontando pra este binário. Nada a fazer.")
    sys.exit(0)

cfg = os.path.realpath(cfg)
bak = f"{cfg}.bak-capixaba-{time.strftime('%Y%m%d%H%M%S')}-{os.getpid()}"
shutil.copy2(cfg, bak)
print(f"backup:   {bak}")
print(f'rollback: cp "{bak}" "{cfg}"')
with tempfile.NamedTemporaryFile(dir=os.path.dirname(cfg), delete=False) as tmp:
    path = tmp.name
try:
    with open(path, "w", encoding="utf-8", errors="surrogateescape") as f:
        f.write(out)
    shutil.copymode(cfg, path)
    os.replace(path, cfg)
finally:
    if os.path.exists(path):
        os.unlink(path)
print(
    "capixaba-emu registrado/atualizado em: "
    + ", ".join(changed_systems)
    + " (.zip/.7z na lista)."
)
print("Reinicie o EmulationStation (ou o aparelho) pra aparecer.")
PY
