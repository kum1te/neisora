#!/bin/sh
# Usage: tools/qt-appimage-container.sh IMAGE_OR_PORTABLE_DIR DISPOSABLE_ROOTFS [--playback]
# The rootfs must include the desktop libraries of the distro under test.
set -eu
image=$(realpath "$1")
root=$(realpath "$2")
if test -d "$image"; then
    test -x "$image/neisora"
    target='/tmp/Portable Player'
    command="$target/neisora"
else
    test -x "$image"
    target=/tmp/test.AppImage
    command=$target
fi
test "$root" != / && test -f "$root/etc/os-release"
case "${3:-}" in
    --playback) set -- --capture-dir /tmp/shots ;;
    '') set -- --check-package ;;
    *) exit 2 ;;
esac
# Rootless, read-only OS tree. Do not mount the user's desktop or audio sockets.
# The playback test uses the network for public tracks without credentials.
exec timeout 125 bwrap --unshare-user --unshare-ipc --unshare-pid --unshare-uts \
    --die-with-parent --new-session --ro-bind "$root" / --dev /dev --proc /proc \
    --tmpfs /tmp --tmpfs /run --ro-bind /etc/resolv.conf /etc/resolv.conf \
    --ro-bind "$image" "$target" --clearenv --chdir /tmp \
    --setenv PATH /usr/bin:/usr/sbin:/bin:/sbin --setenv LANG C.UTF-8 \
    --setenv HOME /tmp/home --setenv XDG_CONFIG_HOME /tmp/config \
    --setenv XDG_RUNTIME_DIR /tmp/runtime --setenv APPIMAGE_EXTRACT_AND_RUN 1 \
    --setenv QT_QPA_PLATFORM offscreen --setenv QT_QUICK_BACKEND software \
    --setenv VESPER_MPV_AO null /bin/sh -ec '
        mkdir -m 700 "$HOME" "$XDG_RUNTIME_DIR"
        "$0" --version
        exec "$0" "$@"
    ' "$command" "$@"
