#!/usr/bin/env bash
# Builds the signed app and puts it in android/dist, from where the release workflow adds it to a GitHub release. Raise versionCode and versionName in app/build.gradle.kts first.
# Needs SM_ANDROID_KEYS (the folder with the signing key), JAVA_HOME and ANDROID_HOME.
set -euo pipefail
cd "$(dirname "$0")"
: "${SM_ANDROID_KEYS:?Set SM_ANDROID_KEYS to the folder with scanner-map.p12 and password.txt}"
./gradlew --console=plain -q testDebugUnitTest lintDebug assembleRelease
out=dist
mkdir -p "$out"
cp app/build/outputs/apk/release/app-release.apk "$out/scanner-map.apk"
value() { grep -oE "^ +$1 = \"?[0-9.]+" app/build.gradle.kts | grep -oE '[0-9.]+$'; }
sum=$(sha256sum "$out/scanner-map.apk" | cut -d' ' -f1)
printf '{ "versionCode": %s, "versionName": "%s", "minSdk": %s, "size": %s, "sha256": "%s" }\n' \
  "$(value versionCode)" "$(value versionName)" "$(value minSdk)" "$(wc -c < "$out/scanner-map.apk" | tr -d ' ')" "$sum" > "$out/version.json"
cat "$out/version.json"
