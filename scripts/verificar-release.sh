#!/bin/sh
# Executar em CI ARM64 ou no PC com o ZIP de compilação cruzada.
set -eu
version=${1:?versao}
zip=${2:-dist}/capixaba-emu-r36s-v$version.zip
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
unzip -q "$zip" -d "$temp"
root="$temp/capixaba-emu-r36s"
for name in capixaba-emu instalar-archr.sh; do
    test -x "$root/$name"
done
for name in LICENSE LEIA-ME.md novidades.md cheats/indice.txt; do
    test -s "$root/$name"
done
for name in treino log log-base; do
    test ! -e "$root/$name"
done
grep -Fq "## $version " "$root/novidades.md"
LC_ALL=C readelf -h "$root/capixaba-emu" | grep -q AArch64
readelf -d "$root/capixaba-emu" | grep -Fq 'libSDL2-2.0.so.0'
if [ "$(uname -m)" = aarch64 ]; then
    test "$("$root/capixaba-emu" --version)" = "capixaba-emu $version"
fi
echo "ZIP R36S v$version verificado"

# Executa o instalador do próprio ZIP num EmulationStation descartável.
mkdir "$temp/bin"
export CAPIXABA_ARCHR_BIN_DIR="$temp/bin" CAPIXABA_ES_CFG="$temp/es_systems.cfg"
{
    echo '<systemList>'
    for sys in gb gbc gba; do
        echo "<system><name>$sys</name><extension>.$sys</extension><emulators><emulator name=\"retroarch\"/></emulators></system>"
    done
    echo '</systemList>'
} >"$CAPIXABA_ES_CFG"
sh "$root/instalar-archr.sh" >/dev/null
test -x "$temp/bin/start_capixaba.sh"
cp "$CAPIXABA_ES_CFG" "$temp/primeira.cfg"
sh "$root/instalar-archr.sh" >/dev/null
cmp "$temp/primeira.cfg" "$CAPIXABA_ES_CFG"
echo "Instalação e reinstalação simuladas com sucesso"
