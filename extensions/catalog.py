"""Validate manifests and build the static extension catalog.

python3 -I catalog.py           Validate every manifest. Runs no extension.
python3 -I catalog.py package   Also package the release binaries built by
                                cargo build --release, and render previews.
"""
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parent
PUBLIC = ROOT / 'public'
TARGET = 'x86_64-linux'
# Settings rejects larger files.
MAX_BINARY = 32 * 1024 * 1024
MAX_PREVIEW = 512 * 1024
REQUIRED = {'schema', 'id', 'name', 'kind', 'version', 'description'}
OPTIONAL = {'keywords', 'settings', 'actions'}


def text(value, limit):
    return isinstance(value, str) and 1 <= len(value.encode()) <= limit and value.isprintable()


def key(value):
    return isinstance(value, str) and re.fullmatch(r'[a-z][a-z0-9-]{0,31}', value)


def unique(items):
    ids = [item.get('key', item.get('id')) for item in items]
    return len(ids) == len(set(ids)) and len(ids) <= 8


def valid(item, package, name):
    settings = item.get('settings', [])
    actions = item.get('actions', [])
    keywords = item.get('keywords', [])
    return (
        REQUIRED <= set(item) <= REQUIRED | OPTIONAL
        and type(item['schema']) is int and item['schema'] == 2
        and item['id'] == name
        and re.fullmatch(r'[a-z][a-z0-9-]{0,39}-(widget|topbar)', name)
        and item['kind'] == name.rsplit('-', 1)[1]
        and isinstance(item['name'], str)
        and re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9 .-]{0,47}', item['name'])
        and isinstance(item['version'], str)
        and re.fullmatch(r'[0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,5}', item['version'])
        and text(item['description'], 240)
        and isinstance(keywords, list) and len(keywords) <= 16
        and all(text(word, 32) for word in keywords)
        and all(set(s) <= {'key', 'label', 'required'} and key(s.get('key'))
                and text(s.get('label'), 48) and type(s.get('required', False)) is bool
                for s in settings)
        and all(set(a) == {'id', 'label'} and key(a['id']) and text(a['label'], 48)
                for a in actions)
        and unique(settings) and unique(actions)
        and package['version'] == item['version']
        and package['name'] == 'ferron-' + name
    )


def manifests():
    items = []
    for folder in sorted((ROOT / 'crates').iterdir()):
        if not folder.is_dir() or folder.is_symlink():
            raise ValueError(f'{folder} is not a crate directory')
        path = folder / 'manifest.toml'
        cargo = folder / 'Cargo.toml'
        if any(p.is_symlink() or p.stat().st_size > 8192 for p in (path, cargo)):
            raise ValueError(f'{folder} has an invalid manifest file')
        item = tomllib.loads(path.read_text())
        if not valid(item, tomllib.loads(cargo.read_text())['package'], folder.name):
            raise ValueError(f'{path} is invalid')
        items.append(item)
    if not 1 <= len(items) <= 256:
        raise ValueError('Invalid catalog size')
    return items


def describe(path, limit):
    data = path.read_bytes()
    if not 0 < len(data) <= limit:
        raise ValueError(f'{path} has an invalid size')
    return {
        'path': path.relative_to(PUBLIC / 'v2').as_posix(),
        'sha256': hashlib.sha256(data).hexdigest(),
        'size': len(data),
    }


def package(items):
    shutil.rmtree(PUBLIC, ignore_errors=True)
    for item in items:
        folder = PUBLIC / 'v2/files' / item['id'] / item['version']
        folder.mkdir(parents=True)
        binary = folder / TARGET
        shutil.copyfile(ROOT / 'target/release' / ('ferron-' + item['id']), binary)
        binary.chmod(0o755)
        subprocess.run([binary, 'preview', folder], check=True, timeout=60)
        item['files'] = {TARGET: describe(binary, MAX_BINARY)}
        item['previews'] = {
            theme: describe(folder / f'{theme}.png', MAX_PREVIEW) for theme in ('dark', 'light')
        }
    write(PUBLIC / 'v2/catalog.json', items)
    # Ferron releases with built-in extensions only understand this list.
    write(PUBLIC / 'catalog.json', [
        {'schema': 1, **{field: item[field] for field in ('id', 'name', 'kind', 'version')}}
        for item in items
    ])


def write(path, items):
    path.write_text(json.dumps(items, indent=2, sort_keys=True, ensure_ascii=False) + '\n')


if __name__ == '__main__':
    entries = manifests()
    if sys.argv[1:] == ['package']:
        package(entries)
    elif sys.argv[1:]:
        sys.exit(__doc__)
    print(f'{len(entries)} extensions are valid')
