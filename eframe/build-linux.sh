#!/bin/sh
# Monta o zip desktop Linux x86_64: binário release + roms/
# (portátil: as ROMs vão na pasta roms/ ao lado do executável).
# Uso: sh build-linux.sh
# Dependências de build (Debian/Ubuntu): libasound2-dev
# (áudio cpal/ALSA) e libudev-dev (controle gilrs), além do
# toolchain Rust. Em runtime o binário usa ALSA/PipeWire via
# ALSA, X11 e OpenGL do sistema.
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

versao=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1 | tr -d '-')
nome="capixaba-eframe-teste-v$versao-linux-x86_64"

cargo build --locked --release --bin capixaba-eframe-teste

rm -rf "target/$nome" "$nome.zip"
mkdir -p "target/$nome/roms"
cp target/release/capixaba-eframe-teste "target/$nome/"
strip "target/$nome/capixaba-eframe-teste" 2>/dev/null || true
cp README.md "target/$nome/" 2>/dev/null || true
cat > "target/$nome/roms/LEIA-ME.txt" <<'EOF'
Coloque suas ROMs de GB/GBC/GBA (.gb, .gbc, .gba, .zip, .7z)
nesta pasta. Os saves (.sav) e savestates ficam ao lado da ROM.
EOF
(cd target && zip -qr "../$nome.zip" "$nome")
echo "Zip: $(pwd)/$nome.zip"
