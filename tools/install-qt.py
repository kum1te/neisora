"""Install the extracted Qt preview alongside the existing desktop application."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import shlex
import stat
import sys
import tempfile


def atomic_link(target, destination):
    destination.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary = tempfile.mkstemp(prefix='.neisora-qt-link-', dir=destination.parent)
    os.close(descriptor)
    os.unlink(temporary)
    try:
        os.symlink(target, temporary)
        os.replace(temporary, destination)
    finally:
        if os.path.lexists(temporary):
            os.unlink(temporary)


def atomic_file(source, destination, mode=None):
    destination.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary = tempfile.mkstemp(prefix='.neisora-qt-file-', dir=destination.parent)
    os.close(descriptor)
    try:
        if isinstance(source, Path):
            shutil.copy2(source, temporary)
        else:
            Path(temporary).write_bytes(source)
        if mode is not None:
            os.chmod(temporary, mode)
        os.replace(temporary, destination)
    finally:
        if os.path.lexists(temporary):
            os.unlink(temporary)


def file_hash(path):
    digest = hashlib.sha256()
    with path.open('rb') as source:
        while chunk := source.read(1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def entry_state(path):
    if path.is_symlink():
        return {'kind': 'link', 'target': os.readlink(path)}
    if not os.path.lexists(path):
        return {'kind': 'absent'}
    if not stat.S_ISREG(path.stat().st_mode):
        raise ValueError(f'not a regular launcher file: {path}')
    return {'kind': 'file', 'sha256': file_hash(path),
            'mode': stat.S_IMODE(path.stat().st_mode)}


def primary_launchers(prefix, restore=False):
    """Switch only launchers; preserve the shared profile and the original files."""
    command = prefix / 'bin/neisora'
    qt_command = prefix / 'bin/neisora-qt'
    desired = {
        'bin/neisora': (f'#!/bin/sh\n# Managed by neisora-qt installer\n'
                        f'exec "{qt_command}" --production-profile "$@"\n', 0o755),
        'share/applications/neisora.desktop': (
            '[Desktop Entry]\nType=Application\nName=neisora\n'
            f'Exec="{command}"\nIcon=neisora-qt-preview\n'
            'Terminal=false\nCategories=AudioVideo;Audio;Player;\n'
            'StartupWMClass=local.kumite.vesper\nX-Neisora-Qt-Managed=true\n', 0o644),
    }
    backup = prefix / 'lib/neisora-qt/primary-backup'
    manifest_path = backup / 'manifest.json'
    if manifest_path.exists():
        if manifest_path.stat().st_size > 16384:
            raise ValueError('invalid primary launcher backup')
        manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
        if manifest.get('version') != 1 or set(manifest.get('entries', {})) != set(desired):
            raise ValueError('invalid primary launcher backup')
        entries = manifest['entries']
        for index, (relative, (content, mode)) in enumerate(desired.items()):
            original = entries[relative]
            if not isinstance(original, dict):
                raise ValueError('invalid primary launcher backup entry')
            if original.get('kind') == 'file' and entry_state(backup / str(index)) != original:
                raise ValueError('primary launcher backup was changed; refusing to overwrite it')
            if original.get('kind') not in ('file', 'link', 'absent'):
                raise ValueError('invalid primary launcher backup entry')
            if original['kind'] == 'link' and (
                    not isinstance(original.get('target'), str) or '\0' in original['target']):
                raise ValueError('invalid primary launcher backup link')
            installed = {'kind': 'file', 'sha256': hashlib.sha256(content.encode()).hexdigest(),
                         'mode': mode}
            # Also accept an unchanged original after an interrupted switch/restore.
            if entry_state(prefix / relative) not in (original, installed):
                raise ValueError(f'launcher changed outside this installer: {prefix / relative}')
    elif restore:
        raise ValueError('no previous launcher backup exists')
    else:
        entries = {relative: entry_state(prefix / relative) for relative in desired}
        backup.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix='.primary-', dir=backup.parent) as temporary:
            stage = Path(temporary) / 'backup'
            stage.mkdir(mode=0o700)
            for index, relative in enumerate(desired):
                if entries[relative]['kind'] == 'file':
                    shutil.copy2(prefix / relative, stage / str(index))
                    if entry_state(stage / str(index)) != entries[relative]:
                        raise ValueError('launcher changed while preparing backup')
            (stage / 'manifest.json').write_text(
                json.dumps({'version': 1, 'entries': entries}), encoding='utf-8')
            os.rename(stage, backup)
    if restore:
        for index, relative in enumerate(desired):
            original, destination = entries[relative], prefix / relative
            if original['kind'] == 'file':
                atomic_file(backup / str(index), destination)
            elif original['kind'] == 'link':
                atomic_link(original['target'], destination)
            elif os.path.lexists(destination):
                destination.unlink()
        # Retain the backup through all replacements, including interrupted restores.
        shutil.rmtree(backup)
        print('Previous neisora launchers restored; profiles and Qt versions retained.')
    else:
        for relative, (content, mode) in desired.items():
            atomic_file(content.encode(), prefix / relative, mode)
        print(f'Primary launcher: {command}; uses the existing application profile.')
        restore_command = ['python3', str(prefix / 'lib/neisora-qt/current/install.py'),
                           '--prefix', str(prefix), '--restore-previous']
        print('To restore the previous launchers: ' + shlex.join(restore_command))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bundle', type=Path, default=Path(__file__).resolve().parent)
    parser.add_argument('--prefix', type=Path, default=Path.home() / '.local')
    parser.add_argument('--login-libs', type=Path,
                        help='trusted private WebKitGTK library tree for hosts without system WebKitGTK')
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument('--primary', action='store_true',
                           help='use Qt for neisora and its menu entry, preserving launchers for rollback')
    selection.add_argument('--restore-previous', action='store_true',
                           help='restore launchers saved by --primary; never changes profiles')
    args = parser.parse_args()
    if sys.platform != 'linux':
        parser.error('this candidate targets Linux only')
    bundle, prefix = args.bundle.resolve(), args.prefix.expanduser().resolve()
    if any(c in str(prefix) for c in '\\"`$%') or any(ord(c) < 32 for c in str(prefix)):
        parser.error('prefix contains characters unsupported by Desktop Entry Exec')
    if args.restore_previous:
        try:
            primary_launchers(prefix, restore=True)
        except (OSError, ValueError, KeyError, TypeError) as error:
            parser.error(str(error))
        return
    command = prefix / 'bin/neisora-qt'
    expected_link = '../lib/neisora-qt/current/neisora-qt'
    if os.path.lexists(command) and (not command.is_symlink() or os.readlink(command) != expected_link):
        parser.error('existing neisora-qt command is not managed by this installer; select another prefix')
    desktop_path = prefix / 'share/applications/neisora-qt-preview.desktop'
    if desktop_path.exists() and 'X-Neisora-Qt-Managed=true' not in desktop_path.read_text(encoding='utf-8'):
        parser.error('existing Qt preview launcher is not managed by this installer; select another prefix')
    required = ('neisora-qt', 'neisora-login', 'install.py', 'LICENSE', 'COPYRIGHT',
                'local.kumite.vesper.png', 'SYSTEM-DEPENDENCIES.txt',
                'licenses/THIRD_PARTY_NOTICES.txt', 'licenses/dependencies.json',
                'licenses/login/THIRD_PARTY_NOTICES.txt', 'licenses/login/dependencies.json')
    if any(not (bundle / name).is_file() for name in required):
        parser.error('select a complete extracted Qt candidate with --bundle')
    digest = hashlib.sha256()
    for name in required:
        digest.update(name.encode())
        digest.update((bundle / name).read_bytes())
    runtime = args.login_libs.resolve() if args.login_libs else None
    if runtime:
        if not Path('/usr/bin/bwrap').is_file() or not all((runtime / name).is_file() for name in (
            'libwebkit2gtk-4.1.so.0', 'libjavascriptcoregtk-4.1.so.0',
            'webkit2gtk-4.1/WebKitWebProcess', 'webkit2gtk-4.1/WebKitNetworkProcess',
        )):
            parser.error('private login needs bubblewrap and a complete WebKitGTK 4.1 library tree')
        for path in sorted(runtime.rglob('*')):
            if path.is_symlink() or not (path.is_dir() or path.is_file()):
                parser.error('use regular files in the private login library tree')
            if path.is_file():
                digest.update(str(path.relative_to(runtime)).encode())
                digest.update(file_hash(path).encode())
    version = digest.hexdigest()[:24]
    install_root = prefix / 'lib/neisora-qt'
    install_root.mkdir(parents=True, exist_ok=True)
    release = install_root / version
    if not release.exists():
        with tempfile.TemporaryDirectory(prefix='.install-', dir=install_root) as temporary:
            stage = Path(temporary) / 'release'
            stage.mkdir()
            for name in required:
                if '/' not in name:
                    shutil.copy2(bundle / name, stage / name)
            shutil.copytree(bundle / 'licenses', stage / 'licenses')
            for name in ('neisora-qt', 'neisora-login'):
                (stage / name).chmod(0o755)
            if runtime:
                # The WebKit subprocess path is compiled into the distro library.
                # Mount its private files only for the explicit login process.
                shutil.copytree(runtime, stage / 'login-libs')
                helper = stage / 'neisora-login'
                helper.rename(stage / 'neisora-login.bin')
                helper.write_text(
                    '#!/bin/sh\nset -eu\nbase=${0%/*}\n'
                    'if [ -x /usr/lib/webkit2gtk-4.1/WebKitWebProcess ]; then\n'
                    '  exec "$base/neisora-login.bin"\nfi\n'
                    'exec /usr/bin/bwrap --die-with-parent --bind / / --dev-bind /dev /dev '
                    '--proc /proc --overlay-src /usr/lib --overlay-src "$base/login-libs" '
                    '--ro-overlay /usr/lib -- "$base/neisora-login.bin"\n', encoding='utf-8')
                helper.chmod(0o755)
            os.rename(stage, release)
    atomic_link(version, install_root / 'current')
    command = prefix / 'bin/neisora-qt'
    atomic_link('../lib/neisora-qt/current/neisora-qt', command)
    atomic_link(str(install_root / 'current/local.kumite.vesper.png'),
                prefix / 'share/icons/hicolor/256x256/apps/neisora-qt-preview.png')
    applications = prefix / 'share/applications'
    applications.mkdir(parents=True, exist_ok=True)
    desktop = (
        '[Desktop Entry]\nType=Application\nName=neisora (Qt RC11)\n'
        f'Exec="{command}"\nIcon=neisora-qt-preview\n'
        'Terminal=false\nCategories=AudioVideo;Audio;Player;\n'
        'StartupWMClass=local.kumite.vesper\nX-Neisora-Qt-Managed=true\n'
    )
    descriptor, temporary = tempfile.mkstemp(prefix='.neisora-qt-desktop-', dir=applications)
    try:
        with os.fdopen(descriptor, 'w', encoding='utf-8') as output:
            output.write(desktop)
        os.chmod(temporary, 0o644)
        os.replace(temporary, applications / 'neisora-qt-preview.desktop')
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)
    print(f'Installed Qt RC11: {command} ({version})')
    print('The original launcher, profile and previous Qt versions are retained.')
    if args.primary:
        try:
            primary_launchers(prefix)
        except (OSError, ValueError, KeyError, TypeError) as error:
            parser.error(str(error))


if __name__ == '__main__':
    main()
