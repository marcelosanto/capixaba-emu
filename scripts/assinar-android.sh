#!/bin/sh
# Somente no job de release. A chave nunca entra no diretório do projeto.
set -eu
umask 077
: "${ANDROID_KEYSTORE_BASE64:?Configure ANDROID_KEYSTORE_BASE64}"
: "${ANDROID_KEYSTORE_PASSWORD:?Configure ANDROID_KEYSTORE_PASSWORD}"
: "${ANDROID_KEY_ALIAS:?Configure ANDROID_KEY_ALIAS}"
: "${ANDROID_KEY_PASSWORD:?Configure ANDROID_KEY_PASSWORD}"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 -d > "$dir/upload.keystore"
unset ANDROID_KEYSTORE_BASE64
bt="${ANDROID_HOME:?}/build-tools/36.0.0"
bundle=${1:?AAB de entrada}
apk=${2:?APK sem assinatura e alinhado}
saida=${3:?Prefixo de saída}
mkdir -p "$(dirname "$saida")"
jarsigner -keystore "$dir/upload.keystore" -storepass:env ANDROID_KEYSTORE_PASSWORD \
    -keypass:env ANDROID_KEY_PASSWORD -signedjar "$dir/app.aab" "$bundle" "$ANDROID_KEY_ALIAS"
jarsigner -verify -keystore "$dir/upload.keystore" -storepass:env ANDROID_KEYSTORE_PASSWORD \
    "$dir/app.aab" "$ANDROID_KEY_ALIAS"
"$bt/apksigner" sign --ks "$dir/upload.keystore" --ks-key-alias "$ANDROID_KEY_ALIAS" \
    --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEY_PASSWORD \
    --out "$dir/app.apk" "$apk"
"$bt/apksigner" verify "$dir/app.apk"
"$bt/zipalign" -c -P 16 4 "$dir/app.apk"
mv "$dir/app.aab" "$saida.aab"
mv "$dir/app.apk" "$saida.apk"
