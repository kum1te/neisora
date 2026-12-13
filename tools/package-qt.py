"""Package the Qt candidate for the current Linux host, using its system libraries."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=ROOT / 'release')
    args = parser.parse_args()
    if sys.platform != 'linux':
        parser.error('build this candidate on its target Linux host')
    manifest = ROOT / 'src-tauri/Cargo.toml'
    subprocess.run(['cargo', 'build', '--locked', '--release', '--manifest-path', str(manifest),
                    '-p', 'neisora-qt', '-p', 'neisora-login'], cwd=ROOT, check=True)
    metadata = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1',
        '--manifest-path', str(manifest)], cwd=ROOT))
    binary = Path(metadata['target_directory']) / 'release/neisora-qt'
    if any(hook in binary.read_bytes() for hook in (b'presentFixture', b'captureFixture', b'releaseFixtureGraphics')):
        raise RuntimeError('refusing to package a build containing presentation injection hooks')
    qt_version = subprocess.check_output(['pkg-config', '--modversion', 'Qt6Core'], text=True).strip()
    args.output.mkdir(parents=True, exist_ok=True)
    version = next(p['version'] for p in metadata['packages'] if p['name'] == 'neisora-qt')
    if subprocess.check_output([binary, '--version'], text=True).strip() != f'neisora-qt {version}':
        raise RuntimeError('Qt candidate version mismatch')
    name = f'neisora-qt-{version}-linux-{platform.machine()}'
    archive_path = args.output / f'{name}.tar.gz'
    with tempfile.TemporaryDirectory(prefix='neisora-qt-package-') as temporary:
        bundle = Path(temporary) / name
        bundle.mkdir()
        # Explicit inventory: never copy a profile, runtime log or the working tree.
        for source, target in [
            (binary, 'neisora-qt'), (binary.with_name('neisora-login'), 'neisora-login'),
            (ROOT / 'tools/install-qt.py', 'install.py'), (ROOT / 'LICENSE', 'LICENSE'),
            (ROOT / 'COPYRIGHT', 'COPYRIGHT'),
            (ROOT / 'src-tauri/icons/icon.png', 'local.kumite.vesper.png'),
        ]:
            shutil.copy2(source, bundle / target)
        target = subprocess.check_output(['rustc', '-vV'], text=True).split('host: ', 1)[1].splitlines()[0]
        for package, destination in [('neisora-qt', 'licenses'), ('neisora-login', 'licenses/login')]:
            subprocess.run([sys.executable, str(ROOT / 'tools/prepare-notices.py'),
                            '--target', target, '--package', package,
                            '--output', str(bundle / destination)], cwd=ROOT, check=True)
        shutil.copy2(ROOT / 'src-tauri/crates/qt-shell/native/fonts/Inter-OFL.txt',
                     bundle / 'licenses/Inter-OFL.txt')
        (bundle / 'SYSTEM-DEPENDENCIES.txt').write_text(
            'This host candidate dynamically links system libraries; they are not bundled.\n'
            f'Built on {platform.freedesktop_os_release()["NAME"]}. Other distributions have not been validated.\n'
            f'Built against Qt {qt_version}; use matching host Qt libraries and QML plugins.\n'
            'Rebuilding from source requires Qt 6.10 or newer. Modules: Core/Gui/Qml/\n'
            'Quick/QuickControls2/Multimedia and QML modules\n'
            'QtQuick.Controls, Layouts, Effects, Shapes, Dialogs and QtQuick.Window;\n'
            'Qt SVG image support, the xcb/Wayland platform plugins, GLib, libmpv,\n'
            'OpenGL 3.3 / OpenGL ES 3.0 or a supported RHI backend such as Vulkan,\n'
            'libdav1d and their system graphics/audio dependencies.\n'
            'On Arch: qt6-base qt6-declarative qt6-svg qt6-multimedia qt6-wayland glib2 mpv dav1d.\n'
            'Google login additionally requires system GTK3, WebKitGTK 4.1 and Soup3.\n'
            'Qt: https://code.qt.io/cgit/qt/ (LGPL-3.0/GPL licenses by module).\n'
            'mpv: https://github.com/mpv-player/mpv (see the system package license).\n'
            'System libraries retain their own licenses and corresponding sources.\n', encoding='utf-8')
        (bundle / 'README.txt').write_text(
            f'neisora Qt Quick {version} for this Linux host.\n'
            'Run ./neisora-qt, or install alongside the original with:\n'
            'python3 install.py\n'
            'Installation defaults to ~/.local; --prefix selects another prefix.\n'
            'The menu entry uses the separate preview profile; existing launchers remain.\n'
            'Optional primary launchers: python3 install.py --primary\n'
            'This uses the existing application profile; close the previous shell first.\n'
            'Restore saved launchers: python3 install.py --restore-previous\n'
            'Launcher rollback retains profiles and installed Qt versions.\n'
            'QML, icons and visualizer shaders are embedded in neisora-qt.\n'
            'See SYSTEM-DEPENDENCIES.txt for required host Qt/audio libraries.\n'
            'Ordinary playback runs in one process named neisora-qt for VPN routing.\n'
            'Only explicit Google login starts neisora-login and browser helper processes.\n'
            'Successful Google sign-in/account writes still need live verification.\n'
            '--production-profile explicitly uses local.kumite.vesper instead of preview.\n'
            'Close the previous shell first. Linux WebKitGTK UI preferences are imported\n'
            'once from the application storage; the old database remains unchanged.\n'
            'Profile restore/import was verified with disposable synthetic data only.\n'
            'Own application code: GPL-3.0-only; see LICENSE, COPYRIGHT and licenses/.\n', encoding='utf-8')
        temporary_archive = Path(temporary) / archive_path.name
        with tarfile.open(temporary_archive, 'w:gz') as archive:
            archive.add(bundle, arcname=name)
        shutil.copyfile(temporary_archive, archive_path)
    digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
    archive_path.with_suffix(archive_path.suffix + '.sha256').write_text(
        f'{digest}  {archive_path.name}\n', encoding='ascii')
    print(f'Qt host candidate: {archive_path}')


if __name__ == '__main__':
    main()
