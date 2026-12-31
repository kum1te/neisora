"""Build and smoke-test native release archives on disposable GitHub runners."""
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

root = Path.cwd()
shell = root / 'src-tauri/crates/qt-shell'
qml = shell / 'qml'
system = platform.system()
win = system == 'Windows'
mac = system == 'Darwin'
suffix = '.exe' if win else ''
qt = Path(os.environ['QT_ROOT_DIR'])
tag = 'neisora-2.1.0-alpha.7'
out = root / 'distribution'
bundle = out / tag
app = bundle / 'neisora.app'
contents = app / 'Contents'
binary = contents / 'MacOS' if mac else bundle
program = binary / ('neisora.exe' if win else 'neisora-qt')
helper = binary / ('neisora-login' + suffix)
updater = binary / ('neisora-update' + suffix)


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def windows():
    for name in ('libmpv-2.dll', 'vulkan-1.dll'):
        shutil.copy2(Path(os.environ['MPV_LIB_DIR']) / name, binary)
    run(qt / 'bin/windeployqt.exe', '--release', '--qmldir', qml,
        '--no-translations', '--no-compiler-runtime', program)
    (binary / 'qt.conf').write_text('[Paths]\nPrefix=.\nPlugins=.\nQmlImports=qml\n', encoding='ascii')
    for required in ('platforms/qwindows.dll', 'Qt6Core.dll', 'Qt6Gui.dll', 'neisora-login.exe', 'neisora-update.exe'):
        if not (binary / required).is_file():
            raise RuntimeError(f'Missing Windows runtime component: {required}')
    vswhere = Path(os.environ['ProgramFiles(x86)']) / 'Microsoft Visual Studio/Installer/vswhere.exe'
    vs = Path(output(vswhere, '-latest', '-products', '*', '-property', 'installationPath'))
    crt = sorted(vs.glob('VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT'))[-1]
    for dll in crt.glob('*.dll'):
        shutil.copy2(dll, binary)
    if not (binary / 'msvcp140.dll').is_file():
        raise RuntimeError('Missing MSVC redistributable')


def macos():
    resources = contents / 'Resources'
    resources.mkdir()
    with tempfile.TemporaryDirectory() as tmp:
        icons = Path(tmp) / 'neisora.iconset'
        icons.mkdir()
        for size in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                pixels = str(size * scale)
                label = f'icon_{size}x{size}' + ('@2x' if scale == 2 else '')
                run('sips', '-z', pixels, pixels, root / 'src-tauri/icons/icon.png',
                    '--out', icons / (label + '.png'))
        run('iconutil', '-c', 'icns', icons, '-o', resources / 'neisora.icns')
    with (contents / 'Info.plist').open('wb') as f:
        plistlib.dump(dict(CFBundleName='neisora', CFBundleDisplayName='neisora',
            CFBundleIconFile='neisora.icns', CFBundleExecutable=program.name, CFBundleIdentifier='local.kumite.vesper',
            CFBundlePackageType='APPL', CFBundleVersion=os.environ['GITHUB_RUN_NUMBER'],
            CFBundleShortVersionString="2.1.0", NSHighResolutionCapable=True), f)
    # QtQuick can pull in QtSql. neisora uses bundled SQLite via Rust and
    # does not need the commercial Mimer, ODBC or PostgreSQL client drivers.
    drivers = qt / 'plugins/sqldrivers'
    with tempfile.TemporaryDirectory(dir=qt) as temp:
        hidden = Path(temp) / drivers.name
        if drivers.exists():
            drivers.rename(hidden)
        try:
            run(qt / 'bin/macdeployqt', app, f'-qmldir={qml}', f'-executable={helper}', f'-executable={updater}',
                '-no-strip', '-always-overwrite')
        finally:
            if hidden.exists():
                hidden.rename(drivers)
    frameworks = contents / 'Frameworks'
    # Homebrew dependencies may still reference absolute Cellar paths.
    pending = [program, helper, updater, *contents.rglob('*.dylib')]
    seen = set()
    while pending:
        lib = pending.pop()
        if lib in seen or lib.is_symlink():
            continue
        seen.add(lib)
        changes = []
        for line in output('otool', '-L', lib).splitlines()[1:]:
            path = line.strip().split(' (compatibility')[0]
            if not path.startswith(('/opt/homebrew/', '/usr/local/')):
                continue
            dest = frameworks / Path(path).name
            if dest == lib:
                continue
            if not dest.exists():
                shutil.copy2(path, dest)
                pending.append(dest)
            changes.extend(['-change', path, '@executable_path/../Frameworks/' + dest.name])
        if lib == program:
            commands = output('otool', '-l', program)
            if not re.search(r'path @(executable|loader)_path/\.\./Frameworks/? ', commands):
                changes.extend(['-add_rpath', '@executable_path/../Frameworks'])
            for path in re.findall(r'path (/Users/[^\n]+) \(offset', commands):
                changes.extend(['-delete_rpath', path])
        if changes:
            lib.chmod(0o755)
            run('install_name_tool', *changes, lib)
    for lib in sorted(seen):
        if lib.suffix == '.dylib' or lib in (helper,updater):
            run('codesign', '--force', '--sign', '-', lib)
    run('codesign', '--force', '--deep', '--sign', '-', app)
    run('codesign', '--verify', '--deep', '--strict', app)


