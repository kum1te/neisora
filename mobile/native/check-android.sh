#!/usr/bin/env bash
# Link check by default. The private debug APK builder supplies a staging directory.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
cd "$repo"
bin="${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin"
abi=${ANDROID_ABI:-arm64-v8a}
case "$abi" in
    arm64-v8a) target=aarch64-linux-android; hash=4938a4b6f9d209fa1913a673affe758937b2531e2ae2760e895a3beb6e47f320 ;;
    x86_64) target=x86_64-linux-android; hash=9837c71de3883d70f07eadf91ea7f6b7131e4f4d94ba2569fff35cc3ce3e9810 ;;
    *) echo "Unsupported ABI" >&2; exit 1 ;;
esac
compiler="$bin/${target}26-clang"
resource=$("$compiler" -print-resource-dir)
suffix=${target//-/_}
export "CC_$suffix=$compiler" "AR_$suffix=$bin/llvm-ar"
export "BINDGEN_EXTRA_CLANG_ARGS_$suffix=--target=${target}26 --sysroot=$bin/../sysroot -resource-dir=$resource"
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-mobile --target "$target"
archive="${CARGO_TARGET_DIR:-src-tauri/target}/$target/debug/libneisora_mobile.a"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
url=https://github.com/media-kit/libmpv-android-audio-build/releases/download/v1.1.9/default-$abi.jar
if [[ -n ${MPV_JAR:-} ]]; then
    cp "$MPV_JAR" "$work/mpv.jar"
else
    curl -fsSL --proto '=https' --max-time 180 --retry 2 "$url" -o "$work/mpv.jar"
fi
echo "$hash  $work/mpv.jar" | sha256sum -c -
unzip -p "$work/mpv.jar" "lib/$abi/libmpv.so" > "$work/libmpv.so"
javac -d "$work" mobile/native/android/NativePlayer.java
"$compiler" -std=c11 -Wall -Wextra -Werror -fPIC -c mobile/native/android/bridge.c -o "$work/bridge.o"
"$compiler" -shared -Wl,--no-undefined -Wl,-u,neisora_mobile_run \
    -Wl,-z,max-page-size=16384 -Wl,--gc-sections -o "$work/libneisora.so" \
    "$work/bridge.o" "$archive" -L"$work" -lmpv -llog -landroid -ldl -lm
"$bin/llvm-nm" -D "$work/libneisora.so" > "$work/symbols"
grep ' T neisora_mobile_run$' "$work/symbols"
grep ' T Java_local_kumite_vesper_NativePlayer_run$' "$work/symbols"
if [[ -n ${ANDROID_STAGE:-} ]]; then
    mkdir -p "$ANDROID_STAGE/lib/$abi"
    "$bin/llvm-strip" --strip-unneeded "$work/libneisora.so"
    cp "$work/libneisora.so" "$work/libmpv.so" "$ANDROID_STAGE/lib/$abi/"
fi
