#!/bin/sh
# Perfis e binários separados da compilação distribuída.
set -eu
cd "$(dirname "$0")/.."
usage() {
    echo "Uso: sh scripts/pgo.sh pc|r36s normal|treino|otimizado [diretorio-profraw]" >&2
    exit 2
}
case ${1:-} in
    pc) target=$(rustc -vV | sed -n 's/^host: //p'); profile=release ;;
    r36s) target=aarch64-unknown-linux-gnu; profile=r36s ;;
    *) usage ;;
esac
dir="$PWD/target/pgo/$1"
mkdir -p "$dir"
export CARGO_TARGET_DIR="$dir/build"
case ${2:-} in
    normal) flag= ;;
    treino) flag="-Cprofile-generate=$dir/raw"; mkdir -p "$dir/raw" ;;
    otimizado)
        raw=${3:-"$dir/raw"}
        set -- "$1" "$2" "$raw"/*.profraw
        test -s "$3" || { echo "Faltam perfis .profraw em $raw" >&2; exit 1; }
        profdata=${LLVM_PROFDATA:-llvm-profdata}
        "$profdata" merge -o "$dir/merged.profdata" "$raw"/*.profraw
        # O hash força nova compilação se o perfil mudar.
        hash=$(sha256sum "$dir/merged.profdata" | cut -d' ' -f1)
        mv "$dir/merged.profdata" "$dir/$hash.profdata"
        flag="-Cprofile-use=$dir/$hash.profdata" ;;
    *) usage ;;
esac
export RUSTFLAGS="${RUSTFLAGS:-} $flag"
unset CARGO_ENCODED_RUSTFLAGS
if [ "$1" = r36s ]; then
    sh scripts/build-r36s.sh --offline
else
    cargo build --offline --locked --release --target "$target"
fi
cp "$CARGO_TARGET_DIR/$target/$profile/capixaba-emu" "$dir/$2"
echo "$dir/$2"