def linux():
    from qt_linux_abi import GIO_HOST_LIBRARIES, collect_notices, verify_baseline

    shutil.copytree(Path(os.environ['MPV_LIB_DIR']).parent / 'licenses', bundle / 'licenses/media')
    libs = bundle / 'lib'
    libs.mkdir()
    (binary / 'qt.conf').write_text('[Paths]\nPrefix=.\nPlugins=plugins\nQmlImports=qml\n')
    for name in ('Qt', 'QtQml', 'QtQuick'):
        if (qt / 'qml' / name).is_dir():
            shutil.copytree(qt / 'qml' / name, bundle / 'qml' / name,
                            ignore=shutil.ignore_patterns('*.debug', '*.qmltypes'))
    for name in ('platforms', 'imageformats', 'iconengines', 'wayland*', 'xcbglintegrations',
                 'multimedia', 'tls', 'platforminputcontexts', 'networkinformation'):
        for folder in (qt / 'plugins').glob(name):
            for plugin in folder.glob('*.so'):
                target = bundle / 'plugins' / folder.name
                target.mkdir(parents=True, exist_ok=True)
                shutil.copy2(plugin, target)
    # Audio libraries load distro-specific plugins, e.g. PipeWire's SPA modules.
    # Ubuntu multiarch module directories don't exist on Arch. Fontconfig
    # and GLib likewise need to match the host's configuration and PCRE ABI.
    host = re.compile(r'lib(c|m|dl|rt|pthread|resolv|util|anl|nss_\w+|gcc_s|stdc\+\+|'
                      r'pipewire-0\.3|pulse|pulsecommon-[0-9.]+|asound|fontconfig|pcre2-8|'
                      r'GL\w*|OpenGL|EGL|vulkan|drm\w*|gbm|wayland-\w+|g(?:lib|io|object|module|thread)-2.0)\.so')
    owners = set()
    for item in [program, updater, *bundle.rglob('*.so')]:
        for line in output('ldd', item).splitlines():
            match = re.match(r'\s*(\S+) => (/\S+)', line)
            if not match:
                continue
            name, path = match.groups()
            if host.match(name) or name in GIO_HOST_LIBRARIES or (libs / name).exists():
                continue
            shutil.copy2(path, libs / name)
            source = Path(path).resolve()
            if not source.is_relative_to(qt.resolve()) and not source.is_relative_to(
                    Path(os.environ['MPV_LIB_DIR']).resolve()):
                owners.add(source)
    collect_notices(owners, bundle / 'licenses')
    # System WebKit and GTK must load their own libraries in the login process.
    helper.rename(binary / 'neisora-login.bin')
    run(sys.executable, 'tools/qt-login-runtime.py', binary / 'neisora-login.bin',
        Path(os.environ['MPV_LIB_DIR']).parent / 'bin/bwrap', binary / 'fallback')
    helper.write_text('''#!/bin/sh
set -eu
unset LD_LIBRARY_PATH QT_PLUGIN_PATH QML_IMPORT_PATH
base=$(dirname "$(readlink -f "$0")")
if ldd "$base/neisora-login.bin" 2>/dev/null | grep -q 'not found'; then
    exec "$base/fallback/run" "$@"
fi
exec "$base/neisora-login.bin" "$@"
''')
    helper.chmod(0o755)
    launcher = bundle / 'neisora'
    launcher.write_text('''#!/bin/sh
set -eu
base=$(dirname "$(readlink -f "$0")")
case "$base" in *:*|*';'*) echo 'Move neisora to a folder without : or ;' >&2; exit 1;; esac
unset QT_QPA_PLATFORM_PLUGIN_PATH
export LD_LIBRARY_PATH="$base/lib"
export QT_PLUGIN_PATH="$base/plugins"
export QML_IMPORT_PATH="$base/qml"
exec "$base/neisora-qt" "$@"
''')
    launcher.chmod(0o755)
    verify_baseline(bundle)


