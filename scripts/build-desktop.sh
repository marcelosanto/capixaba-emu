#!/bin/sh
# Desktop nativo Linux/Windows (Git Bash). SDL é exclusivo do portátil.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr -d '-')
case $(uname -s) in
  MINGW*|MSYS*|CYGWIN*) ext=.exe ;;
  Linux*) ext= ;;
  *) echo "Plataforma sem pacote desktop" >&2; exit 1 ;;
esac
export CARGO_TARGET_DIR=eframe/target
cargo build --locked --release --manifest-path eframe/Cargo.toml --bin capixaba-eframe-teste
bin=eframe/target/release/capixaba-emu$ext
cp "eframe/target/release/capixaba-eframe-teste$ext" "$bin"
actual=$("$bin" --version)
test "$(printf '%s' "$actual" | tr -d '\r')" = "capixaba-emu $version"
echo "$actual"
if [ -z "$ext" ]; then
    deps=$(readelf -d "$bin")
elif command -v llvm-readobj >/dev/null; then
    deps=$(llvm-readobj --coff-imports "$bin" | grep "Name:")
else
    deps=$(objdump -p "$bin" | grep 'DLL Name:')
fi
if printf '%s\n' "$deps" | grep -qi sdl2; then
    echo "Dependência SDL inesperada" >&2; exit 1
fi
