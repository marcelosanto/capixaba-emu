#!/bin/sh
# Compila o projeto vizinho com o core local, sem editar a árvore do tester.
set -eu
cd "$(dirname "$0")/.."
root=$PWD
source_dir=${1:-../capixaba-rom-tester}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
ln -s "$root" "$work/capixaba-emu"
mkdir "$work/tester"
cp -R "$source_dir/src" "$source_dir/Cargo.toml" "$source_dir/Cargo.lock" "$work/tester/"
cd "$work/tester"
patch_file="$root/scripts/rom-tester-0199.patch"
if ! git apply --no-index --reverse --check "$patch_file" 2>/dev/null; then
    git apply --no-index "$patch_file"
fi
export CARGO_TARGET_DIR="$root/target/rom-tester"
cargo test --release --offline
cargo build --release --offline
"$CARGO_TARGET_DIR/release/capixaba-rom-tester" --selftest
