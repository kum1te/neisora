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
