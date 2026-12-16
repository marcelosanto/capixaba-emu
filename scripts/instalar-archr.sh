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
# Registra duas opções de lançamento:
#   capixaba-emu                    -> normal
#   capixaba-emu (frameskip auto)   -> pra cena pesada, sem precisar SSH
#
# Sempre faz backup antes de alterar. Se o seu es_systems.cfg fica em
# outro lugar: CAPIXABA_ES_CFG=/caminho/es_systems.cfg sh instalar-archr.sh
set -eu

DIR="$(cd "$(dirname "$0")" && pwd)"
BIN="$DIR/capixaba-emu"
[ -x "$BIN" ] || { echo "binário não encontrado/executável: $BIN"; exit 1; }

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
  exit 0
fi

echo "systems.cfg: $CFG"
echo "binário:     $BIN"

if ! command -v python3 >/dev/null 2>&1; then
  echo "python3 não encontrado; não editei o arquivo."
  echo "Adicione manualmente, em <emulators> de gb/gbc/gba, um emulador"
  echo "com comando: SDL_VIDEODRIVER=kmsdrm $BIN play %ROM% --fullscreen"
  echo "e outro igual com --frameskip auto no fim."
  exit 0
fi

BIN="$BIN" CFG="$CFG" python3 - <<'PY'
import os, re, shutil, sys, time
from xml.sax.saxutils import escape

cfg, bin_ = os.environ["CFG"], os.environ["BIN"]
src = open(cfg, encoding="utf-8", errors="surrogateescape").read()
bin_xml = escape(bin_, {'"': "&quot;"})

def emu_block(name, extra=""):
    return (
        f'    <emulator name="{name}">\n'
        '      <cores>\n'
        f'        <core command="SDL_VIDEODRIVER=kmsdrm {bin_xml} play %ROM% --fullscreen{extra}">{name}</core>\n'
        '      </cores>\n'
        '    </emulator>\n'
    )

NEW_EMUS = emu_block("capixaba-emu") + emu_block(
    "capixaba-emu (frameskip auto)", " --frameskip auto"
)
# registro antigo nosso (qualquer caminho), pra substituir em vez de duplicar
OLD_EMU = re.compile(
    r'[ \t]*<emulator name="capixaba-emu(?: \(frameskip auto\))?">.*?</emulator>\n?',
    re.S,
)
WANT_EXT = [".zip", ".ZIP", ".7z", ".7Z"]

out = src
changed_systems = []
for system in ("gb", "gbc", "gba"):
    for m in re.finditer(r"<system>.*?</system>", out, re.S):
        block = m.group(0)
        if not re.search(rf"<name>\s*{system}\s*</name>", block):
            continue
        if "</emulators>" not in block:
            print(f"aviso: sistema {system} sem <emulators>, pulado")
            break
        new = OLD_EMU.sub("", block)
        # garante .zip/.7z visíveis na lista de jogos
        em = re.search(r"(<extension>)(.*?)(</extension>)", new, re.S)
        if em:
            exts = em.group(2).split()
            for e in WANT_EXT:
                if e not in exts:
                    exts.append(e)
            new = new[:em.start()] + em.group(1) + " ".join(exts) + em.group(3) + new[em.end():]
        new = new.replace("</emulators>", NEW_EMUS + "  </emulators>", 1)
        if new != block:
            out = out[:m.start()] + new + out[m.end():]
            changed_systems.append(system)
        break
    else:
        print(f"aviso: sistema {system} não encontrado no cfg")

if out == src:
    print("capixaba-emu já registrado apontando pra este binário. Nada a fazer.")
    sys.exit(0)

bak = f"{cfg}.bak-capixaba-{time.strftime('%Y%m%d%H%M%S')}"
shutil.copy2(cfg, bak)
print(f"backup:   {bak}")
print(f'rollback: cp "{bak}" "{cfg}"')
with open(cfg, "w", encoding="utf-8", errors="surrogateescape") as f:
    f.write(out)
print(
    "capixaba-emu registrado/atualizado em: "
    + ", ".join(changed_systems)
    + " (normal + frameskip auto; .zip/.7z na lista)."
)
print("Reinicie o EmulationStation (ou o aparelho) pra aparecer.")
PY
