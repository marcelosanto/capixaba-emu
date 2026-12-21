#!/bin/sh
# Monta o APK debug do teste eframe sem Gradle/Android Studio:
# cargo (cdylib aarch64) + javac/d8 (MainActivity SAF) + aapt2 +
# zipalign + apksigner.
# Reusa o toolchain de ~/workspace/.android-toolchain (mesmo do
# capixaba-emu). Uso: sh build-apk.sh
set -eu
cd "$(dirname "$0")"
tc=${ANDROID_TOOLCHAIN:-$HOME/workspace/.android-toolchain}
export JAVA_HOME=${JAVA_HOME:-$tc/jdk17}
export PATH="$JAVA_HOME/bin:$HOME/.cargo/bin:$PATH"
sdk=${ANDROID_HOME:-$tc/android-sdk}
[ -d "$sdk/ndk" ] || sdk="$HOME/Android/Sdk"
ndk=$(ls -d "$sdk"/ndk/* | sort -V | tail -1)
bt=$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)
android_jar="$sdk/platforms/android-34/android.jar"
[ -f "$android_jar" ] || android_jar=$(ls "$sdk"/platforms/android-*/android.jar | sort -V | tail -1)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1 | tr -d '-')
code=$(awk '$1=="versionCode" {print $2; exit}' ../android/app/build.gradle)
test -n "$code"
abi=arm64-v8a
target=aarch64-linux-android

clang="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android26-clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$clang"
export CC_aarch64_linux_android="$clang"
rustup target add "$target" >/dev/null 2>&1 || true
if [ ! -s ../cheats/indice.txt ] || [ ! -d ../cheats/gba ]; then
    sh ../scripts/gerar-banco-cheats.sh
fi
export CARGO_TARGET_DIR=target
cargo build --locked --release --lib --target "$target"

work=target/apk-manual
rm -rf "$work"; mkdir -p "$work/lib/$abi" "$work/classes"
cp "target/$target/release/libcapixaba_eframe_teste.so" "$work/lib/$abi/"
# MainActivity Java (SAF): compila contra o android.jar e gera
# classes.dex com o d8 do build-tools.
javac -encoding UTF-8 -source 17 -target 17 -cp "$android_jar" -d "$work/classes" \
    android/java/com/capixabaapps/eframeteste/MainActivity.java
"$bt/d8" --lib "$android_jar" --min-api 26 --output "$work" \
    "$work/classes/com/capixabaapps/eframeteste/"*.class
"$bt/aapt2" link -o "$work/unsigned.apk" -I "$android_jar" \
    --manifest android/AndroidManifest.xml \
    --min-sdk-version 26 --target-sdk-version 34 \
    --version-code "$code" --version-name "$version"
(cd "$work" && mkdir -p assets/cheats && cp ../../../cheats/LICENCA.txt assets/cheats/ && zip -q -0 unsigned.apk assets/cheats/LICENCA.txt "lib/$abi/libcapixaba_eframe_teste.so" classes.dex)
"$bt/zipalign" -f 4 "$work/unsigned.apk" "$work/aligned.apk"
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