def check_windows_exe(path):
    if path.name != 'neisora.exe' or (path.parent / 'neisora-qt.exe').exists():
        raise RuntimeError('Unexpected Windows launcher name')
    run('powershell.exe', '-NoProfile', '-NonInteractive', '-Command',
        '$v = (Get-Item -LiteralPath $env:NEISORA_EXE).VersionInfo; '
        'if ($v.OriginalFilename -cne "neisora.exe" -or $v.ProductName -cne "neisora" '
        '-or "$($v.FileMajorPart).$($v.FileMinorPart).$($v.FileBuildPart)" -ne $env:NEISORA_VERSION) '
        '{ throw "Unexpected neisora Windows version resources: $v" }',
        env=dict(os.environ, NEISORA_EXE=str(path), NEISORA_VERSION=tag.removeprefix('neisora-').split('-')[0]))
    # Read the actual PE resources. ExtractAssociatedIcon can return a generic icon.
    import ctypes
    user = ctypes.WinDLL('user32')
    extract = user.PrivateExtractIconsW
    extract.argtypes = [ctypes.c_wchar_p, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                        ctypes.POINTER(ctypes.c_void_p), ctypes.c_void_p, ctypes.c_uint, ctypes.c_uint]
    user.DestroyIcon.argtypes = [ctypes.c_void_p]
    for size in (16, 32, 256):
        icon = ctypes.c_void_p()
        if extract(str(path), 0, size, size, ctypes.byref(icon), None, 1, 0) != 1 or not icon:
            raise RuntimeError(f'Missing {size}px Windows icon in {path.name}')
        user.DestroyIcon(icon)


def windows_installer(name):
    compiler = Path(os.environ['ProgramFiles(x86)']) / 'Inno Setup 6/ISCC.exe'
    run(compiler, '/Qp', f'/DBundle={bundle}', f'/DOutput={root}', f'/DName={name}',
        root / 'tools/qt-setup.iss')
    # Exercise the actual installer twice (upgrade) and remove only its own files.
    with tempfile.TemporaryDirectory() as tmp:
        dest = Path(tmp) / 'Test installation'
        args = ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART']
        for attempt in range(2):
            if attempt == 1:
                # Simulate the previous Preview layout before reinstalling.
                (dest / program.name).rename(dest / "neisora-qt.exe")
            run(root / (name + '-setup.exe'), *args, f'/DIR={dest}', timeout=180)
        assert (dest / updater.name).is_file()
        check_windows_exe(dest / program.name)
        check(dest / program.name)
        run(dest / 'unins000.exe', *args, timeout=120)
        if (dest / program.name).exists() or (dest / helper.name).exists():
            raise RuntimeError('Uninstall left application binaries behind')


def mac_disk(name):
    image = root / (name + '.dmg')
    (bundle / 'Applications').symlink_to('/Applications')
    run('hdiutil', 'create', '-volname', 'neisora', '-srcfolder', bundle,
        '-format', 'UDZO', '-fs', 'HFS+', image)
    run('hdiutil', 'verify', image)
    with tempfile.TemporaryDirectory() as tmp:
        mount = Path(tmp) / 'volume'
        run('hdiutil', 'attach', '-readonly', '-nobrowse', '-mountpoint', mount, image)
        try:
            run('codesign', '--verify', '--deep', '--strict', mount / app.name)
            check(mount / program.relative_to(bundle))
        finally:
            run('hdiutil', 'detach', mount)


