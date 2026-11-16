"""Collect public dependency licenses and a package inventory for Linux distribution."""
import argparse
import json
from pathlib import Path
import re
import subprocess

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--target', default='x86_64-unknown-linux-gnu')
parser.add_argument('--features', default='', help='comma-separated Cargo features included in the distribution')
parser.add_argument('--package', help='collect only this workspace package and its Rust dependency graph')
parser.add_argument('--output', type=Path, help='destination directory for generated notices')
args = parser.parse_args()
metadata_command = ['cargo', 'metadata', '--locked', '--format-version', '1', '--filter-platform', args.target, '--manifest-path', str(root/'src-tauri/Cargo.toml')]
if args.features:
    metadata_command.extend(['--features', args.features])
metadata = json.loads(subprocess.check_output(metadata_command))
output = args.output or root/'src-tauri/resources/licenses'
output.mkdir(parents=True, exist_ok=True)
(output/'NEISORA-LICENSE.txt').write_text((root/'LICENSE').read_text(encoding="utf-8"), encoding='utf-8')
(output/'NEISORA-COPYRIGHT.txt').write_text((root/'COPYRIGHT').read_text(encoding='utf-8'), encoding='utf-8')
inventory = []
notices = ['neisora dependency notices\n\nOwn application code: GPL-3.0-only. Third-party components retain their licenses.\n']

def add(name, version, license_name, directory, source):
    inventory.append({'name':name, 'version':version, 'license':license_name, 'source':source})
    notices.append(f'\n{"="*72}\n{name} {version}\nLicense: {license_name}\nSource: {source}\n')
    files = set()
    for pattern in ['LICENSE*', 'COPYING*', 'COPYRIGHT', 'NOTICE*', 'license*', 'licenses/*', 'NEISORA-PATCH.md']:
        files.update(directory.glob(pattern))
    for path in sorted(files):
        if path.is_file() and path.stat().st_size <= 2*1024*1024:
            try:
                text = path.read_text(encoding="utf-8")
            except (UnicodeError, OSError):
                continue
            notices.append(f'\n--- {path.relative_to(directory)} ---\n{text}\n')

packages = metadata['packages']
if args.package:
    selected = [p for p in packages if p['name'] == args.package and p['id'] in metadata['workspace_members']]
    if len(selected) != 1:
        parser.error('package must identify exactly one workspace member')
    nodes = {node['id']: node for node in metadata['resolve']['nodes']}
    reachable, pending = set(), [selected[0]['id']]
    while pending:
        package_id = pending.pop()
        if package_id in reachable: continue
        reachable.add(package_id)
        pending.extend(dep['pkg'] for dep in nodes[package_id]['deps'])
    packages = [p for p in packages if p['id'] in reachable]
for package in sorted(packages, key=lambda p:(p['name'],p['version'])):
    if package['name'] == 'neisora': continue
    source=package.get('repository') or package.get('source') or 'Local source'
    if package['source'] is None:source+=' (neisora security backport; see NEISORA-PATCH.md)'
    add(package['name'], package['version'], package.get('license') or 'See included source license', Path(package['manifest_path']).parent,source)
    if package['name'] == 'libsqlite3-sys':
        amalgamation = Path(package['manifest_path']).parent/'sqlite3'/'sqlite3.c'
        if amalgamation.is_file():
            source_text = amalgamation.read_text(encoding='utf-8', errors='replace')
            version_match = re.search(r'^\*\* version ([0-9.]+)\.', source_text, re.MULTILINE)
            sqlite_version = version_match.group(1) if version_match else package['version']
            inventory.append({
                'name':'SQLite amalgamation',
                'version':sqlite_version,
                'license':'Public Domain',
                'source':'https://sqlite.org/copyright.html',
            })
            disclaimer_index = source_text.find('The author disclaims copyright')
            notice_start = source_text.rfind('/*', 0, disclaimer_index) if disclaimer_index >= 0 else -1
            notice_end = source_text.find('*/', notice_start) + 2 if notice_start >= 0 else -1
            sqlite_notice = source_text[notice_start:notice_end] if notice_end > 1 else ''
            notices.append(
                f'\n{"="*72}\nSQLite amalgamation {sqlite_version}\n'
                'License: Public Domain\nSource: https://sqlite.org/copyright.html\n'
            )
            if sqlite_notice:
                notices.append(sqlite_notice+'\n')

seen = set()
for path in ([] if args.package else (root/'node_modules/.pnpm').glob('*/node_modules/*/package.json')):
    package = json.loads(path.read_text(encoding="utf-8"))
    key = (package.get('name'),package.get('version'))
    if key in seen: continue
    seen.add(key)
    source = package.get('repository') or package.get('homepage') or 'https://www.npmjs.com/package/'+str(key[0])
    add(key[0],key[1],package.get('license','See included source license'),path.parent,str(source))
for path in ([] if args.package else (root/'node_modules/.pnpm').glob('*/node_modules/@*/*/package.json')):
    package = json.loads(path.read_text(encoding="utf-8")); key=(package.get('name'),package.get('version'))
    if key in seen: continue
    seen.add(key)
    add(key[0],key[1],package.get('license','See included source license'),path.parent,str(package.get('repository') or package.get('homepage') or 'https://www.npmjs.com/package/'+str(key[0])))
ejs_assets = root/'src-tauri/crates/youtube-challenge/assets/ejs-0.8.0'
ejs_source = 'https://github.com/yt-dlp/ejs/tree/4fb477f4af56880cfd324c48bd4294a2d2294e50'
inventory.extend([
    {'name':'yt-dlp-ejs','version':'0.8.0','license':'Unlicense','source':ejs_source},
    {'name':'meriyah','version':'6.1.4','license':'ISC','source':'https://github.com/meriyah/meriyah'},
    {'name':'astring','version':'1.9.0','license':'MIT','source':'https://github.com/davidbonnet/astring'},
])
notices.append(f'\n{"="*72}\nyt-dlp/ejs 0.8.0\nLicense: Unlicense\nSource: {ejs_source}\n')
notices.append((ejs_assets/'UNLICENSE').read_text(encoding='utf-8'))
for bundle in ['yt.solver.core.min.js','yt.solver.lib.min.js']:
    code=(ejs_assets/bundle).read_text(encoding='utf-8')
    banner=code.split('*/',1)[0]+'*/'
    notices.append(f'\n--- Embedded notices from {bundle} ---\n{banner}\n')
(output/'THIRD_PARTY_NOTICES.txt').write_text('\n'.join(notices), encoding='utf-8')
(output/'dependencies.json').write_text(json.dumps(inventory,ensure_ascii=False,indent=2)+'\n', encoding='utf-8')
print(f'Collected license notices for {len(inventory)} dependencies')
