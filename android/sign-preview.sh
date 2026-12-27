#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
tools=${BUILD_TOOLS:-${ANDROID_HOME:?}/build-tools/35.0.0}
umask 077
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
key=build/debug.jks
if [[ -n ${ANDROID_DEBUG_KEYSTORE_BASE64:-} ]]; then
  key=$temp/preview.jks
  printf '%s' "$ANDROID_DEBUG_KEYSTORE_BASE64" | base64 --decode >"$key"
  unset ANDROID_DEBUG_KEYSTORE_BASE64
elif [[ ${GITHUB_ACTIONS:-} == true ]]; then
  echo "::warning::No preview signing secret. Testing only, no APK will be published."
  key=$temp/test.jks
fi
if [[ ! -f $key ]]; then
  keytool -genkeypair -keystore "$key" -alias preview -keyalg RSA -keysize 3072 -validity 10000 \
    -storepass android -keypass android -dname 'CN=Eiksy Android Preview'
fi
sign() {
  "$tools/apksigner" sign --ks "$key" --ks-key-alias preview --ks-pass pass:android --out "$2" "$1"
  "$tools/apksigner" verify --print-certs "$2"
  "$tools/zipalign" -c 4 "$2"
  sha256sum "$2"
}
sign build/aligned.apk build/eiksy-android-preview.apk
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
  sign build/previous-aligned.apk build/previous.apk
  if [[ $key == "$temp/preview.jks" ]]; then
    echo 'publish=true' >>"$GITHUB_OUTPUT"
  fi
fi
