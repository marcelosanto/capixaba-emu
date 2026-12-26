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
unset CAPI_PGO
if [ "${LOG_DEV:-0}" = 1 ]; then
    export CARGO_TARGET_DIR="$PWD/target/dev/build-log-$1"
fi
case ${2:-} in
    normal) flag= ;;
    treino) flag="-Cprofile-generate=$dir/raw"; mkdir -p "$dir/raw" ;;
    otimizado)
        raw=${3:-"$dir/raw"}
        raw=$(cd "$raw" && pwd)
        set -- "$1" "$2" "$raw"/*.profraw
        test -s "$3" || { echo "Faltam perfis .profraw em $raw" >&2; exit 1; }
        major=$(rustc -vV | sed -n 's/^LLVM version: \([0-9]*\).*/\1/p')
        host=$(rustc -vV | sed -n 's/^host: //p')
        profdata=${LLVM_PROFDATA:-}
        if [ -z "$profdata" ]; then
            for tool in "$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata" "llvm-profdata-$major" llvm-profdata; do
                if "$tool" --version 2>/dev/null | grep -q "LLVM version $major[.]"; then
                    profdata=$tool
                    break
                fi
            done
        fi
        [ -n "$profdata" ] || { echo "Defina LLVM_PROFDATA para LLVM $major." >&2; exit 1; }
        export CAPI_PGO=1
        "$profdata" merge -o "$dir/merged.profdata" "$raw"/*.profraw
        # O hash força nova compilação se o perfil mudar.
        hash=$(sha256sum "$dir/merged.profdata" | cut -d' ' -f1)
        mv "$dir/merged.profdata" "$dir/$hash.profdata"
        flag="-Cprofile-use=$dir/$hash.profdata" ;;
    *) usage ;;
esac
export RUSTFLAGS="${RUSTFLAGS:-} $flag"
unset CARGO_ENCODED_RUSTFLAGS
alvo=$1
nome=$2
set --
if [ "${LOG_DEV:-0}" = 1 ]; then
    nome=log-$nome
    set -- --features dev-tools
fi
if [ "$alvo" = r36s ]; then
    sh scripts/build-r36s.sh --offline "$@"
else
    set -- --features dev-tools
    cargo build --offline --locked --release -p retronox-r36s --target "$target" "$@"
fi
cp "$CARGO_TARGET_DIR/$target/$profile/capixaba-emu" "$dir/$nome"
echo "$dir/$nome"
