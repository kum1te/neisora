"""Build a host Linux native candidate bundle without the Tauri toolchain."""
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
        parser.error('this candidate targets the current Linux host only')
    manifest = ROOT / 'src-tauri/Cargo.toml'
    subprocess.run(['cargo', 'build', '--locked', '--release', '--manifest-path',
                    str(manifest), '-p', 'neisora-native', '-p', 'neisora-login'], cwd=ROOT, check=True)
    metadata = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1',
        '--manifest-path', str(manifest)], cwd=ROOT))
    binary = Path(metadata['target_directory']) / 'release/neisora-native'
    args.output.mkdir(parents=True, exist_ok=True)
    name = f'neisora-native-linux-{platform.machine()}'
    target = args.output / f'{name}.tar.gz'
    with tempfile.TemporaryDirectory(prefix='neisora-package-') as temporary:
        bundle = Path(temporary) / name
        bundle.mkdir()
        shutil.copy2(binary, bundle / 'neisora-native')
        shutil.copy2(binary.with_name('neisora-login'), bundle / 'neisora-login')
        shutil.copy2(ROOT / 'tools/install-native.py', bundle / 'install.py')
        for filename in ('LICENSE', 'COPYRIGHT'):
            shutil.copy2(ROOT / filename, bundle / filename)
        shutil.copy2(ROOT / 'src-tauri/icons/icon.png', bundle / 'local.kumite.vesper.png')
        subprocess.run([sys.executable, str(ROOT / 'tools/prepare-notices.py'),
                        '--target', platform.machine() + '-unknown-linux-gnu',
                        '--package', 'neisora-native', '--output', str(bundle / 'licenses')],
                       cwd=ROOT, check=True)
        subprocess.run([sys.executable, str(ROOT / 'tools/prepare-notices.py'),
                        '--target', platform.machine() + '-unknown-linux-gnu',
                        '--package', 'neisora-login', '--output', str(bundle / 'licenses/login')],
                       cwd=ROOT, check=True)
        (bundle / 'local.kumite.vesper.desktop').write_text(
            '[Desktop Entry]\nType=Application\nName=neisora\n'
            'Exec=neisora-native --production-profile\nIcon=local.kumite.vesper\n'
            'Terminal=false\nCategories=AudioVideo;Audio;Player;\n', encoding='utf-8')
        (bundle / 'README.txt').write_text(
            'Native Linux candidate built and exercised on EndeavourOS x86_64.\n'
            'This is a host candidate, not a universal Linux release.\n'
            'Public YouTube playback/seek and local playback were verified in-process.\n'
            'Google sign-in and account-backed YouTube Music flows still need verification.\n'
            'Requires the host libmpv, libdav1d and graphics/audio libraries.\n'
            'Google login additionally requires host GTK3/WebKitGTK 4.1.\n'
            'neisora-login and browser processes run only during interactive login.\n'
            'Run ./neisora-native for the separate preview profile.\n'
            'Optional user installation: python3 install.py --profile preview\n'
            'Installation defaults to ~/.local; --prefix selects another prefix.\n'
            'Preview mode creates a separate menu entry and keeps the existing\n'
            'application launcher untouched.\n'
            'Use --production-profile only to deliberately select the existing\n'
            'local.kumite.vesper profile. Close the old app first.\n'
            'The desktop file launches neisora-native; use this executable name for\n'
            'per-process VPN routing.\n'
            'No Node, yt-dlp, Tauri or WebKit runtime is bundled in the player.\n', encoding='utf-8')
        temporary_archive = Path(temporary) / target.name
        with tarfile.open(temporary_archive, 'w:gz') as archive:
            archive.add(bundle, arcname=name)
        shutil.copyfile(temporary_archive, target)
    digest = hashlib.sha256(target.read_bytes()).hexdigest()
    target.with_suffix(target.suffix + '.sha256').write_text(
        f'{digest}  {target.name}\n', encoding='ascii')
    print(f'Native candidate: {target}')


if __name__ == '__main__':
    main()
