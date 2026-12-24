#!/bin/sh
# Cria uma pasta nova sem substituir arquivos no Android.
set -eu
cd "$(dirname "$0")"
roms=../dist/PocketArcade/ROMs
[ -d "$roms" ] || roms=../ROMs
set -- "$roms"/*.gba
[ "$#" -eq 4 ] || { echo 'Esperadas quatro ROMs extraídas.' >&2; exit 1; }
adb get-state | grep -qx device || exit 1
dest=/sdcard/Download/PocketArcade-$(date +%Y%m%d-%H%M%S)
adb shell mkdir "$dest"
for rom do
    adb push "$rom" "${rom%.gba}.png" "$dest/"
done
echo "No RetroNox, selecione $dest"