def check(executable=None, *, foreign_qt=False):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(('QT_', 'QML', 'DYLD_', 'LD_LIBRARY_PATH'))}
    env['PATH'] = os.pathsep.join(p for p in env['PATH'].split(os.pathsep)
                                  if str(qt).lower() not in p.lower() and 'neisora-mpv' not in p)
    env.update(QT_QUICK_BACKEND='software', VESPER_MPV_AO='null')
    if system == 'Linux':
        env['QT_QPA_PLATFORM'] = 'offscreen'
    exe = executable or (program if mac or win else bundle / 'neisora')
    if exe.suffix == '.AppImage':
        env['APPIMAGE_EXTRACT_AND_RUN'] = '1'
    with tempfile.TemporaryDirectory() as tmp:
        env.update(HOME=tmp, XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=tmp, XDG_CACHE_HOME=tmp)
        if foreign_qt:
            env.update(QT_QPA_PLATFORM='invalid', QT_PLUGIN_PATH=tmp, QT_QPA_PLATFORM_PLUGIN_PATH=tmp)
        run(exe, '--version', cwd=tmp, env=env, timeout=30)
        run(exe, '--check-package', cwd=tmp, env=env, timeout=30)


def main():
    if os.environ.get('GITHUB_ACTIONS') != 'true' or os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted':
        raise RuntimeError('Use a disposable hosted runner')
    binary.mkdir(parents=True)
    release = root / 'target/release'
    shutil.copy2(release / ('neisora-qt' + suffix), program)
    shutil.copy2(release / helper.name, helper)
    shutil.copy2(release / updater.name, updater)
    import json
    kind = 'windows_portable' if win else 'mac_arm' if mac else 'linux_portable'
    (binary / 'neisora-install.json').write_text(json.dumps(dict(schema=1,package=kind))+'\n',encoding='utf-8')
    if any(hook in program.read_bytes() for hook in (b'presentFixture', b'captureFixture', b'releaseFixtureGraphics')):
        raise RuntimeError('Unexpected fixture hooks')
    notices = bundle / 'licenses'
    notices.mkdir()
    shutil.copytree(root / 'tools/licenses', notices / 'runtime')
    shutil.copy2(root / 'docs/SOURCES.md', notices)
    for path in [root / 'COPYRIGHT', root / 'LICENSE', shell / 'native/fonts/Inter-OFL.txt']:
        shutil.copy2(path, notices)
    host = output('rustc', '-vV').split('host: ')[1].splitlines()[0]
    for name in ('neisora-qt', 'neisora-login', 'neisora-update'):
        run(sys.executable, 'tools/prepare-notices.py', '--target', host, '--package', name,
            '--output', notices / name)
    shutil.copy2('tools/qt-readme.txt', bundle / 'README.txt')
    (bundle / 'BUILD.txt').write_text(tag + '\nhttps://github.com/kum1te/neisora/tree/' +
                                     os.environ['GITHUB_SHA'] + '\n')
    {'Windows': windows, 'Darwin': macos, 'Linux': linux}[system]()
    check()
    name = tag + '-' + os.environ['TEST_PLATFORM']
    if mac:
        mac_disk(name)
    elif win:
        check_windows_exe(program)
        archive = shutil.make_archive(name + '-portable', 'zip', out, tag)
        # Match a clean extraction by a user, including Unicode and a different cwd.
        with tempfile.TemporaryDirectory() as tmp:
            extracted = Path(tmp) / 'Музыка и плейлисты'
            with zipfile.ZipFile(archive) as packed:
                packed.extractall(extracted)
            print('Checking standalone Unicode extraction', flush=True)
            check(extracted / tag / program.name)
            print('Checking isolation from external Qt environment', flush=True)
            check(extracted / tag / program.name, foreign_qt=True)
        windows_installer(name)
    else:
        run('tar', '-czf', root / (name + '-portable.tar.gz'), '-C', out, tag)
        image = root / (name + '.AppImage')
        run(sys.executable, 'tools/qt-appimage.py', bundle, image,
            env=dict(os.environ, APPIMAGE_EXTRACT_AND_RUN='1'))
        check(image)


if __name__ == '__main__':
    main()
