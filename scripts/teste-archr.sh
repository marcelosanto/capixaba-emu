#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
cp scripts/instalar-archr.sh scripts/treinar-archr.py "$temp"
cd "$temp"
export CAPIXABA_ES_CFG="$temp/es_systems.cfg" CAPIXABA_TREINO_DIR="$temp/teste"
echo '<systemList>' > es_systems.cfg
for sys in gb gbc gba; do
  echo "<system><name>$sys</name><extension>.$sys</extension><emulators><emulator name=\"retroarch\"></emulator></emulators></system>" >> es_systems.cfg
done
echo '</systemList>' >> es_systems.cfg
cp es_systems.cfg original
cat >capixaba-emu <<'EOF'
#!/bin/sh
echo 'capixaba-emu 0.18.2'
EOF
chmod +x capixaba-emu
sh instalar-archr.sh
cmp original es_systems.cfg.bak-*
cat >treino <<'EOF'
#!/bin/sh
set -eu
echo perfil > "$LLVM_PROFILE_FILE"
if [ "$1" = --version ]; then echo 'capixaba-emu 0.18.2'; exit; fi
[ "$1" = play ] && [ "$3" = --fullscreen ] && [ "$4" = --frameskip ] && [ "$5" = 0 ] || exit 1
[ "$SDL_VIDEODRIVER" = kmsdrm ]
echo treino > "$2.sav"
EOF
chmod +x treino
sh instalar-archr.sh
cp es_systems.cfg segunda
sh instalar-archr.sh
cmp segunda es_systems.cfg
python3 - <<'PY'
import fcntl, shlex, subprocess, xml.etree.ElementTree as ET
from pathlib import Path
for system in ET.parse('es_systems.cfg').getroot():
    emus = system.findall('emulators/emulator')
    assert len(emus)==4 and emus[0].get('name')=='retroarch'
    assert emus[-1].get('name')=='capixaba-emu (Treinamento PGO)'
    rom=Path("Ária & teste (BR) '1'."+system.findtext('name'))
    rom.write_bytes(b'ROM')
    cmd=shlex.split(emus[-1].find('cores/core').get('command'))
    assert cmd.pop()=='%ROM%'
    cmd.append(str(rom))
    subprocess.run(cmd,check=True)
    assert not Path(str(rom)+'.sav').exists()
with open('teste/pgo.lock','a') as lock:
    fcntl.flock(lock,fcntl.LOCK_EX)
    assert subprocess.run(cmd).returncode!=0
assert len(list(Path('teste/perfis-0182').glob('*.profraw')))==3
assert len(list(Path('teste/jogos-pgo').glob('*/*.sav')))==3
PY
