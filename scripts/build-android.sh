#!/bin/sh
# Build Android (task 89): libSDL2.so (NDK/CMake) + libmain.so
# (Rust cdylib aarch64) + APK debug instalável (e AAB com
# --bundle). Sem Android Studio: usa JDK/SDK/NDK do ambiente ou
# de ~/workspace/.android-toolchain, baixando SDL2/Gradle pra
# target/ (cache fora do git) quando faltarem.
#
# Uso: sh scripts/build-android.sh [--bundle]
set -eu
cd "$(dirname "$0")/.."
root=$(pwd)
sdl_version=2.30.11
abi=arm64-v8a
target=aarch64-linux-android

# --- Toolchain -------------------------------------------------
tc=${ANDROID_TOOLCHAIN:-$HOME/workspace/.android-toolchain}
[ -d "$tc/jdk17" ] && JAVA_HOME=${JAVA_HOME:-$tc/jdk17}
export JAVA_HOME=${JAVA_HOME:?Defina JAVA_HOME (JDK 17)}
export PATH="$JAVA_HOME/bin:$HOME/.cargo/bin:$PATH"
ANDROID_HOME=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$tc/android-sdk}}
export ANDROID_HOME ANDROID_SDK_ROOT=$ANDROID_HOME
ndk=${ANDROID_NDK_HOME:-}
if [ -z "$ndk" ]; then
    ndk=$(ls -d "$ANDROID_HOME"/ndk/* 2>/dev/null | sort -V | tail -1 || true)
fi
[ -n "$ndk" ] && [ -d "$ndk" ] || {
    echo "NDK não achado em $ANDROID_HOME/ndk — instale com sdkmanager 'ndk;26.3.11579264'" >&2
    exit 1
}
cmake_bin=$(ls -d "$ANDROID_HOME"/cmake/*/bin/cmake 2>/dev/null | sort -V | tail -1 || true)
[ -n "$cmake_bin" ] || cmake_bin=$(command -v cmake || true)
[ -n "$cmake_bin" ] || { echo "cmake não achado (sdkmanager 'cmake;3.22.1')" >&2; exit 1; }
echo "JDK: $JAVA_HOME"
echo "SDK: $ANDROID_HOME  NDK: $ndk"

# --- SDL2 source ----------------------------------------------
sdl_dir=${SDL2_DIR:-}
if [ -z "$sdl_dir" ]; then
    for cand in "$tc/SDL2-$sdl_version" "target/sdl2-android/SDL2-$sdl_version"; do
        [ -d "$cand/android-project" ] && sdl_dir=$cand && break
    done
fi
if [ -z "$sdl_dir" ]; then
    echo "Baixando SDL2 $sdl_version..."
    mkdir -p target/sdl2-android
    url="https://github.com/libsdl-org/SDL/releases/download/release-$sdl_version/SDL2-$sdl_version.tar.gz"
    if command -v curl >/dev/null 2>&1; then
        curl -fL "$url" -o target/sdl2-android/sdl2.tar.gz
    else
        wget -O target/sdl2-android/sdl2.tar.gz "$url"
    fi
    tar --no-same-owner -xzf target/sdl2-android/sdl2.tar.gz -C target/sdl2-android
    sdl_dir=target/sdl2-android/SDL2-$sdl_version
fi
sdl_dir=$(cd "$sdl_dir" && pwd)
echo "SDL2: $sdl_dir"

# --- libSDL2.so (arm64) ---------------------------------------
sdl_build=target/sdl2-android/build-$abi
if [ ! -f "$sdl_build/libSDL2.so" ]; then
    "$cmake_bin" -S "$sdl_dir" -B "$sdl_build" \
        -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI=$abi -DANDROID_PLATFORM=android-24 \
        -DCMAKE_BUILD_TYPE=Release -DSDL_SHARED=ON -DSDL_STATIC=OFF \
        -DSDL_TEST=OFF
    "$cmake_bin" --build "$sdl_build" -j"$(nproc 2>/dev/null || echo 2)"
fi

# --- libmain.so (Rust) ----------------------------------------
rustup target add "$target" >/dev/null 2>&1 || true
clang="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android24-clang"
[ -x "$clang" ] || clang="$ndk/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android24-clang"
export SDL2_LIB_DIR="$root/$sdl_build"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$clang"
export CC_aarch64_linux_android="$clang"
cargo build --locked --release --lib --target "$target"

jni=android/app/src/main/jniLibs/$abi
mkdir -p "$jni"
cp "$sdl_build/libSDL2.so" "$jni/libSDL2.so"
cp "target/$target/release/libcapixaba_emu.so" "$jni/libmain.so"

# --- Banco de cheats como asset -------------------------------
if [ ! -f cheats/indice.txt ] || [ ! -d cheats/gba ]; then
    sh scripts/gerar-banco-cheats.sh || echo "Aviso: sem banco de cheats no APK"
fi
rm -rf cheats-assets
mkdir -p cheats-assets/cheats
cp -r cheats/. cheats-assets/cheats/ 2>/dev/null || true
rm -f cheats-assets/cheats/README.md

