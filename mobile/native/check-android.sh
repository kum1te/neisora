#!/usr/bin/env bash
# Link check only. No APK, device playback or redistribution of the test dependency.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
cd "$repo"
bin="${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CC_aarch64_linux_android="$bin/aarch64-linux-android26-clang"
export AR_aarch64_linux_android="$bin/llvm-ar"
resource=$("$CC_aarch64_linux_android" -print-resource-dir)
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--target=aarch64-linux-android26 --sysroot=$bin/../sysroot -resource-dir=$resource"
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-mobile --target aarch64-linux-android
archive="${CARGO_TARGET_DIR:-src-tauri/target}/aarch64-linux-android/debug/libneisora_mobile.a"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
url=https://github.com/media-kit/libmpv-android-audio-build/releases/download/v1.1.9/default-arm64-v8a.jar
curl -fsSL --proto '=https' --max-time 180 --retry 2 "$url" -o "$work/mpv.jar"
echo "4938a4b6f9d209fa1913a673affe758937b2531e2ae2760e895a3beb6e47f320  $work/mpv.jar" | sha256sum -c -
unzip -p "$work/mpv.jar" lib/arm64-v8a/libmpv.so > "$work/libmpv.so"
javac -d "$work" mobile/native/android/NativePlayer.java
"$CC_aarch64_linux_android" -std=c11 -Wall -Wextra -Werror -fPIC -c mobile/native/android/bridge.c -o "$work/bridge.o"
"$CC_aarch64_linux_android" -shared -Wl,--no-undefined -Wl,-u,neisora_mobile_run \
    -Wl,-z,max-page-size=16384 -Wl,--gc-sections -o "$work/libneisora.so" \
    "$work/bridge.o" "$archive" -L"$work" -lmpv -llog -landroid -ldl -lm
"$bin/llvm-nm" -D "$work/libneisora.so" > "$work/symbols"
grep ' T neisora_mobile_run$' "$work/symbols"
grep ' T Java_local_kumite_vesper_NativePlayer_run$' "$work/symbols"
