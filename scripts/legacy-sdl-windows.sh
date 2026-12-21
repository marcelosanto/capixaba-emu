#!/bin/sh
# Build Windows x86_64 (task 90) a partir do Linux, via mingw.
#
# Usa o pacote devel oficial da SDL2 (import lib + SDL2.dll):
# - se SDL2_MINGW_DIR apontar pra pasta extraída, usa ela;
# - senão baixa a versão fixada abaixo pra target/sdl2-mingw
#   (cache local, fora do git) — no CI o job Windows usa o
#   pacote VC no windows-latest e nem passa por aqui.
# Linker: x86_64-w64-mingw32-gcc se existir; senão o rust-lld
# que acompanha o rustup (suficiente pra este crate sem crates).
set -eu
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
sdl_version=2.30.11

if [ -n "${SDL2_MINGW_DIR:-}" ]; then
    sdl_dir=$SDL2_MINGW_DIR
else
    sdl_dir=target/sdl2-mingw/SDL2-$sdl_version
    if [ ! -f "$sdl_dir/x86_64-w64-mingw32/lib/libSDL2.dll.a" ]; then
        echo "Baixando SDL2 $sdl_version (mingw)..."
        mkdir -p target/sdl2-mingw
        url="https://github.com/libsdl-org/SDL/releases/download/release-$sdl_version/SDL2-devel-$sdl_version-mingw.tar.gz"
        if command -v curl >/dev/null 2>&1; then
            curl -fL "$url" -o target/sdl2-mingw/sdl2.tar.gz
        else
            wget -O target/sdl2-mingw/sdl2.tar.gz "$url"
        fi
        tar --no-same-owner -xzf target/sdl2-mingw/sdl2.tar.gz -C target/sdl2-mingw
    fi
fi
SDL2_LIB_DIR="$(pwd)/$sdl_dir/x86_64-w64-mingw32/lib"
[ -f "$SDL2_LIB_DIR/libSDL2.dll.a" ] || {
    echo "libSDL2.dll.a não achada em $SDL2_LIB_DIR" >&2; exit 1; }
export SDL2_LIB_DIR

if command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
else
    sysroot=$(rustc --print sysroot)
    host=$(rustc -vV | sed -n 's/^host: //p')
    lld="$sysroot/lib/rustlib/$host/bin/rust-lld"
    [ -x "$lld" ] || {
        echo "Instale gcc-mingw-w64-x86-64 ou o rust-lld do rustup." >&2; exit 1; }
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$lld"
    # rust-lld é o lld genérico: precisa do flavor mingw.
    # Libs mingw que acompanham o target no rustup (self-contained).
    export RUSTFLAGS="${RUSTFLAGS:-} -C linker-flavor=ld.lld -L native=$sysroot/lib/rustlib/$target/lib/self-contained"
fi

cargo build --locked --release --target "$target" "$@"
echo "target/$target/release/capixaba-emu.exe"
echo "$sdl_dir/x86_64-w64-mingw32/bin/SDL2.dll"
