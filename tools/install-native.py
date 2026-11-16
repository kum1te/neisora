"""Install an extracted native candidate without restarting a running app."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import sys
import tempfile


def atomic_link(target, destination):
    destination.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary = tempfile.mkstemp(prefix='.neisora-link-', dir=destination.parent)
    os.close(descriptor)
    os.unlink(temporary)
    try:
        os.symlink(target, temporary)
        os.replace(temporary, destination)
    finally:
        if os.path.lexists(temporary):
            os.unlink(temporary)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bundle', type=Path, default=Path(__file__).resolve().parent)
    parser.add_argument('--prefix', type=Path, default=Path.home() / '.local')
    parser.add_argument('--profile', choices=('production', 'preview'), default='production')
    args = parser.parse_args()
    if sys.platform != 'linux':
        parser.error('this installer supports the Linux host candidate only')
    bundle = args.bundle.resolve()
    prefix = args.prefix.expanduser().resolve()
    if any(character in str(prefix) for character in '\\"`$%') or any(ord(c) < 32 for c in str(prefix)):
        parser.error('installation prefix contains characters unsupported by Desktop Entry Exec')
    required = ('neisora-native', 'neisora-login', 'LICENSE', 'COPYRIGHT', 'local.kumite.vesper.png',
                'licenses/THIRD_PARTY_NOTICES.txt', 'licenses/dependencies.json',
                'licenses/login/THIRD_PARTY_NOTICES.txt', 'licenses/login/dependencies.json')
    if any(not (bundle / name).is_file() for name in required):
        parser.error('use --bundle with a complete extracted native candidate archive')
    digest = hashlib.sha256()
    for name in required:
        digest.update(name.encode())
        digest.update((bundle / name).read_bytes())
    release_name = digest.hexdigest()[:24]
    install_root = prefix / 'lib/neisora-native'
    install_root.mkdir(parents=True, exist_ok=True)
    release = install_root / release_name
    if not release.exists():
        with tempfile.TemporaryDirectory(prefix='.install-', dir=install_root) as temporary:
            stage = Path(temporary) / 'release'
            stage.mkdir()
            for name in ('neisora-native', 'neisora-login', 'LICENSE', 'COPYRIGHT', 'local.kumite.vesper.png'):
                shutil.copy2(bundle / name, stage / name)
            shutil.copytree(bundle / 'licenses', stage / 'licenses')
            (stage / 'neisora-native').chmod(0o755)
            (stage / 'neisora-login').chmod(0o755)
            os.rename(stage, release)
    atomic_link(release_name, install_root / 'current')
    command = prefix / 'bin/neisora-native'
    atomic_link('../lib/neisora-native/current/neisora-native', command)
    icon = prefix / 'share/icons/hicolor/256x256/apps/local.kumite.vesper.png'
    atomic_link(str(install_root / 'current/local.kumite.vesper.png'), icon)
    applications = prefix / 'share/applications'
    applications.mkdir(parents=True, exist_ok=True)
    preview = args.profile == 'preview'
    option = '' if preview else ' --production-profile'
    desktop_name = 'neisora-native-preview.desktop' if preview else 'local.kumite.vesper.desktop'
    desktop_title = 'neisora native preview' if preview else 'neisora (native)'
    desktop = (
        f'[Desktop Entry]\nType=Application\nName={desktop_title}\n'
        f'Exec="{command}"{option}\nIcon=local.kumite.vesper\n'
        'Terminal=false\nCategories=AudioVideo;Audio;Player;\n'
        'StartupWMClass=local.kumite.vesper\n'
    )
    descriptor, temporary = tempfile.mkstemp(prefix='.neisora-desktop-', dir=applications)
    try:
        with os.fdopen(descriptor, 'w', encoding='utf-8') as output:
            output.write(desktop)
        os.chmod(temporary, 0o644)
        os.replace(temporary, applications / desktop_name)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)
    print(f'Installed native candidate: {command} ({release_name}, {args.profile} profile)')
    print('Existing running processes were not restarted. Previous version directories are retained.')


if __name__ == '__main__':
    main()
