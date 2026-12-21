#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
exec sh eframe/build-windows.sh "$@"
