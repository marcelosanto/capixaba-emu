#!/bin/sh
# Pacote isolado. Nunca instala nem substitui a release normal.
set -eu
cd "$(dirname "$0")/.."
case ${1:-} in
    r36s) target=aarch64-unknown-linux-gnu; profile=r36s ;;
    pc) target=$(rustc -vV | sed -n 's/^host: //p'); profile=release ;;
    *) echo "Uso: sh scripts/build-ab.sh pc|r36s [pasta-do-treino]" >&2; exit 2 ;;
esac
if [ "$1" = r36s ] && [ -n "${ZIG:-}" ]; then
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$PWD/scripts/zig-r36s.sh"
fi
root="$PWD/target/ab-$1"
mkdir -p "$root"
# Identifica a fonte mesmo em versões com o mesmo número de build.
id=$( { rustc -vV; echo "$target $profile dev-tools,bus-agrupado ${RUSTFLAGS:-}"; sha256sum Cargo.toml Cargo.lock crates/retronox-r36s/build.rs crates/capixaba-frontend/Cargo.toml crates/retronox-r36s/Cargo.toml scripts/build-r36s.sh scripts/build-ab.sh scripts/zig-r36s.sh; find src crates -name '*.rs' -print | LC_ALL=C sort | xargs sha256sum; } | sha256sum | cut -c1-16)
out="$root/$id"
mkdir -p "$out"
build_variant() (
    export CARGO_TARGET_DIR="$root/build-$1"
    export RUSTFLAGS="${RUSTFLAGS:-} $3"
    unset CARGO_ENCODED_RUSTFLAGS
    if [ "$target" = aarch64-unknown-linux-gnu ] && [ "$profile" = r36s ]; then
        sh scripts/build-r36s.sh --offline --features "$2"
    else
        cargo build --offline --locked --release -p retronox-r36s --target "$target" --features "$2"
    fi
    cp "$CARGO_TARGET_DIR/$target/$profile/capixaba-emu" "$out/$1"
)
if [ "$#" = 1 ]; then
    mkdir -p "$root/raw"
    build_variant A dev-tools "" & a=$!
    build_variant B dev-tools,bus-agrupado "" & b=$!
    build_variant treino dev-tools,bus-agrupado "-Cprofile-generate=$root/raw" & t=$!
    wait "$a"
    wait "$b"
    wait "$t"
    printf '%s\n' "$id" >"$out/fonte.txt"
    cp scripts/medir-ab.py scripts/picos.py "$out/"
else
    raw=$2
    test "$(cat "$raw/fonte.txt")" = "$id" || { echo 'Perfis de outro alvo ou código. Repita o treino.' >&2; exit 1; }
    # Apenas um perfil por cena, com a mesma duração. Não misturar jogos anteriores.
    set -- "$raw/avatar.profraw" "$raw/ff6.profraw" "$raw/hobbit.profraw" "$raw/harry.profraw"
    for f do test -s "$f" || { echo "Perfil ausente: $f" >&2; exit 1; }; done
    "${LLVM_PROFDATA:-llvm-profdata}" merge -o "$root/$id.profdata" "$@"
    hash=$(sha256sum "$root/$id.profdata" | cut -d' ' -f1)
    data="$root/$id-$hash.profdata"
    mv "$root/$id.profdata" "$data"
    build_variant PGO dev-tools,bus-agrupado "-Cprofile-use=$data -Cllvm-args=--pgo-warn-missing-function -Cllvm-args=--no-pgo-warn-mismatch=false"
fi
echo "$out"
