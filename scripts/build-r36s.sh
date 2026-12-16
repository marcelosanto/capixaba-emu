#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-linux-gnu
if [ "$(rustc -vV | sed -n 's/^host: //p')" != "$target" ]; then
    linker=${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER:-aarch64-linux-gnu-gcc}
    command -v "$linker" >/dev/null || { echo "Instale $linker ou configure CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER." >&2; exit 1; }
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$linker"
fi
flags=${RUSTFLAGS:-${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS:-}}
unset CARGO_ENCODED_RUSTFLAGS
export RUSTFLAGS="$flags -Ctarget-cpu=cortex-a35"
cargo build --locked --profile r36s --target "$target" "$@"
echo "${CARGO_TARGET_DIR:-target}/$target/r36s/capixaba-emu"
