#!/usr/bin/env bash
# Đóng gói ứng dụng giả bằng công cụ trong Android SDK, không cần Gradle.
set -euo pipefail
cd "$(dirname "$0")"
out=${1:?thư mục kết quả}; mkdir -p "$out/classes"
tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
jar=$(ls -d "$ANDROID_HOME"/platforms/android-3[4-6]/android.jar | sort -V | tail -1)
javac -source 11 -target 11 -nowarn -cp "$jar" -d "$out/classes" Form.java Browser.java
"$tools/d8" --min-api 28 --lib "$jar" --output "$out" $(find "$out/classes" -name '*.class')
"$tools/aapt2" link -I "$jar" --manifest AndroidManifest.xml -o "$out/raw.apk"
(cd "$out" && zip -q raw.apk classes.dex)
"$tools/zipalign" -f 4 "$out/raw.apk" "$out/test.apk"
[ -f "$out/test.keystore" ] || keytool -genkeypair -keystore "$out/test.keystore" -storepass 123456 -alias t -keyalg RSA -validity 1000 -dname CN=test
"$tools/apksigner" sign --ks "$out/test.keystore" --ks-pass pass:123456 "$out/test.apk"
