"""Shared packaging policy for the Qt player on Linux x86_64."""
import re
import subprocess

# The host GIO can require newer symbol versions than Jammy provides.
# Example: Arch libgio needs MOUNT_2_40, and libmount needs LIBSYSTEMD_251.
GIO_HOST_LIBRARIES = frozenset({'libmount.so.1', 'libblkid.so.1', 'libsystemd.so.0', 'libuuid.so.1'})


def verify_baseline(directory):
    for path in directory.rglob('*'):
        if not path.is_file():
            continue
        with path.open('rb') as stream:
            if stream.read(4) != b'\x7fELF':
                continue
        versions = subprocess.check_output(['readelf', '--version-info', path])
        for major, minor in re.findall(rb'GLIBC_(\d+)\.(\d+)', versions):
            if (int(major), int(minor)) > (2, 35):
                raise RuntimeError(f'{path} requires glibc {int(major)}.{int(minor)}')


def collect_notices(paths, destination):
    """Match Ubuntu's recorded paths even on runners with /lib -> /usr/lib."""
    from pathlib import Path
    import shutil

    expected = {Path(path).resolve(strict=True) for path in paths}
    candidates = set(expected)
    for path in expected:
        if path.is_relative_to('/usr/lib'):
            candidates.add(Path('/') / path.relative_to('/usr'))
    # dpkg-query returns 1 for the unused spelling on merged-/usr systems.
    result = subprocess.run(['dpkg-query', '-S', *sorted(candidates)],
                            text=True, capture_output=True)
    if result.returncode not in (0, 1):
        raise RuntimeError(result.stderr)
    packages = set()
    found = set()
    for line in result.stdout.splitlines():
        owner, sep, filename = line.partition(': ')
        if sep and Path(filename) in candidates:
            found.add(Path(filename).resolve(strict=True))
            packages.add(owner.split(':')[0])
    if not packages or expected - found:
        raise RuntimeError(f'Missing Ubuntu package ownership for {expected - found}')
    inventory = subprocess.check_output([
        'dpkg-query', '-W', '-f=${binary:Package} ${Version} ${source:Package} ${source:Version}\n',
        *sorted(packages)], text=True)
    (destination / 'system-components.txt').write_text(inventory, encoding='utf-8')
    for package in packages:
        copyright_file = Path('/usr/share/doc') / package / 'copyright'
        shutil.copy2(copyright_file, destination / (package + '.txt'))