# --- Gradle APK/AAB -------------------------------------------
gradle_bin=""
if [ -x android/gradlew ] && [ -f android/gradle/wrapper/gradle-wrapper.jar ]; then
    gradle_bin="./gradlew"
elif command -v gradle >/dev/null 2>&1; then
    gradle_bin=gradle
else
    gradle_home=$tc/gradle-8.7
    if [ ! -x "$gradle_home/bin/gradle" ]; then
        echo "Baixando Gradle 8.7..."
        mkdir -p "$tc"
        url="https://services.gradle.org/distributions/gradle-8.7-bin.zip"
        if command -v curl >/dev/null 2>&1; then
            curl -fL "$url" -o "$tc/gradle.zip"
        else
            wget -O "$tc/gradle.zip" "$url"
        fi
        (cd "$tc" && unzip -qo gradle.zip)
    fi
    gradle_bin=$gradle_home/bin/gradle
fi


# --- Fallback manual (sem Gradle) ------------------------------
# Alguns ambientes interceptam o socket localhost do daemon do
# Gradle; monta o mesmo APK debug com aapt2/javac/d8/apksigner.
build_apk_manual() {
    bt=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
    android_jar="$ANDROID_HOME/platforms/android-34/android.jar"
    work=target/android-manual
    # Versão acompanha o Cargo.toml; letra dev vira sufixo
    # (0.19.7-a -> nome 0.19.7a, code 19071; 0.19.8 -> 19080).
    ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
    name=$(echo "$ver" | sed 's/-\([a-z]\)$/\1/')
    code=$(echo "$ver" | awk -F. '{split($3,a,"-"); letter=(a[2]==""?0:index("abcdefghijklmnopqrstuvwxyz",a[2])); print $1*100000+$2*1000+a[1]*10+letter}')
    rm -rf "$work"; mkdir -p "$work/gen" "$work/classes" "$work/dex"
    "$bt/aapt2" compile --dir android/app/src/main/res -o "$work/res.zip"
    "$bt/aapt2" link -o "$work/unsigned.apk" -I "$android_jar" \
        --manifest android/app/src/main/AndroidManifest.xml \
        -A cheats-assets --java "$work/gen" \
        --min-sdk-version 24 --target-sdk-version 34 \
        --version-code "$code" --version-name "$name" "$work/res.zip"
    find "$sdl_dir/android-project/app/src/main/java" \
         android/app/src/main/java "$work/gen" -name '*.java' > "$work/sources.txt"
    "$JAVA_HOME/bin/javac" -encoding UTF-8 -source 17 -target 17 -cp "$android_jar" \
        -d "$work/classes" @"$work/sources.txt"
    find "$work/classes" -name '*.class' > "$work/classes.txt"
    "$bt/d8" --lib "$android_jar" --min-api 24 --output "$work/dex" @"$work/classes.txt"
    mkdir -p "$work/lib/$abi"
    cp "android/app/src/main/jniLibs/$abi/libSDL2.so" \
       "android/app/src/main/jniLibs/$abi/libmain.so" "$work/lib/$abi/"
    (cd "$work" && mv dex/classes.dex classes.dex && \
        zip -q unsigned.apk classes.dex && \
        zip -q -0 unsigned.apk "lib/$abi/libSDL2.so" "lib/$abi/libmain.so")
    "$bt/zipalign" -f 4 "$work/unsigned.apk" "$work/aligned.apk"
    # Keystore debug PERSISTENTE (mesmo caminho do Gradle):
    # gerar uma chave nova a cada build impedia atualizar o APK
    # instalado (assinatura diferente = desinstalar antes).
    ks=${CAPIXABA_DEBUG_KEYSTORE:-$HOME/.android/debug.keystore}
    mkdir -p "$(dirname "$ks")"
    [ -f "$ks" ] || "$JAVA_HOME/bin/keytool" -genkeypair -keystore "$ks" \
        -storepass android -keypass android -alias androiddebugkey \
        -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Android Debug,O=Capixaba,C=BR" >/dev/null 2>&1
    mkdir -p android/app/build/outputs/apk/debug
    "$bt/apksigner" sign --ks "$ks" --ks-pass pass:android \
        --out android/app/build/outputs/apk/debug/app-debug.apk "$work/aligned.apk"
    "$bt/apksigner" verify android/app/build/outputs/apk/debug/app-debug.apk
}

task=assembleDebug
[ "${1:-}" = "--bundle" ] && task=bundleRelease
(cd android && "$gradle_bin" --no-daemon -PsdlDir="$sdl_dir" "$task") || {
    [ "$task" = assembleDebug ] || exit 1
    echo "Gradle falhou neste ambiente; montando APK manualmente (aapt2/d8)..."
    build_apk_manual
}

if [ "$task" = bundleRelease ]; then
    echo "android/app/build/outputs/bundle/release/app-release.aab"
else
    echo "android/app/build/outputs/apk/debug/app-debug.apk"
fi
