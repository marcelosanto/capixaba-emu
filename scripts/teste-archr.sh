#!/bin/sh
# Teste simulado do instalador Arch-R: release pública (só normal)
# e instalação de desenvolvimento (normal + PGO + LOG separados).
set -eu
cd "$(dirname "$0")/.."
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
cp scripts/instalar-archr.sh scripts/treinar-archr.py scripts/log-archr.py "$temp"
cd "$temp"
mkdir bin
export CAPIXABA_ARCHR_BIN_DIR="$temp/bin"
export CAPIXABA_ES_CFG="$temp/es_systems.cfg" CAPIXABA_TREINO_DIR="$temp/teste"
export CAPIXABA_LOG_DIR="$temp/teste/logs"
echo '<systemList>' > es_systems.cfg
for sys in gb gbc gba; do
  echo "<system><name>$sys</name><extension>.$sys</extension><emulators><emulator name=\"retroarch\"></emulator></emulators></system>" >> es_systems.cfg
done
echo '</systemList>' >> es_systems.cfg

cat >capixaba-emu <<'EOF'
#!/bin/sh
if [ "$1" = --version ]; then echo 'capixaba-emu 0.19.2'; exit; fi
[ "$1" = play ] && [ "$3" = --fullscreen ] && [ "$#" = 3 ] || exit 1
[ "$SDL_VIDEODRIVER" = kmsdrm ] && [ "$CAPIXABA_PLATFORM" = r36s ] || exit 1
EOF
chmod +x capixaba-emu

# --- Release pública: só normal; limpa registros antigos auto/PGO
# e o inicializador auto nosso de versão anterior.
sed -i 's@</emulators>@<emulator name="capixaba_auto-emu"><cores/></emulator><emulator name="capixaba_pgo-emu"><cores/></emulator></emulators>@g' es_systems.cfg
printf '#!/bin/sh\n# Gerado por capixaba-emu para Arch-R\nexit 0\n' > bin/start_capixaba_auto.sh
sh instalar-archr.sh
python3 - <<'PY'
import xml.etree.ElementTree as ET
for system in ET.parse('es_systems.cfg').getroot():
    names = [e.get('name') for e in system.findall('emulators/emulator')]
    assert names == ['retroarch', 'capixaba-emu'], names
PY
test -x bin/start_capixaba.sh
test ! -e bin/start_capixaba_auto.sh
test ! -e bin/start_capixaba_pgo.sh
test ! -e bin/start_capixaba_log.sh

# --- Desenvolvimento: treino (PGO/.profraw) + log (.csv) separados.
cat >treino <<'EOF'
#!/bin/sh
set -eu
echo perfil > "$LLVM_PROFILE_FILE"
if [ "$1" = --version ]; then echo 'capixaba-emu 0.19.2'; exit; fi
[ "$1" = play ] && [ "$3" = --fullscreen ] && [ "$4" = --frameskip ] && [ "$5" = 0 ] || exit 1
[ "$SDL_VIDEODRIVER" = kmsdrm ] && [ "$CAPIXABA_PLATFORM" = r36s ]
echo treino > "$2.sav"
EOF
cat >log <<'EOF'
#!/bin/sh
set -eu
if [ "$1" = --version ]; then echo 'capixaba-emu 0.19.2'; exit; fi
[ "$1" = play ] && [ "$3" = --fullscreen ] && [ "$4" = --perf-log ] || exit 1
[ "$SDL_VIDEODRIVER" = kmsdrm ] && [ "$CAPIXABA_PLATFORM" = r36s ]
echo "bloco,fps_real" > "$5"
EOF
chmod +x treino log
sh instalar-archr.sh
printf "config local" >capixaba-emu.cfg
printf "bateria" >jogo.sav
printf "estado" >jogo.state1
sha256sum capixaba-emu.cfg jogo.sav jogo.state1 >preservar.sha256
cp es_systems.cfg segunda
sh instalar-archr.sh
cmp segunda es_systems.cfg
test -x bin/start_capixaba_pgo.sh
test -x bin/start_capixaba_log.sh

python3 - <<'PY'
import os, subprocess, xml.etree.ElementTree as ET
from pathlib import Path
for system in ET.parse('es_systems.cfg').getroot():
    emus = system.findall('emulators/emulator')
    names = [e.get('name') for e in emus]
    assert names == ['retroarch', 'capixaba-emu', 'capixaba_pgo-emu', 'capixaba_log-emu'], names
    rom = Path("Jogo teste (BR)." + system.findtext('name'))
    rom.write_bytes(b'ROM')
    for e in emus[1:]:
        core = e.find('cores/core').text
        assert core == e.get('name')
        env = dict(os.environ, CORE=core, ROM=str(rom))
        subprocess.run(['bash', '-c', 'bash "bin/start_${CORE%-*}.sh" "$ROM" gba'],
                       check=True, env=env)
    assert not Path(str(rom) + '.sav').exists()
assert len(list(Path('teste/perfis-0192').glob('*.profraw'))) == 3
assert len(list(Path('teste/jogos-pgo').glob('*/*.sav'))) == 3
assert len(list(Path('teste/logs').glob('*.csv'))) == 3
PY

# --- Voltar pra pública remove PGO/LOG (registros e launchers).
rm treino log
sh instalar-archr.sh
python3 - <<'PY'
import xml.etree.ElementTree as ET
for system in ET.parse('es_systems.cfg').getroot():
    names = [e.get('name') for e in system.findall('emulators/emulator')]
    assert names == ['retroarch', 'capixaba-emu'], names
PY
test ! -e bin/start_capixaba_pgo.sh
test ! -e bin/start_capixaba_log.sh

# Inicializador desconhecido é preservado e aborta sem alterar cfg.
cp es_systems.cfg terceira
echo terceiro > bin/start_capixaba.sh
if sh instalar-archr.sh; then exit 1; fi
grep -qx terceiro bin/start_capixaba.sh
cmp terceira es_systems.cfg
sha256sum -c preservar.sha256
echo "teste-archr: ok (publica so normal; dev normal+PGO+LOG)"
