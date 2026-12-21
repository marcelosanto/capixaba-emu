#!/bin/sh
# Monta o zip desktop Windows x86_64 (cross a partir do Linux):
# .exe release + roms/ (portátil: as ROMs vão na pasta roms/
# ao lado do executável). Áudio cpal/WASAPI e controle gilrs.
# Uso: sh build-windows.sh
# Pré-requisitos: alvo Rust x86_64-pc-windows-gnu (o script
# adiciona) e o linker mingw-w64 — Debian/Ubuntu:
#   sudo apt install gcc-mingw-w64-x86-64
# Arch/CachyOS: sudo pacman -S mingw-w64-gcc
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
target=x86_64-pc-windows-gnu

if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
    echo "Falta o linker mingw-w64 (x86_64-w64-mingw32-gcc)." >&2
    echo "Debian/Ubuntu: sudo apt install gcc-mingw-w64-x86-64" >&2
    echo "Arch/CachyOS:  sudo pacman -S mingw-w64-gcc" >&2
    exit 1
fi
rustup target add "$target" >/dev/null 2>&1 || true
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
# CRT estática: o .exe roda sem DLLs do mingw ao lado.
export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static"

versao=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1 | tr -d '-')
nome="capixaba-eframe-teste-v$versao-windows-x86_64"

cargo build --locked --release --bin capixaba-eframe-teste --target "$target"

rm -rf "target/$nome" "$nome.zip"
mkdir -p "target/$nome/roms"
cp "target/$target/release/capixaba-eframe-teste.exe" "target/$nome/"
x86_64-w64-mingw32-strip "target/$nome/capixaba-eframe-teste.exe" 2>/dev/null || true
cp README.md "target/$nome/" 2>/dev/null || true
cat > "target/$nome/roms/LEIA-ME.txt" <<'EOF'
Coloque suas ROMs de GB/GBC/GBA (.gb, .gbc, .gba, .zip, .7z)
nesta pasta. Os saves (.sav) e savestates ficam ao lado da ROM.
EOF
(cd target && zip -qr "../$nome.zip" "$nome")
echo "Zip: $(pwd)/$nome.zip"
