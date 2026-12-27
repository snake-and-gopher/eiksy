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
cp ../crates/eiksy-core/src/agent/{policy.tsv,session.txt,terminal.txt} "$out/assets/"
sed 's/^export function /function /' ../frontend/src/terminalSnapshot.js >"$out/assets/terminalSnapshot.js"
sed 's/^export function /function /' ../frontend/src/sessionDirectory.js >"$out/assets/sessionDirectory.js"
cp ../frontend/src/terminalPicker.css "$out/assets/"
cp ../frontend/public/logo.png "$out/assets/"
cp assets/* "$xt"/xterm/lib/xterm.js "$xt"/xterm/css/xterm.css "$xt"/addon-fit/lib/addon-fit.js "$out/assets/"
cp "$xt/xterm/LICENSE" "$out/assets/xterm-license.txt"
cp "$xt/addon-fit/LICENSE" "$out/assets/fit-license.txt"
unzip -p build/ssh.jar 'META-INF/LICENSE*' >"$out/assets/jsch-license.txt"
java -cp build/bc.jar org.bouncycastle.LICENSE >"$out/assets/bc-license.txt"
java -jar build/ecj.jar -proc:none -1.8 -encoding UTF-8 -bootclasspath "$platform:$tools/core-lambda-stubs.jar" -classpath build/ssh.jar -d "$out/classes" src/*.java
(cd "$out/classes" && zip -qr ../app.jar .)
for dep in ssh bc; do
  cp build/$dep.jar "$out/$dep.jar"
  zip -qd "$out/$dep.jar" 'META-INF/*' 'module-info.class'
done
"$tools/d8" --min-api 28 --lib "$platform" --output "$out/dex" "$out/"*.jar
"$tools/aapt" package -f -M AndroidManifest.xml -I "$platform" -S res -A "$out/assets" -F "$out/base.apk"
(cd "$out/dex" && zip -q ../base.apk classes*.dex)
"$tools/zipalign" -f 4 "$out/base.apk" "$out/aligned.apk"
if [ ! -f build/debug.jks ]; then
  keytool -genkeypair -keystore build/debug.jks -alias preview -keyalg RSA -keysize 2048 -validity 3650 \
    -storepass android -keypass android -dname 'CN=Eiksy Android Preview'
fi
apk=build/eiksy-android-preview.apk
"$tools/apksigner" sign --ks build/debug.jks --ks-pass pass:android --out "$apk" "$out/aligned.apk"
"$tools/apksigner" verify --verbose "$apk"
"$tools/zipalign" -c 4 "$apk"
sha256sum "$apk"
