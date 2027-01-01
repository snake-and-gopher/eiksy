#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
sdk=${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK}
tools=${BUILD_TOOLS:-$sdk/build-tools/35.0.0}
platform=${ANDROID_JAR:-$sdk/platforms/android-35/android.jar}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
mkdir -p build "$out"/{classes,dex,assets}
fetch() {
  local file=build/$1.jar
  if [ ! -f "$file" ]; then
    curl -fsSL --retry 3 "https://repo.maven.apache.org/maven2/$2.jar" -o "$file"
  fi
  echo "$3  $file" | sha256sum -c -
}
fetch ssh com/github/mwiede/jsch/2.28.9/jsch-2.28.9 c474d2eaebc8b7d9ff019d9bec37ede5d8d9a102ceae5fcec39b79cee0402c98
fetch bc org/bouncycastle/bcprov-jdk18on/1.83/bcprov-jdk18on-1.83 82cf3a2af766c3bc874f6d36b9f20a8b99a8f09762dc776e8a227a45d8daaafb
fetch ecj org/eclipse/jdt/ecj/3.40.0/ecj-3.40.0 05cc22a24e7982970f63a405fc6c820bc80b806f27f3c5a6236fc475f8f7152b
xt=../frontend/node_modules/@xterm
cp ../crates/eiksy-core/src/agent/{policy.tsv,session.txt,terminal.txt,files.txt} "$out/assets/"
sed 's/^export function /function /' ../frontend/src/terminalSnapshot.js >"$out/assets/terminalSnapshot.js"
sed 's/^export function /function /' ../frontend/src/sessionDirectory.js >"$out/assets/sessionDirectory.js"
sed 's/^export //' ../frontend/src/sync.js >"$out/assets/sync.js"
cp ../frontend/src/sync.css ../frontend/src/terminalPicker.css "$out/assets/"
cp assets/* "$xt"/xterm/lib/xterm.js "$xt"/xterm/css/xterm.css "$xt"/addon-fit/lib/addon-fit.js "$out/assets/"
cp ../frontend/public/brand/{logo,compact}-dark.svg "$out/assets/"
cp "$xt/xterm/LICENSE" "$out/assets/xterm-license.txt"
cp "$xt/addon-fit/LICENSE" "$out/assets/fit-license.txt"
unzip -p build/ssh.jar 'META-INF/LICENSE*' >"$out/assets/jsch-license.txt"
java -cp build/bc.jar org.bouncycastle.LICENSE >"$out/assets/bc-license.txt"
java -jar build/ecj.jar -proc:none -1.8 -encoding UTF-8 -bootclasspath "$platform:$tools/core-lambda-stubs.jar" -classpath build/ssh.jar:build/bc.jar -d "$out/classes" src/*.java
(cd "$out/classes" && zip -qr ../app.jar .)
for dep in ssh bc; do
  cp build/$dep.jar "$out/$dep.jar"
  zip -qd "$out/$dep.jar" 'META-INF/*' 'module-info.class'
done
"$tools/d8" --min-api 28 --lib "$platform" --output "$out/dex" "$out/"*.jar
cp -R res "$out/res"
mkdir -p "$out/res/drawable-night"
cp ../frontend/public/brand/icon-dark.png "$out/res/drawable-night/brand.png"
cp ../frontend/public/brand/icon-light.png "$out/res/drawable/brand.png"
package_apk() {
  "$tools/aapt" package -f -M "$1" -I "$platform" -S "$out/res" -A "$out/assets" -F "$out/base.apk"
  (cd "$out/dex" && zip -q ../base.apk classes*.dex)
  "$tools/zipalign" -f 4 "$out/base.apk" "$2"
}
# Workflow counters are per workflow. Use seconds since 2020 for the
# install order across pull requests, manual previews and releases.
version=${EIKSY_VERSION:-0.0.0-local}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-local|-ci\.[0-9]+)?$ ]] || exit 1
code=$(( $(date +%s) - 1577836800 ))
(( code > 16 && code <= 2100000000 )) || exit 1
sed -e "s/android:versionCode=\"1\"/android:versionCode=\"$code\"/" \
    -e "s/android:versionName=\"0.0.0-local\"/android:versionName=\"$version\"/" \
    AndroidManifest.xml >"$out/AndroidManifest.xml"
package_apk "$out/AndroidManifest.xml" build/aligned.apk
badging=$("$tools/aapt" dump badging build/aligned.apk)
[[ "$badging" == *"versionCode='$code' versionName='$version'"* ]] || exit 1
echo "Android $version ($code)"
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
  # Same application, lower version for the in-place upgrade test.
  sed -E 's/android:versionCode="[0-9]+"/android:versionCode="16"/' AndroidManifest.xml >"$out/AndroidManifest.xml"
  package_apk "$out/AndroidManifest.xml" build/previous-aligned.apk
else
  ./sign-preview.sh
fi
