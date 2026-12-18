#!/bin/sh
# AppImage Linux x86_64 (task 91 parcial): binário + SDL2 embutida
# num arquivo único, sem instalar. Uso:
#   sh scripts/build-appimage.sh <versao> <binario> [saida]
# Gera <saida>/capixaba-emu-v<versao>-x86_64.AppImage.
#
# O banco de cheats vai dentro (usr/share/capixaba-emu/cheats, que
# o frontend procura); config/biblioteca ficam no XDG/HOME do
# usuário (o mount do AppImage é somente leitura). appimagetool:
# usa $APPIMAGETOOL, o do PATH, ou baixa o oficial (continuous)
# pra target/ — no CI roda com --appimage-extract-and-run, sem FUSE.
set -eu
cd "$(dirname "$0")/.."
version=${1:?versao, ex.: 0.19.2}
bin=${2:?binario linux x86_64}
out=${3:-dist}
mkdir -p "$out"
out=$(cd "$out" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
appdir="$tmp/capixaba-emu.AppDir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/lib" \
    "$appdir/usr/share/applications" \
    "$appdir/usr/share/icons/hicolor/256x256/apps" \
    "$appdir/usr/share/capixaba-emu"

cp "$bin" "$appdir/usr/bin/capixaba-emu"
chmod 755 "$appdir/usr/bin/capixaba-emu"
cp packaging/capixaba-emu.desktop "$appdir/usr/share/applications/"
cp packaging/capixaba-emu.desktop "$appdir/"
cp packaging/capixaba-emu.png "$appdir/usr/share/icons/hicolor/256x256/apps/"
cp packaging/capixaba-emu.png "$appdir/"
cp README.md LICENSE novidades.md "$appdir/usr/share/capixaba-emu/"

# Banco de cheats (gera se faltar, igual ao empacotar-release.sh).
if [ ! -s cheats/indice.txt ] && [ "${CAPIXABA_SEM_BANCO:-}" != "1" ]; then
    sh scripts/gerar-banco-cheats.sh || \
        echo "Aviso: sem banco de cheats no AppImage." >&2
fi
if [ -d cheats ]; then
    cp -r cheats "$appdir/usr/share/capixaba-emu/"
fi

# SDL2 embutida + dependências diretas dela que não são do núcleo
# da glibc (o resto — X11/Wayland/ALSA/Pulse — é do sistema, como
# em qualquer AppImage de jogo).
sdl_lib=${SDL2_LIB:-}
if [ -z "$sdl_lib" ]; then
    for cand in /usr/lib/x86_64-linux-gnu/libSDL2-2.0.so.0 \
                /usr/lib64/libSDL2-2.0.so.0 /usr/lib/libSDL2-2.0.so.0; do
        [ -f "$cand" ] && sdl_lib=$cand && break
    done
fi
[ -n "$sdl_lib" ] && [ -f "$sdl_lib" ] || {
    echo "libSDL2-2.0.so.0 não achada (defina SDL2_LIB)." >&2; exit 1; }
cp -L "$sdl_lib" "$appdir/usr/lib/libSDL2-2.0.so.0"
if command -v ldd >/dev/null 2>&1; then
    ldd "$sdl_lib" | awk '/=> \// {print $3}' | while read -r dep; do
        case "$(basename "$dep")" in
            libc.so*|libm.so*|libdl.so*|libpthread.so*|librt.so*|ld-linux*|libresolv.so*)
                ;;
            *)
                [ -f "$dep" ] && cp -L "$dep" "$appdir/usr/lib/" || true
                ;;
        esac
    done
fi

cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
export LD_LIBRARY_PATH="$here/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$here/usr/bin/capixaba-emu" "$@"
EOF
chmod 755 "$appdir/AppRun"

tool=${APPIMAGETOOL:-}
if [ -z "$tool" ] && command -v appimagetool >/dev/null 2>&1; then
    tool=appimagetool
fi
if [ -z "$tool" ]; then
    tool=target/appimagetool-x86_64.AppImage
    if [ ! -x "$tool" ]; then
        echo "Baixando appimagetool..."
        mkdir -p target
        url="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
        if command -v curl >/dev/null 2>&1; then
            curl -fL "$url" -o "$tool"
        else
            wget -O "$tool" "$url"
        fi
        chmod +x "$tool"
    fi
    tool="$(pwd)/$tool"
fi

chmod -R a+rX "$appdir"
ARCH=x86_64 "$tool" --appimage-extract-and-run \
    "$appdir" "$out/capixaba-emu-v$version-x86_64.AppImage"
chmod +x "$out/capixaba-emu-v$version-x86_64.AppImage"
echo "$out/capixaba-emu-v$version-x86_64.AppImage"
