#!/bin/sh
# Build do capixaba-emu para o R36S (aarch64, Cortex-A35).
#
# Task 18: em cross-compile o linker precisa de uma libSDL2-2.0.so.0
# aarch64 só para linkar (em runtime vale a SDL2 real do aparelho).
# Antes isso dependia de uma stub criada na mão em target/, e sem ela
# o build quebrava com "cannot find -l:libSDL2-2.0.so.0".
# Agora o próprio script gera a stub: extrai os símbolos SDL_* do
# bloco extern "C" em src/, compila uma .so vazia com o linker
# aarch64 e aponta SDL2_STUB_DIR para ela. Nada manual, e um
# `cargo clean` não quebra o próximo build.
#
# Se você já tiver uma SDL2 aarch64 de verdade, defina SDL2_STUB_DIR
# para o diretório dela que o script usa a sua e não gera stub.
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-linux-gnu
if [ "$(rustc -vV | sed -n 's/^host: //p')" != "$target" ]; then
    linker=${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER:-aarch64-linux-gnu-gcc}
    command -v "$linker" >/dev/null || { echo "Instale $linker ou configure CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER." >&2; exit 1; }
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$linker"

    if [ -z "${SDL2_STUB_DIR:-}" ] || [ ! -f "$SDL2_STUB_DIR/libSDL2-2.0.so.0" ]; then
        case ${CARGO_TARGET_DIR:-target} in
            /*) stub_dir="${CARGO_TARGET_DIR}/r36s-sdl2-stub" ;;
            *) stub_dir="$(pwd)/${CARGO_TARGET_DIR:-target}/r36s-sdl2-stub" ;;
        esac
        mkdir -p "$stub_dir"
        symbols=$(grep -rhoE 'fn SDL_[A-Za-z0-9_]+' crates/retronox-r36s/src --include='*.rs' \
            | sed 's/^fn //' | sort -u)
        [ -n "$symbols" ] || { echo "Nenhum símbolo SDL_* encontrado em crates/retronox-r36s/src/." >&2; exit 1; }
        {
            echo '/* Stub de linkedição gerada por scripts/build-r36s.sh. Não distribuir. */'
            for sym in $symbols; do
                echo "void $sym(void) {}"
            done
        } > "$stub_dir/sdl2-stub.c"
        "$linker" -shared -nostdlib \
            -Wl,-soname,libSDL2-2.0.so.0 \
            -o "$stub_dir/libSDL2-2.0.so.0" "$stub_dir/sdl2-stub.c"
        SDL2_STUB_DIR="$stub_dir"
        export SDL2_STUB_DIR
    fi
fi
flags=${RUSTFLAGS:-${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS:-}}
unset CARGO_ENCODED_RUSTFLAGS
export RUSTFLAGS="$flags -Ctarget-cpu=cortex-a35"
cargo build --locked --profile r36s -p retronox-r36s --features r36s --target "$target" "$@"
echo "${CARGO_TARGET_DIR:-target}/$target/r36s/capixaba-emu"
