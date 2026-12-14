"""Build and smoke-test native tester archives on disposable GitHub runners."""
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
tag = 'neisora-2.0-test-' + os.environ['GITHUB_SHA'][:8]
out = root / 'distribution'
bundle = out / tag
app = bundle / 'neisora.app'
contents = app / 'Contents'
binary = contents / 'MacOS' if mac else bundle
program = binary / ('neisora-qt' + suffix)
helper = binary / ('neisora-login' + suffix)


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def windows():
    for name in ('libmpv-2.dll', 'vulkan-1.dll'):
        shutil.copy2(Path(os.environ['MPV_LIB_DIR']) / name, binary)
    run(qt / 'bin/windeployqt.exe', '--release', '--qmldir', qml,
        '--no-translations', '--no-compiler-runtime', program)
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
    with (contents / 'Info.plist').open('wb') as f:
        plistlib.dump(dict(CFBundleName='neisora', CFBundleDisplayName='neisora',
            CFBundleExecutable=program.name, CFBundleIdentifier='local.kumite.vesper',
            CFBundlePackageType='APPL', CFBundleVersion=os.environ['GITHUB_RUN_NUMBER'],
            CFBundleShortVersionString='2.0.0', NSHighResolutionCapable=True,
            NSMicrophoneUsageDescription='Audio input is not used by neisora.'), f)
    run(qt / 'bin/macdeployqt', app, f'-qmldir={qml}', f'-executable={helper}',
        '-no-codesign', '-always-overwrite')
    frameworks = contents / 'Frameworks'
    # Homebrew dependencies may still reference absolute Cellar paths.
    pending = [program, helper, *contents.rglob('*.dylib')]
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
        if changes:
            lib.chmod(0o755)
            run('install_name_tool', *changes, lib)
    run('codesign', '--force', '--deep', '--sign', '-', app)
    run('codesign', '--verify', '--deep', '--strict', app)


def linux():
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
    # Keep the host's display driver, C library, GLib and desktop integration.
    host = re.compile(r'lib(c|m|dl|rt|pthread|resolv|util|anl|nss_\w+|gcc_s|stdc\+\+|'
                      r'GL\w*|OpenGL|EGL|vulkan|drm\w*|gbm|wayland-\w+|g(?:lib|io|object|module|thread)-2.0)\.so')
    owners = set()
    for item in [program, *bundle.rglob('*.so')]:
        for line in output('ldd', item).splitlines():
            match = re.match(r'\s*(\S+) => (/\S+)', line)
            if not match:
                continue
            name, path = match.groups()
            if host.match(name) or (libs / name).exists():
                continue
            shutil.copy2(path, libs / name)
            if not Path(path).is_relative_to(qt):
                owners.add(str(Path(path).resolve()))
    for path in sorted(owners):
        result = subprocess.run(['dpkg-query', '-S', path], capture_output=True, text=True)
        if result.returncode == 0:
            package = result.stdout.split(':')[0]
            copyright_file = Path('/usr/share/doc') / package / 'copyright'
            if copyright_file.is_file():
                shutil.copy2(copyright_file, bundle / 'licenses' / (package + '.txt'))
    launcher = bundle / 'neisora'
    launcher.write_text('''#!/bin/sh
set -eu
base=$(dirname "$(readlink -f "$0")")
export LD_LIBRARY_PATH="$base/lib"
export QT_PLUGIN_PATH="$base/plugins"
export QML_IMPORT_PATH="$base/qml"
exec "$base/neisora-qt" "$@"
''')
    launcher.chmod(0o755)


def check():
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(('QT_', 'QML', 'DYLD_', 'LD_LIBRARY_PATH'))}
    env['PATH'] = os.pathsep.join(p for p in env['PATH'].split(os.pathsep)
                                  if str(qt).lower() not in p.lower() and 'neisora-mpv' not in p)
    env.update(QT_QPA_PLATFORM='offscreen', QT_QUICK_BACKEND='software', VESPER_MPV_AO='null')
    exe = program if mac or win else bundle / 'neisora'
    with tempfile.TemporaryDirectory() as tmp:
        env.update(HOME=tmp, XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=tmp, XDG_CACHE_HOME=tmp)
        run(exe, '--version', cwd=tmp, env=env, timeout=30)
        with subprocess.Popen([exe], cwd=tmp, env=env) as process:
            try:
                code = process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait(timeout=10)
            else:
                raise RuntimeError(f'Packaged GUI exited early ({code})')


def main():
    if os.environ.get('GITHUB_ACTIONS') != 'true' or os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted':
        raise RuntimeError('Use a disposable hosted runner')
    binary.mkdir(parents=True)
    for exe in (program, helper):
        shutil.copy2(root / 'target/release' / exe.name, exe)
    if any(hook in program.read_bytes() for hook in (b'presentFixture', b'captureFixture', b'releaseFixtureGraphics')):
        raise RuntimeError('Unexpected fixture hooks')
    notices = bundle / 'licenses'
    notices.mkdir()
    for path in [root / 'COPYRIGHT', root / 'LICENSE', shell / 'native/fonts/Inter-OFL.txt']:
        shutil.copy2(path, notices)
    host = output('rustc', '-vV').split('host: ')[1].splitlines()[0]
    for name in ('neisora-qt', 'neisora-login'):
        run(sys.executable, 'tools/prepare-notices.py', '--target', host, '--package', name,
            '--output', notices / name)
    shutil.copy2('tools/qt-test-readme.txt', bundle / 'README.txt')
    (bundle / 'BUILD.txt').write_text(tag + '\nhttps://github.com/kum1te/neisora/tree/' +
                                     os.environ['GITHUB_SHA'] + '\n')
    {'Windows': windows, 'Darwin': macos, 'Linux': linux}[system]()
    check()
    name = tag + '-' + os.environ['TEST_PLATFORM']
    if mac:
        run('ditto', '-c', '-k', '--keepParent', bundle, root / (name + '.zip'))
    elif win:
        shutil.make_archive(name, 'zip', out, tag)
    else:
        run('tar', '-czf', root / (name + '.tar.gz'), '-C', out, tag)


if __name__ == '__main__':
    main()
