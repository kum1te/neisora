# neisora 2.1.0-alpha.5 · Qt Quick

Use a native C++17 toolchain, CMake 3.21+, a shared Qt 6.10+ installation
with Quick Controls, Multimedia and ShaderTools, Rust and matching libmpv.
Set CMAKE_PREFIX_PATH to the Qt kit prefix and MPV_LIB_DIR to the absolute
library directory if libmpv lives outside the default search paths.
Use an MSVC Qt kit and mpv.lib for Windows MSVC. On macOS use a Qt framework
kit and libmpv.dylib for the build architecture. Linux additionally uses
pkg-config, GIO, dav1d and WebKitGTK 4.1. From the repository root run

```sh
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-qt -p neisora-login
```

Keep both executables together. Runtime Qt libraries, plugins, QML modules,
libmpv and its dependencies must be available. The separate login helper
uses WebView2 on Windows and WKWebView on macOS. Browser import and MPRIS
remain Linux-specific. Run Windows tests in a disposable OS account or VM
because Known Folders can ignore environment overrides.


## Profiles and packages

Development builds and tools/run-qt.sh use neisora-qt-preview. For packaged
builds add `--release --features neisora-qt/stable` to the build command.
These use local.kumite.vesper in the user configuration directory. Never use
a personal profile for automated testing. Use `--check-package` with a
disposable OS account. The check uses the preview profile even in stable builds.

See [the workflow](../../../.github/workflows/qt-dev.yml) for native dependencies,
release packaging and installation checks. Run tools/qt-exit-check.py with
the debug binary on Linux for layout and shutdown tests. A successful package
check does not verify interactive sign-in, physical audio or GPU performance.

## Rebuilding the Qt AppImage locally

Use an extracted, checksum-verified Linux x64 portable bundle.
The builder requires Python 3, patchelf and squashfs-tools with Zstd.

```sh
python3 tools/qt-appimage.py /path/to/linux-bundle release/neisora-qt.AppImage
tools/qt-appimage-container.sh release/neisora-qt.AppImage /path/to/disposable-rootfs
tools/qt-appimage-container.sh release/neisora-qt.AppImage /path/to/disposable-rootfs --playback
```

The rootless bubblewrap check expects a prepared distro tree with desktop
libraries and fonts. It uses extraction, a disposable home, software rendering
and null audio. Check FUSE and device output separately.

## MultiListening checks

The transport and native integration are described in [MULTILISTENING.md](../../../docs/MULTILISTENING.md).
For the two-player synthetic check, build with the development-only feature:

    cargo build --locked --features neisora-qt/ui-fixtures --manifest-path src-tauri/Cargo.toml -p neisora-qt
    python3 tools/qt-multi-playback-check.py src-tauri/target/debug/neisora-qt

The fixture uses isolated profiles, loopback QUIC and null audio. Add --sleep
to exercise a real one-minute timer. Ordinary stable bundles must not enable
ui-fixtures. Internet relay connectivity is tested separately and explicitly.
