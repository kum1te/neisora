#!/usr/bin/env bash
# Compile and link for iPhoneOS. Deployment requires separate signing.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$repo"
src=mobile/native/ios
sdk=$(xcrun --sdk iphoneos --show-sdk-path)
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios="--target=arm64-apple-ios16.0 -isysroot $sdk"
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-mobile --target aarch64-apple-ios
archive="${CARGO_TARGET_DIR:-src-tauri/target}/aarch64-apple-ios/debug/libneisora_mobile.a"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
base=libmpv-xcframeworks_v0.7.5_ios-universal-audio-default
curl -fsSL --proto '=https' --max-time 180 --retry 2 \
    "https://github.com/media-kit/libmpv-darwin-build/releases/download/v0.7.5/$base.tar.gz" -o "$work/mpv.tar.gz"
echo "a57a571767d9aaa78280104809e96223f2c9e4257dc0b9fc659f8a9bd10949d9  $work/mpv.tar.gz" | shasum -a 256 -c -
tar -xzf "$work/mpv.tar.gz" -C "$work"
app="$work/neisora.app"
mkdir -p "$app/Frameworks"
cp -R "$work/$base"/*.xcframework/ios-arm64/*.framework "$app/Frameworks/"
plutil -lint "$src/Info.plist"
cp "$src/Info.plist" "$app/"
xcrun --sdk iphoneos swiftc -swift-version 5 -parse-as-library -sdk "$sdk" -target arm64-apple-ios16.0 \
    -import-objc-header mobile/native/neisora.h "$src"/*.swift "$archive" \
    -F "$app/Frameworks" -framework Mpv -framework Security -framework SystemConfiguration \
    -framework CoreFoundation -framework AVFoundation -framework MediaPlayer -lc++ -lz -liconv \
    -Xlinker -rpath -Xlinker @executable_path/Frameworks -o "$app/neisora"
otool -L "$app/neisora" | grep '@rpath/Mpv.framework/Mpv'
mkdir -p artifacts/mobile-ios
ditto "$app" artifacts/mobile-ios/neisora.app
