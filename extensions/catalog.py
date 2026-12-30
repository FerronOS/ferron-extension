"""Build a static, data-only catalog. Never execute a submitted crate."""
import json
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parent

def build():
    items = []
    for folder in sorted((ROOT / 'crates').iterdir()):
        if not folder.is_dir() or folder.is_symlink():
            raise ValueError(folder)
        path = folder / 'manifest.toml'
        cargo = folder / 'Cargo.toml'
        if any(p.is_symlink() or p.stat().st_size > 8192 for p in (path, cargo)):
            raise ValueError(folder)
        item = tomllib.loads(path.read_text())
        package = tomllib.loads(cargo.read_text())['package']
        if (set(item) != {'schema', 'id', 'name', 'kind', 'version'}
            or type(item['schema']) is not int or item['schema'] != 1
            or item['id'] != folder.name
            or not re.fullmatch(r'[a-z][a-z0-9-]{0,39}-(widget|topbar)', folder.name)
            or item['kind'] != folder.name.rsplit('-', 1)[1]
            or not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9 .-]{0,47}', item['name'])
            or not re.fullmatch(r'[0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,5}', item['version'])
            or package['version'] != item['version']
            or package['name'] != 'ferron-' + folder.name):
            raise ValueError(path)
        items.append(item)
    if not 1 <= len(items) <= 256:
        raise ValueError('Invalid catalog size')
    return json.dumps(items, indent=2, sort_keys=True) + '\n'

if __name__ == '__main__':
    data = build()
    directory = ROOT / 'public'
    directory.mkdir(exist_ok=True)
    (directory / 'catalog.json').write_text(data)
