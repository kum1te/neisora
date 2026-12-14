"""Stage a fallback for desktops without WebKitGTK 4.1 (Ubuntu 22.04 build root)."""
from pathlib import Path
import re
import shutil
import subprocess
import sys

from appimage_policy import HOST_LIBRARIES


def stage(helper, bwrap, target):
    lib = Path('/usr/lib/x86_64-linux-gnu')
    web = lib / 'webkit2gtk-4.1'
    overlay = target / 'overlay/x86_64-linux-gnu/webkit2gtk-4.1'
    libs = target / 'lib'
    bins = target / 'bin'
    modules = libs / 'modules'
    notices = target / 'licenses'
    for folder in (overlay, modules, bins, notices, target / 'schemas'):
        folder.mkdir(parents=True, exist_ok=True)
    shutil.copy2(bwrap, bins / 'bwrap')
    shutil.copy2('/usr/bin/xdg-dbus-proxy', bins)
    for exe in web.glob('WebKit*Process'):
        shutil.copy2(exe, overlay)
    shutil.copytree(web / 'injected-bundle', overlay / 'injected-bundle')
    for name in ('libgiognutls.so', 'libgioenvironmentproxy.so'):
        shutil.copy2(lib / 'gio/modules' / name, modules)
    shutil.copy2('/usr/share/glib-2.0/schemas/gschemas.compiled', target / 'schemas')
    sources = {web / 'WebKitWebProcess', lib / 'gio/modules/libgiognutls.so',
               Path('/usr/bin/xdg-dbus-proxy'), Path('/usr/share/glib-2.0/schemas/org.gnome.desktop.interface.gschema.xml')}
    for file in [helper, *overlay.glob('WebKit*Process'), *overlay.rglob('*.so'),
                 *modules.glob('*.so'), *bins.iterdir()]:
        result = subprocess.check_output(['ldd', file], text=True)
        if 'not found' in result:
            raise RuntimeError(f'Incomplete WebKit dependencies for {file}')
        for name, path in re.findall(r'\s+(\S+) => (/\S+)', result):
            if name in HOST_LIBRARIES or name.startswith(('libpulsecommon-', 'libnss_')):
                continue
            if not (libs / name).exists():
                shutil.copy2(path, libs / name)
                sources.add(Path(path).resolve())
    owners = subprocess.run(['dpkg-query', '-S', *sorted(sources)], text=True,
                            stdout=subprocess.PIPE).stdout.splitlines()
    names = sorted({line.split(':')[0] for line in owners if ': ' in line})
    if not names:
        raise RuntimeError('No Ubuntu runtime owners found')
    inventory = subprocess.check_output([
        'dpkg-query', '-W', '-f=${binary:Package} ${Version} ${source:Package} ${source:Version}\n',
        *names], text=True)
    (notices / 'system-components.txt').write_text(inventory, encoding='utf-8')
    for package in names:
        copyright_file = Path('/usr/share/doc') / package / 'copyright'
        if copyright_file.is_file():
            shutil.copy2(copyright_file, notices / (package + '.txt'))
    (target / 'run').write_text('''#!/bin/sh
set -eu
base=$(dirname "$(readlink -f "$0")")
export LD_LIBRARY_PATH="$base/lib" GIO_EXTRA_MODULES="$base/lib/modules"
export GSETTINGS_SCHEMA_DIR="$base/schemas" GSETTINGS_BACKEND=memory
export WEBKIT_INJECTED_BUNDLE_PATH=/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/injected-bundle
exec "$base/bin/bwrap" --die-with-parent --bind / / --dev-bind /dev /dev --proc /proc \\
 --overlay-src /usr/lib --overlay-src "$base/overlay" --ro-overlay /usr/lib \\
 --overlay-src /usr/bin --overlay-src "$base/bin" --ro-overlay /usr/bin \\
 -- "$base/../neisora-login.bin"
''')
    (target / 'run').chmod(0o755)


if __name__ == '__main__':
    stage(*map(Path, sys.argv[1:]))
