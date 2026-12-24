#!/bin/sh
# Captura a tela atual, sem instalar, alterar ou apagar dados do aparelho.
set -eu
umask 077
dest=${1:-dist/capturas-play}
pkg=br.com.capixabaapps.retronox
command -v magick >/dev/null || { echo 'Instale ImageMagick 7.' >&2; exit 1; }
adb get-state | grep -qx device || { echo 'Conecte e autorize um Android no ADB.' >&2; exit 1; }
mkdir -p "$dest"
dir=$(mktemp -d "$dest/sessao-XXXXXX")
tmp=$dir/.tela.png
trap 'rm -f "$tmp"' EXIT
foco() {
    adb shell dumpsys window | grep -F 'mCurrentFocus=' | grep -Fq " $pkg/"
}
for tela in 01-biblioteca 02-favoritos 03-controles 04-configuracoes; do
    printf 'Abra %s no RetroNox, oculte notificações e use só conteúdo autorizado. Enter captura, s pula. ' "$tela"
    read -r resposta
    [ "$resposta" = s ] && continue
    foco || { echo 'O RetroNox precisa estar em primeiro plano.' >&2; exit 1; }
    adb exec-out screencap -p > "$tmp"
    foco || { echo 'A janela mudou, captura descartada.' >&2; exit 1; }
    magick identify -format '%w %h\n' "$tmp" | awk 'NF==2 && $1>=320 && $2>=320 && $1<=3840 && $2<=3840 && $1<=2*$2 && $2<=2*$1 {ok=1} END {exit !ok}' ||
        { echo 'Resolução inadequada para a loja. Use uma tela 16:9 ou 9:16.' >&2; exit 1; }
    magick "$tmp" -strip "PNG24:$dir/$tela.png"
    echo "$dir/$tela.png"
done
