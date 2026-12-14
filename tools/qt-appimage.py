"""Pack an extracted Qt Linux tester bundle as a Type 2 AppImage (x86_64)."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from appimage_policy import HOST_LIBRARIES
from runtime_download import fetch
from qt_linux_abi import GIO_HOST_LIBRARIES

ROOT = Path(__file__).resolve().parents[1]
COMMIT = 'fedfad51acc2860b2916a1eef32ba4a500ff31ef'
RUNTIME = '617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46'
LICENSE = 'aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1'


def executable(path, text):
    path.write_text(text, encoding='utf-8')
    path.chmod(0o755)


def prepare(app, source, arch):
    # Only use unpacked, verified tester artifacts. Keep the system GTK
    # helper separate from the player's Qt and FFmpeg dependency tree.
    for name in ('lib', 'qml', 'plugins', 'licenses'):
        shutil.copytree(source / name, app / name)
    for name in ('BUILD.txt', 'README.txt', 'neisora-qt', 'neisora-login.bin', 'qt.conf'):
        shutil.copy2(source / name, app)
    for name in HOST_LIBRARIES | GIO_HOST_LIBRARIES:
        (app / 'lib' / name).unlink(missing_ok=True)
    for item in [app / 'neisora-qt', *app.rglob('*.so*')]:
        if not item.is_file():
            continue
        with item.open('rb') as f:
            if f.read(4) != b'\x7fELF':
                continue
        relative = os.path.relpath(app / 'lib', item.parent)
        rpath = '$ORIGIN' if relative == '.' else '$ORIGIN/' + relative
        subprocess.run(['patchelf', '--set-rpath', rpath, item], check=True)
    if (source / 'fallback').is_dir():
        shutil.copytree(source / 'fallback', app / 'fallback')
        shutil.copy2(source / 'neisora-login', app)
    elif arch:
        if any((source / name).read_bytes() != (arch / path).read_bytes()
               for name, path in [('BUILD.txt', 'BUILD.txt'), ('neisora-qt', 'runtime/neisora-qt'),
                                  ('neisora-login.bin', 'runtime/neisora-login.bin')]):
            raise ValueError('Linux and Arch builds differ')
        target = app / 'arch-login'
        for folder in ('bin', 'lib', 'overlay', 'schemas'):
            shutil.copytree(arch / 'runtime' / folder, target / folder,
                            ignore=shutil.ignore_patterns('libQt6*', 'libmpv.so*'))
        shutil.copy2(arch / 'runtime/neisora-login', target)
        (target / 'neisora-login.bin').symlink_to('../neisora-login.bin')
        shutil.copytree(arch / 'licenses', target / 'licenses')
    if not (app / 'neisora-login').exists():
        executable(app / 'neisora-login', '''#!/bin/sh
set -eu
unset LD_LIBRARY_PATH QT_PLUGIN_PATH QML_IMPORT_PATH
base=$(dirname "$(readlink -f "$0")")
if [ -e /etc/arch-release ] && [ -x "$base/arch-login/neisora-login" ] && [ ! -e /usr/lib/libwebkit2gtk-4.1.so.0 ]; then
    exec "$base/arch-login/neisora-login" "$@"
fi
exec "$base/neisora-login.bin" "$@"
''')
    executable(app / 'AppRun', '''#!/bin/sh
set -eu
base=$(dirname "$(readlink -f "$0")")
unset LD_LIBRARY_PATH QT_QPA_PLATFORM_PLUGIN_PATH QML2_IMPORT_PATH
export QT_PLUGIN_PATH="$base/plugins" QML_IMPORT_PATH="$base/qml"
exec "$base/neisora-qt" "$@"
''')
    (app / 'local.kumite.vesper.desktop').write_text('''[Desktop Entry]
Type=Application
Name=neisora
Exec=AppRun
Icon=local.kumite.vesper
Categories=AudioVideo;Audio;Player;
Terminal=false
''')
    shutil.copy2(ROOT / 'src-tauri/icons/icon.png', app / 'local.kumite.vesper.png')
    (app / '.DirIcon').symlink_to('local.kumite.vesper.png')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--arch', type=Path, help='matching extracted Arch bundle for optional WebKit')
    args = parser.parse_args()
    runtime = fetch('https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64',
                    'qt-runtime-' + COMMIT, RUNTIME)
    license_file = fetch(f'https://raw.githubusercontent.com/AppImage/type2-runtime/{COMMIT}/LICENSE',
                         'qt-license-' + COMMIT, LICENSE)
    with tempfile.TemporaryDirectory(dir=args.output.parent) as temp:
        app = Path(temp) / 'AppDir'
        prepare(app, args.source, args.arch)
        shutil.copyfile(license_file, app / 'licenses/AppImage-runtime.txt')
        (app / 'licenses/AppImage-source.txt').write_text(
            f'https://github.com/AppImage/type2-runtime/tree/{COMMIT}\nSHA256 {RUNTIME}\n')
        image = Path(temp) / 'test.AppImage'
        squash = Path(temp) / 'data.squashfs'
        subprocess.run(['mksquashfs', app, squash,
                        '-noappend', '-all-root', '-no-xattrs', '-comp', 'zstd', '-b', '1M',
                        '-no-progress', '-processors', '4'], check=True)
        shutil.copyfile(runtime, image)
        with image.open('ab') as dest, squash.open('rb') as src:
            shutil.copyfileobj(src, dest)
        with image.open('rb') as f:
            if hashlib.sha256(f.read(runtime.stat().st_size)).hexdigest() != RUNTIME:
                raise RuntimeError('Runtime changed during packing')
        image.chmod(0o755)
        subprocess.run([image.resolve(), '--version'], check=True, timeout=30)
        image.replace(args.output)


if __name__ == '__main__':
    main()
