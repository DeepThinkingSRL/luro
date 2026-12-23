'''Validate built-in humanoids without Blender or third-party Python packages.'''
import json
import struct
import sys
from pathlib import Path

root = Path(sys.argv[1])
reference = None
required = {'Idle','Walk','Run','Act','Fear'}
face = {'Eye.L','Eye.R','Brow.L','Brow.R','Mouth'}
for name in ('mara','elias','hollow'):
    data = (root / f'{name}.glb').read_bytes()
    magic, version, length, size, kind = struct.unpack_from('<5I', data)
    assert magic == 0x46546C67 and version == 2 and length == len(data)
    assert kind == 0x4E4F534A
    j = json.loads(data[20:20+size])
    nodes, accessors = j['nodes'], j['accessors']
    joints = [nodes[i]['name'] for i in j['skins'][0]['joints']]
    assert len(joints) == 53 and len(set(joints)) == 53, joints
    assert face <= set(joints)
    if reference is None:
        reference = joints
    assert joints == reference
    clips = {a['name']: a for a in j['animations']}
    assert required <= clips.keys(), list(clips)
    for clip in required:
        a = clips[clip]
        assert a['channels'], clip
        times = [accessors[a['samplers'][c['sampler']]['input']] for c in a['channels']]
        assert min(x['min'][0] for x in times) == 0 and max(x['max'][0] for x in times) > 0, clip
    triangles = morphs = 0
    for node in nodes:
        if 'skin' not in node:
            continue
        for primitive in j['meshes'][node['mesh']]['primitives']:
            attributes = primitive['attributes']
            assert {'JOINTS_0','WEIGHTS_0'} <= attributes.keys()
            morphs = max(morphs, len(primitive.get('targets', [])))
            triangles += accessors[primitive.get('indices', attributes['POSITION'])]['count'] // 3
    assert triangles > 0 and morphs >= 3
    print(name,len(joints),'joints',triangles,'triangles',morphs,'morphs',sorted(clips))