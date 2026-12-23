#!/bin/sh
# Monta o APK debug do teste eframe sem Gradle/Android Studio:
# cargo (cdylib aarch64) + javac/d8 (MainActivity SAF) + aapt2 +
# zipalign + apksigner.
# Reusa o toolchain de ~/workspace/.android-toolchain (mesmo do
# capixaba-emu). Uso: sh build-apk.sh
set -eu
cd "$(dirname "$0")"
case "$*" in
    ""|--bundle|--aligned) ;;
    *) echo "Uso: sh scripts/build-android.sh [--bundle|--aligned]" >&2; exit 2 ;;
esac
tc=${ANDROID_TOOLCHAIN:-$HOME/workspace/.android-toolchain}
if [ ! -x "${JAVA_HOME:-}/bin/javac" ]; then
    JAVA_HOME=$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")
    export JAVA_HOME
fi
export PATH="$JAVA_HOME/bin:$HOME/.cargo/bin:$PATH"
sdk=${ANDROID_HOME:-$tc/android-sdk}
[ -d "$sdk/ndk" ] || sdk="$HOME/Android/Sdk"
if [ -n "${CAPIXABA_NDK_VERSION:-}" ]; then
    ndk="$sdk/ndk/$CAPIXABA_NDK_VERSION"
else
    ndk=$(ls -d "$sdk"/ndk/* | sort -V | tail -1)
fi
bt=$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)
android_jar="$sdk/platforms/android-36/android.jar"
test -f "$android_jar" || { echo "Instale platforms;android-36" >&2; exit 1; }
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1 | tr -d '-')
code=$(awk '$1=="versionCode" {print $2; exit}' ../android/app/build.gradle)
test -n "$code"
abi=arm64-v8a
target=aarch64-linux-android

bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
for tool in aarch64-linux-android26-clang aarch64-linux-android26-clang++ llvm-ar llvm-ranlib; do
    test -x "$bin/$tool" || { echo "Ferramenta do NDK ausente: $bin/$tool" >&2; exit 1; }
done
echo "NDK Android: $ndk"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$bin/aarch64-linux-android26-clang"
export CC_aarch64_linux_android="$CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
export CXX_aarch64_linux_android="$bin/aarch64-linux-android26-clang++"
export AR_aarch64_linux_android="$bin/llvm-ar"
export RANLIB_aarch64_linux_android="$bin/llvm-ranlib"
rustup target list --installed | grep -qx "$target" || rustup target add "$target"
if [ ! -s ../cheats/indice.txt ] || [ ! -d ../cheats/gba ]; then
    sh ../scripts/gerar-banco-cheats.sh
fi
export CARGO_TARGET_DIR=target
cargo build --locked --release --lib --target "$target"

lib="target/$target/release/libcapixaba_eframe_teste.so"
deps=$(readelf -d "$lib")
if printf '%s\n' "$deps" | grep -qi libsdl; then
    echo "SDL inesperada no Android" >&2
    exit 1
fi
if [ "${1:-}" = --bundle ]; then
    mkdir -p "target/bundle/jni/$abi" target/bundle/assets/cheats
    cp "$lib" "target/bundle/jni/$abi/"
    cp ../cheats/LICENCA.txt target/bundle/assets/cheats/
    ANDROID_HOME="$sdk" "${GRADLE:-gradle}" -p ../android :app:bundleRelease
    cp ../android/app/build/outputs/bundle/release/app-release.aab target/capixaba-emu-release.aab
    unzip -Z1 target/capixaba-emu-release.aab > target/bundle/files.txt
    grep -Fxq "base/lib/$abi/libcapixaba_eframe_teste.so" target/bundle/files.txt
    if grep -qi '/libSDL.*[.]so$' target/bundle/files.txt; then exit 1; fi
    echo "AAB sem assinatura: $(pwd)/target/capixaba-emu-release.aab"
    exit 0
fi
work=target/apk-manual
rm -rf "$work"; mkdir -p "$work/lib/$abi" "$work/classes"
cp "target/$target/release/libcapixaba_eframe_teste.so" "$work/lib/$abi/"
# MainActivity Java (SAF): compila contra o android.jar e gera
# classes.dex com o d8 do build-tools.
javac -encoding UTF-8 -source 17 -target 17 -cp "$android_jar" -d "$work/classes" \
    android/java/br/com/capixabaapps/retronox/MainActivity.java
"$bt/d8" --lib "$android_jar" --min-api 26 --output "$work" \
    "$work/classes/br/com/capixabaapps/retronox/"*.class
sed 's/<manifest /<manifest package="br.com.capixabaapps.retronox" /' android/AndroidManifest.xml > "$work/AndroidManifest.xml"
"$bt/aapt2" compile --dir ../android/app/src/main/res -o "$work/res.zip"
"$bt/aapt2" link -o "$work/unsigned.apk" -I "$android_jar" \
    --manifest "$work/AndroidManifest.xml" "$work/res.zip" \
    --min-sdk-version 26 --target-sdk-version 36 \
    --version-code "$code" --version-name "$version"
(cd "$work" && mkdir -p assets/cheats && cp ../../../cheats/LICENCA.txt assets/cheats/ && zip -q -0 unsigned.apk assets/cheats/LICENCA.txt "lib/$abi/libcapixaba_eframe_teste.so" classes.dex)
"$bt/zipalign" -P 16 -f 4 "$work/unsigned.apk" "$work/aligned.apk"
[ "${1:-}" != --aligned ] || exit 0
ks=${CAPIXABA_DEBUG_KEYSTORE:-$HOME/.android/debug.keystore}
mkdir -p "$(dirname "$ks")"
[ -f "$ks" ] || keytool -genkeypair -keystore "$ks" \
    -storepass android -keypass android -alias androiddebugkey \
    -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Android Debug,O=Capixaba,C=BR" >/dev/null 2>&1
"$bt/apksigner" sign --ks "$ks" --ks-pass pass:android \
    --out target/capixaba-emu-debug.apk "$work/aligned.apk"
"$bt/apksigner" verify target/capixaba-emu-debug.apk
echo "APK: $(pwd)/target/capixaba-emu-debug.apk"
