#!/usr/bin/env bash
# Run once from a trusted developer machine with repository admin access.
set -euo pipefail
cd "$(dirname "$0")"
repo=snake-and-gopher/eiksy
secret=ANDROID_DEBUG_KEYSTORE_BASE64
names=$(gh secret list --repo "$repo" --json name --jq '.[].name')
if grep -Fxq "$secret" <<<"$names"; then
  echo "Signing secret already set. Refusing to replace it." >&2
  exit 1
fi
umask 077
mkdir -p build
key=build/debug.jks
if [[ ! -f $key ]]; then
  keytool -genkeypair -keystore "$key" -alias preview -keyalg RSA -keysize 3072 -validity 10000 \
    -storepass android -keypass android -dname 'CN=Eiksy Android Preview'
fi
keytool -list -keystore "$key" -storepass android -alias preview
base64 <"$key" | tr -d '\n' | gh secret set "$secret" --repo "$repo"
echo "Back up android/build/debug.jks securely before cleaning the build directory."
