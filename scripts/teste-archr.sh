#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
cp scripts/instalar-archr.sh scripts/treinar-archr.py "$temp"
cd "$temp"
mkdir bin
export CAPIXABA_ARCHR_BIN_DIR="$temp/bin"
export CAPIXABA_ES_CFG="$temp/es_systems.cfg" CAPIXABA_TREINO_DIR="$temp/teste"
echo '<systemList>' > es_systems.cfg
for sys in gb gbc gba; do
  echo "<system><name>$sys</name><extension>.$sys</extension><emulators><emulator name=\"retroarch\"></emulator></emulators></system>" >> es_systems.cfg
done
echo '</systemList>' >> es_systems.cfg
cp es_systems.cfg original
cat >capixaba-emu <<'EOF'
#!/bin/sh
if [ "$1" = --version ]; then echo 'capixaba-emu 0.18.3'; exit; fi
[ "$1" = play ] && [ "$2" = "$ROM" ] && [ "$3" = --fullscreen ] || exit 1
[ "$SDL_VIDEODRIVER" = kmsdrm ] || exit 1
if [ "$CORE" = capixaba_auto-emu ]; then
  [ "$4" = --frameskip ] && [ "$5" = auto ] || exit 1
else
  [ "$#" = 3 ] || exit 1
fi
EOF
chmod +x capixaba-emu
sh instalar-archr.sh
cmp original es_systems.cfg.bak-*
cat >treino <<'EOF'
#!/bin/sh
set -eu
echo perfil > "$LLVM_PROFILE_FILE"
if [ "$1" = --version ]; then if [ "$1" = --version ]; then echo 'capixaba-emu 0.18.3'; exit; fi
[ "$1" = play ] && [ "$2" = "$ROM" ] && [ "$3" = --fullscreen ] || exit 1
[ "$SDL_VIDEODRIVER" = kmsdrm ] || exit 1
if [ "$CORE" = capixaba_auto-emu ]; then
  [ "$4" = --frameskip ] && [ "$5" = auto ] || exit 1
else
  [ "$#" = 3 ] || exit 1
fi; exit; fi
[ "$1" = play ] && [ "$3" = --fullscreen ] && [ "$4" = --frameskip ] && [ "$5" = 0 ] || exit 1
[ "$SDL_VIDEODRIVER" = kmsdrm ]
echo treino > "$2.sav"
EOF
chmod +x treino
sed -i 's@</emulators>@<emulator name="capixaba-emu (Treinamento PGO)"><cores/></emulator><emulator name="capixaba-emu (frameskip auto)"><cores/></emulator></emulators>@g' es_systems.cfg
sh instalar-archr.sh
cp es_systems.cfg segunda
sh instalar-archr.sh
cmp segunda es_systems.cfg
python3 - <<'PY'
import fcntl, os, subprocess, xml.etree.ElementTree as ET
from pathlib import Path
for system in ET.parse('es_systems.cfg').getroot():
    emus = system.findall('emulators/emulator')
    assert len(emus)==4 and emus[0].get('name')=='retroarch'
    assert emus[-1].get('name')=='capixaba_pgo-emu'
    rom=Path("Ária & teste (BR) '1'."+system.findtext('name'))
    if system.findtext("name") == "gba":
        rom = Path("Sword of Mana (BR-U) (T2.0) (www.romsportugues.com).gba.7z")
    rom.write_bytes(b'ROM')
    for e in emus[1:]:
        core = e.find('cores/core').text
        assert core == e.get('name')
        os.environ.update(CORE=core, ROM=str(rom))
        cmd=['bash','-c','bash "bin/start_${CORE%-*}.sh" "$ROM" gba']
        subprocess.run(cmd,check=True)
    assert not Path(str(rom)+'.sav').exists()
with open('teste/pgo.lock','a') as lock:
    fcntl.flock(lock,fcntl.LOCK_EX)
    assert subprocess.run(cmd).returncode!=0
assert len(list(Path('teste/perfis-0183').glob('*.profraw')))==3
assert len(list(Path('teste/jogos-pgo').glob('*/*.sav')))==3
PY
rm bin/start_capixaba.sh
sh instalar-archr.sh
test -x bin/start_capixaba.sh
echo terceiro > bin/start_capixaba.sh
if sh instalar-archr.sh; then exit 1; fi
grep -qx terceiro bin/start_capixaba.sh
cmp segunda es_systems.cfg
