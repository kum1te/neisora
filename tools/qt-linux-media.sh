#!/usr/bin/env bash
# Build the native audio stack against the runner's baseline glibc.
set -euo pipefail
prefix="$RUNNER_TEMP/neisora-media"
mkdir -p "$prefix/licenses" "$prefix/src"
cd "$prefix/src"
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
export LD_LIBRARY_PATH="$prefix/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fetch_source() {
    local name=$1 sha=$2 url=$3
    curl -fsSL --retry 3 --max-time 180 "$url" -o "$name.tar"
    echo "$sha  $name.tar" | sha256sum -c
    mkdir "$name"
    tar xf "$name.tar" --strip-components=1 -C "$name"
    printf '%s  %s\n' "$sha" "$url" >> "$prefix/licenses/sources.txt"
    mkdir "$prefix/licenses/$name"
    find "$name" -maxdepth 1 -type f \( -iname 'license*' -o -iname 'copying*' -o -iname 'copyright*' \) -exec cp {} "$prefix/licenses/$name/" \;
}
fetch_source vulkan-headers e204e0b3c19f622d197df945737f5db913d6621830999b8578d34e80a7c90585 https://codeload.github.com/KhronosGroup/Vulkan-Headers/tar.gz/refs/tags/v1.3.296
export CPATH="$prefix/src/vulkan-headers/include"
fetch_source bubblewrap cfeeb15fcc47d177d195f06fdf0847e93ee3aa6bf46f6ac0a141fa142759e2c3 https://codeload.github.com/containers/bubblewrap/tar.gz/refs/tags/v0.11.0
fetch_source dav1d ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e https://deb.debian.org/debian/pool/main/d/dav1d/dav1d_1.5.5.orig.tar.xz
fetch_source placebo 79120e685a1836344b51b13b6a5661622486a84e4d4a35f6c8d01679a20fbc86 https://deb.debian.org/debian/pool/main/libp/libplacebo/libplacebo_7.349.0.orig.tar.gz
fetch_source ffmpeg 4ac09a40b68b0d5328c195b264ed92021d821bfc26dfba80c3be25c47aec2e3a https://ffmpeg.org/releases/ffmpeg-8.0.4.tar.xz
fetch_source mpv ee21092a5ee427353392360929dc64645c54479aefdb5babc5cfbb5fad626209 https://codeload.github.com/mpv-player/mpv/tar.gz/refs/tags/v0.41.0
build_meson() {
    local name=$1
    shift
    meson setup "$name-build" "$name" --prefix "$prefix" --libdir lib --buildtype release --strip --wrap-mode=nodownload "$@"
    meson install -C "$name-build"
}
build_meson bubblewrap -Dauto_features=disabled -Dbash_completion=disabled
build_meson dav1d -Denable_tools=false -Denable_tests=false
build_meson placebo -Dauto_features=disabled
# Separate SONAMEs from the Qt 6.10 multimedia plugin's FFmpeg 7.
(
    cd ffmpeg
    ./configure --prefix="$prefix" --disable-static --enable-shared --disable-debug \
        --disable-doc --disable-programs --disable-autodetect --enable-openssl --enable-zlib \
        --disable-avdevice --disable-encoders --disable-muxers --enable-muxer=spdif \
        --disable-hwaccels --disable-decoders --enable-decoder='aac,ac3,alac,ape,atrac3,dca,eac3,flac,mp1,mp2,mp3,mp3float,opus,vorbis,wavpack,wmav1,wmav2,wmav3,wmalossless,wmapro,tta,amrnb,amrwb,dsd*,pcm*,adpcm*,mjpeg,png,webp'
    make -s -j"$(nproc)"
    make -s install
)
# Keep load-scripts and ytdl available so the Rust adapter can disable both explicitly.
build_meson mpv -Dauto_features=disabled -Dcplayer=false -Dlibmpv=true -Dlua=lua5.2 -Dgl=disabled \
    -Dpulse=enabled -Dalsa=enabled -Diconv=enabled -Dzlib=enabled
echo "MPV_LIB_DIR=$prefix/lib" >> "$GITHUB_ENV"
echo "PKG_CONFIG_PATH=$PKG_CONFIG_PATH" >> "$GITHUB_ENV"
echo "LD_LIBRARY_PATH=$LD_LIBRARY_PATH" >> "$GITHUB_ENV"
