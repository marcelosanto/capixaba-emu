#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "$#" -gt 0 ]; then
    echo "O eframe gera APK debug. Para o AAB SDL legado use scripts/legacy-sdl-android.sh --bundle." >&2
    exit 2
fi
exec sh eframe/build-apk.sh "$@"
