#!/usr/bin/env bash
# Private arm64 device test build. Never sign this with a release key.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$repo"
src=mobile/native/android
sdk=${ANDROID_HOME:?Set ANDROID_HOME}
tools=${BUILD_TOOLS:-$sdk/build-tools/35.0.0}
platform=${ANDROID_JAR:-$sdk/platforms/android-35/android.jar}
out="$repo/artifacts/mobile-android"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$out" "$work/classes" "$work/package"
export ANDROID_STAGE="$work/package"
bash mobile/native/check-android.sh
"$tools/aapt2" compile --dir "$src/res" -o "$work/res.zip"
flags=()
if [[ ${ANDROID_ABI:-arm64-v8a} == x86_64 ]]; then flags+=(--debug-mode); fi
"$tools/aapt2" link "${flags[@]}" -I "$platform" --manifest "$src/AndroidManifest.xml" \
    -o "$work/base.apk" "$work/res.zip"
javac -encoding UTF-8 --release 11 -cp "$platform" -d "$work/classes" "$src"/*.java
jar cf "$work/app.jar" -C "$work/classes" .
"$tools/d8" --min-api 26 --lib "$platform" --output "$work/package" "$work/app.jar"
python3 - "$work" <<'PY'
from pathlib import Path
import sys, zipfile
base = Path(sys.argv[1])
root = base / "package"
with zipfile.ZipFile(base / "base.apk", "a", compression=zipfile.ZIP_DEFLATED) as apk:
    for file in sorted(root.rglob("*")):
        if file.is_file():
            apk.write(file, file.relative_to(root))
PY
"$tools/zipalign" -f -P 16 4 "$work/base.apk" "$work/aligned.apk"
key=${NEISORA_DEBUG_KEY:-$out/debug.keystore}
if [[ ! -f $key ]]; then
    keytool -genkeypair -keystore "$key" -alias androiddebugkey -keyalg RSA -keysize 2048 \
        -validity 3650 -storepass android -keypass android -dname "CN=Android Debug,O=neisora,C=US"
fi
apk="$out/neisora-${ANDROID_ABI:-arm64}-debug.apk"
"$tools/apksigner" sign --ks "$key" --ks-key-alias androiddebugkey --ks-pass pass:android \
    --key-pass pass:android --out "$apk" "$work/aligned.apk"
"$tools/apksigner" verify --verbose "$apk"
"$tools/zipalign" -c -P 16 4 "$apk"
"$tools/aapt2" dump badging "$apk" | grep -E "^(package:|native-code:|launchable-activity:)"
