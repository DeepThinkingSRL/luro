import argparse
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile


def check_glb(path):
    size = path.stat().st_size
    with path.open('rb') as stream:
        header = stream.read(20)
        if len(header) != 20:
            raise ValueError('glb.header')
        magic, version, total, length, kind = struct.unpack('<4sIII4s', header)
        if (magic, version, total, kind) != (b'glTF', 2, size, b'JSON'):
            raise ValueError('glb.format')
        if length > min(size - 20, 32 * 1024**2):
            raise ValueError('glb.length')
        doc = json.loads(stream.read(length))
        if not doc.get('meshes') or doc.get('asset', {}).get('version') != '2.0':
            raise ValueError('glb.mesh')
        if any('uri' in item for key in ('buffers', 'images') for item in doc.get(key, [])):
            raise ValueError('glb.external')
        buffers = doc.get('buffers', [])
        chunk = stream.read(8)
        if len(buffers) != 1 or len(chunk) != 8:
            raise ValueError('glb.buffer')
        n, tag = struct.unpack('<II', chunk)
        if tag != 0x004e4942 or stream.tell() + n != size or not 0 < buffers[0]['byteLength'] <= n:
            raise ValueError('glb.binary')
    return doc


def check_character(path):
    doc = check_glb(path)
    skins = doc.get('skins', [])
    if len(skins) != 1 or not 1 <= len(skins[0]['joints']) <= 64:
        raise ValueError('character.rig')
    joints = skins[0]['joints']
    for i, joint in enumerate(joints):
        if set(doc['nodes'][joint].get('children', [])) & set(joints[:i + 1]):
            raise ValueError('character.hierarchy')
    clips = doc.get('animations', [])
    if not any(channel['target'].get('node') in joints for clip in clips
               for channel in clip['channels']):
        raise ValueError('character.animation')


def install(root, name, source, provider):
    root = root.resolve(strict=True)
    if not (root / 'luro.toml').is_file() or not re.fullmatch('[a-z][a-z0-9_]{0,47}', name):
        raise ValueError('project.id')
    if provider not in ('bob', 'mpfb'):
        raise ValueError('project.provider')
    check_glb(source)
    assets = root / 'assets'
    for folder in (assets, assets / 'models', assets / 'library'):
        if folder.is_symlink() or folder.resolve() != folder:
            raise ValueError('project.link')
        folder.mkdir(exist_ok=True)
    mesh = assets / 'models' / (name + '.glb')
    target = assets / 'library' / (name + '.json')
    uri = mesh.relative_to(root).as_posix()
    doc = dict(schema='luro.asset/1', id=name, name=name, tags=[provider])
    if provider == 'bob':
        doc.update(kind='environment_set', pieces=[dict(name=name, mesh=uri)])
    else:
        doc.update(kind='character', mesh=uri)
    with mesh.open('xb') as output:
        try:
            with source.open('rb') as data:
                shutil.copyfileobj(data, output)
            output.flush()
            check_glb(mesh)
            with target.open('x', encoding='utf8') as manifest:
                json.dump(doc, manifest, indent=2)
        except BaseException:
            output.close()
            mesh.unlink()
            raise
    return target


def convert(provider, source, dest):
    ext = source.suffix.lower()
    if ext == '.glb':
        return source
    if provider == 'bob' and ext == '.pipe':
        cmd = [os.getenv('LURO_BOB', 'bob'), 'eval', '--out', dest, source]
    elif provider == 'mpfb' and ext in ('.blend', '.mhm'):
        cmd = [os.getenv('LURO_BLENDER', 'blender'), '-b', '--disable-autoexec']
        if ext == '.blend':
            cmd.append(source)
        cmd.extend(['--python-exit-code', '1', '--python', Path(__file__).with_name('luro_mpfb.py'),
                    '--', source, dest])
    else:
        raise ValueError('source.extension')
    subprocess.run(cmd, check=True, timeout=300)
    return dest


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('provider', choices=['bob', 'mpfb'])
    parser.add_argument('source', type=Path)
    parser.add_argument('project', type=Path)
    parser.add_argument('id')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        model = convert(args.provider, args.source.resolve(strict=True), Path(tmp) / 'model.glb')
        if args.provider == 'mpfb':
            check_character(model)
        print(install(args.project, args.id, model, args.provider))
