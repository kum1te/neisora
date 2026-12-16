# neisora 2.0.2 sources

The release includes the application source archive and a Linux component inventory.
The 2.0.2 packages were built from [9a0051d](https://github.com/kum1te/neisora/commit/9a0051d905462d7f5e23b1717781767a8671814c).
The release tag adds documentation only. BUILD.txt identifies the build commit. The build matrix and pinned Qt version
are in .github/workflows/qt-dev.yml. The client loads shared Qt and media libraries.
The portable directories allow replacing them with compatible builds.

- Qt 6.10.3, The Qt Company and contributors. See the [Qt source archives](https://download.qt.io/archive/qt/6.10/6.10.3/submodules/) and individual module notices. The distribution includes GPLv3 and LGPL license texts.
- Linux media and bubblewrap sources, checksums and build flags are in tools/qt-linux-media.sh. Ubuntu 22.04 runtime packages are listed in licenses/system-components.txt and fallback/licenses/system-components.txt with binary and source package names and versions. Obtain an exact source via the Ubuntu source archive or https://launchpad.net/ubuntu/+source/PACKAGE/VERSION using the last two columns. Include the Ubuntu patches when rebuilding.
- AppImage [type2-runtime](https://github.com/AppImage/type2-runtime/tree/fedfad51acc2860b2916a1eef32ba4a500ff31ef) and license are identified in tools/qt-appimage.py.
- Windows uses [libmpv](https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210) and the [Vulkan loader](https://github.com/KhronosGroup/Vulkan-Loader) from SDK 1.4.363.0. See tools/qt-ci-windows.ps1 for exact inputs and checksums.
- macOS uses the [Homebrew mpv formula](https://formulae.brew.sh/formula/mpv) and its dependencies.
- Rust crate versions and checksums are in src-tauri/Cargo.lock. Run cargo vendor --locked --manifest-path src-tauri/Cargo.toml to retrieve registry sources. The local glib patch and YouTube challenge assets ship in the source archive. See licenses/ for Rust notices, Inter, Lucide and third-party license texts.
