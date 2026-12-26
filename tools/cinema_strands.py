'''Mara with the burgundy scarf, two linked hair strands and a pendant: a separate,
project-local GLB variant for constrained strand dynamics.

Blender 5.3, metres, -Y forward, Z up, as in tools/humanoids/generate.py and
tools/cinema_scarf.py.

Usage, with a new or empty destination directory outside this repository:

    blender --background --factory-startup --python-exit-code 1 --python tools/cinema_strands.py -- DEST

It writes DEST/mara_strands.blend and DEST/mara_strands.glb. tools/cinema_scarf.py and the
shipped generator are imported unchanged and reused through temporary hooks that are always
restored, so mara_scarf and the shipped humanoids do not change. On top of the 53 shipped
bones and the five scarf bones it adds HairL1-2 and HairR1-2 under Head and Pendant1-2 under
Chest: 64 joints, the renderer limit. Each chain gets a skinned, tapered tube (and the pendant
a gold charm), and a small baked sway in every clip. Every original clip and facial morph is
kept. The script checks the scene, exports, re-reads the GLB and fails loudly when a bone,
weight, clip, morph or clearance is wrong.
'''
import importlib.util
import sys
from math import cos, pi, sin
from pathlib import Path

import bpy

HERE = Path(__file__).resolve().parent
SCARF_SCRIPT = HERE / 'cinema_scarf.py'
VARIANT = 'mara_strands'
HAIR, CORD = 2, 9  # material indices: Mara's hair colour and the shared dark colour
# Joint positions in design space (feet at z=0); the last row is the tail of the last bone.
CHAINS = {
    'HairL': ('Head', ((.018, .112, 1.695), (.022, .135, 1.600), (.026, .140, 1.500))),
    'HairR': ('Head', ((-.018, .112, 1.695), (-.022, .135, 1.600), (-.026, .140, 1.500))),
    'Pendant': ('Chest', ((0, -.115, 1.430), (0, -.150, 1.360), (0, -.156, 1.310))),
}
# Per clip sway in radians for the new bones; hair always lifts back, the pendant forward.
SWAY = {'Idle': .01, 'Walk': .04, 'Run': .08, 'Act': .015, 'Fear': .03}
REST_GAP = {'Hair': .008, 'Pendant': .006}
MOTION_GAP = .004  # metres between hanging parts and the torso, head or scarf in every clip
TORSO = {'Root', 'Hips', 'Spine', 'Chest', 'Neck', 'Head', 'Mouth',
         'Eye.L', 'Eye.R', 'Brow.L', 'Brow.R'}


def bones_of(prefix):
    return [f'{prefix}1', f'{prefix}2']


NEW = [name for prefix in CHAINS for name in bones_of(prefix)]


def load_scarf():
    if not SCARF_SCRIPT.is_file():
        raise SystemExit('cinema_strands: FAILED: tools/cinema_scarf.py is missing')
    spec = importlib.util.spec_from_file_location('luro_cinema_scarf', SCARF_SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    for name in ('CheckFailed', 'require', 'destination', 'load_generator', 'build_variant',
                 'add_bones', 'add_scarf', 'lowered', 'gap', 'read_glb', 'vec4', 'SCARF',
                 'SHAPES', 'MAX_JOINTS', 'FPS', 'TRIM', 'VARIANT'):
        if not hasattr(module, name):
            raise SystemExit(f'cinema_strands: FAILED: cinema_scarf.py no longer defines {name}')
    return module


sc = load_scarf()
require = sc.require


def along(joints, z):
    '''Point of a chain polyline at height z.'''
    pts = sorted(joints, key=lambda p: p[2])
    for low, high in zip(pts, pts[1:]):
        if low[2] <= z <= high[2]:
            u = (z - low[2]) / (high[2] - low[2])
            return tuple(a + (b - a) * u for a, b in zip(low, high))
    raise sc.CheckFailed(f'height {z} is outside a chain')


def tube(joints, z0, z1, r0, r1, count):
    '''Cross-sections (z, x, y, half width, half depth) of a tapered tube, bottom to top.'''
    rows = []
    for k in range(count + 1):
        u = k / count
        z = z0 + (z1 - z0) * u
        x, y, _ = along(joints, z)
        r = r0 + (r1 - r0) * u
        rows.append((z, x, y, r, r * .8))
    return rows


def add_parts(gen, ring):
    '''Hair strands, cord and charm, skinned through the generator ring builder.'''
    for prefix in ('HairL', 'HairR'):
        joints = CHAINS[prefix][1]
        one, two = bones_of(prefix)
        weights = gen.blend((1.53, two), (1.63, one), (1.69, 'Head'))
        ring(weights, HAIR, tube(joints, 1.505, 1.690, .006, .014, 14), 12)
    joints = CHAINS['Pendant'][1]
    cord = gen.blend((1.335, 'Pendant2'), (1.375, 'Pendant1'), (1.425, 'Chest'))
    ring(cord, CORD, tube(joints, 1.342, 1.425, .0018, .0018, 6), 8)
    x, y, z = 0, -.156, 1.330
    rows = [(z - .016 * cos(u), x, y, .011 * sin(u), .005 * sin(u))
            for u in [pi * (k + .05) / 8.1 for k in range(9)]]
    ring('Pendant2', sc.TRIM, rows, 16)


def add_chain_bones(a):
    bpy.context.view_layer.objects.active = a
    bpy.ops.object.mode_set(mode='EDIT')
    bones = a.data.edit_bones
    for prefix, (parent, joints) in CHAINS.items():
        names = bones_of(prefix)
        for k, name in enumerate(names):
            require(name not in bones, f'the rig already has a bone named {name}')
            bone = bones.new(name)
            bone.head, bone.tail = sc.lowered(joints[k]), sc.lowered(joints[k + 1])
            bone.roll = 0
            bone.parent = bones[parent if k == 0 else names[k - 1]]
            bone.use_connect = k > 0
    bpy.ops.object.mode_set(mode='OBJECT')


def build(gen):
    '''Runs cinema_scarf.build_variant with the extra bones, parts and sway hooked in.'''
    saved = sc.VARIANT, sc.add_bones, sc.add_scarf, gen.pose
    add_bones, add_scarf, pose = saved[1], saved[2], saved[3]

    def bones_hook(a):
        add_bones(a)
        add_chain_bones(a)

    def parts_hook(g, ring):
        add_scarf(g, ring)
        add_parts(g, ring)

    def pose_hook(clip, t):
        rotations, locations = pose(clip, t)
        amp = SWAY.get(clip, 0)
        beat = 2 if clip in ('Walk', 'Run') else 1
        for prefix in CHAINS:
            for k, name in enumerate(bones_of(prefix), 1):
                phase = 2 * pi * t - .8 * k
                lift = amp * (1.2 + sin(beat * phase))
                if prefix == 'Pendant':
                    rotations[name] = (-lift, 0, .5 * amp * sin(phase))
                else:
                    rotations[name] = (lift, .5 * amp * sin(phase), 0)
        return rotations, locations

    sc.VARIANT, sc.add_bones, sc.add_scarf, gen.pose = VARIANT, bones_hook, parts_hook, pose_hook
    try:
        return sc.build_variant(gen)
    finally:
        sc.VARIANT, sc.add_bones, sc.add_scarf, gen.pose = saved


def parents():
    expected = {name: ('Chest' if k == 0 else sc.SCARF[k - 1]) for k, name in enumerate(sc.SCARF)}
    for prefix, (parent, _) in CHAINS.items():
        names = bones_of(prefix)
        expected[names[0]], expected[names[1]] = parent, names[0]
    return expected


def check_scene(gen, a, ob, base):
    names = [b.name for b in a.data.bones]
    wanted = set(base) | set(sc.SCARF) | set(NEW)
    require(len(base) == 53, f'the shipped rig has {len(base)} bones, expected 53')
    require(len(names) == len(wanted) == 64 <= sc.MAX_JOINTS, f'unexpected bone count {len(names)}')
    require(set(names) == wanted, f'bone names differ: {sorted(set(names) ^ wanted)}')
    for name, parent in parents().items():
        bone = a.data.bones[name]
        require(bone.parent is not None and bone.parent.name == parent, f'{name} must be a child of {parent}')
        require(parent in ('Chest', 'Head') or bone.use_connect, f'{name} must be connected to {parent}')
    meshes = [o for o in bpy.data.objects if o.type == 'MESH']
    require(meshes == [ob], f'expected one skinned mesh, found {len(meshes)}')
    keys = ob.data.shape_keys
    require(keys is not None and [k.name for k in keys.key_blocks] == ['Basis', *sc.SHAPES], 'shape keys changed')
    basis = keys.key_blocks['Basis'].data
    for shape in sc.SHAPES:
        data = keys.key_blocks[shape].data
        require(any((data[i].co - basis[i].co).length > 1e-6 for i in range(len(data))),
                f'shape key {shape} has no offsets')
    group = {g.index: g.name for g in ob.vertex_groups}
    best = dict.fromkeys(list(sc.SCARF) + NEW, 0.)
    hanging = {'Hair': [], 'Pendant': [], 'Scarf': []}
    torso = []
    for v in ob.data.vertices:
        weights = {group[g.group]: g.weight for g in v.groups if g.weight > 0}
        require(weights and len(weights) <= 4 and abs(sum(weights.values()) - 1) < 1e-4,
                f'vertex {v.index} has bad skin weights')
        for name, w in weights.items():
            if name in best:
                best[name] = max(best[name], w)
        if any(name in NEW for name in weights):
            if weights.get('HairL2', 0) + weights.get('HairR2', 0) >= .5:
                hanging['Hair'].append(v.index)
            elif weights.get('Pendant2', 0) >= .5:
                hanging['Pendant'].append(v.index)
            continue
        if sum(w for name, w in weights.items() if name in sc.SCARF[1:]) >= .5:
            hanging['Scarf'].append(v.index)
        if max(weights, key=weights.get) in TORSO | set(sc.SCARF):
            torso.append(v.index)
    for name, w in best.items():
        require(w > .5, f'no vertex follows {name}')
    for part in ('Hair', 'Pendant'):
        require(hanging[part], f'no hanging {part.lower()} vertices')
    near = {}
    coords = [v.co.copy() for v in ob.data.vertices]
    for part, limit in REST_GAP.items():
        near[(part, 'rest')] = sc.gap(coords, torso, hanging[part])
        require(near[(part, 'rest')] >= limit,
                f'the {part.lower()} rests {near[(part, "rest")] * 1000:.1f} mm from the body')
    arms = {}
    scene, data = bpy.context.scene, a.animation_data
    arm = [i for i in range(len(coords)) if i not in set(torso) and not any(i in h for h in hanging.values())]
    for clip, length in gen.FRAMES.items():
        action = bpy.data.actions[clip]
        data.action = action
        data.action_slot = action.slots[0]
        for frame in sorted({0, length // 4, length // 2, 3 * length // 4, length}):
            scene.frame_set(frame)
            evaluated = ob.evaluated_get(bpy.context.evaluated_depsgraph_get())
            mesh = evaluated.to_mesh()
            try:
                require(len(mesh.vertices) == len(coords), 'the armature changed the vertex count')
                posed = [v.co.copy() for v in mesh.vertices]
            finally:
                evaluated.to_mesh_clear()
            for part in ('Hair', 'Pendant'):
                distance = sc.gap(posed, torso, hanging[part])
                near[(part, clip)] = min(near.get((part, clip), 1.), distance)
                require(distance >= MOTION_GAP,
                        f'the {part.lower()} comes within {distance * 1000:.1f} mm of the body in {clip}')
            if arm:
                # Arms may legitimately touch the pendant (for example in Fear); reported only.
                arms[clip] = min(arms.get(clip, 1.), sc.gap(posed, arm, hanging['Pendant']))
    data.action = bpy.data.actions['Idle']
    data.action_slot = data.action.slots[0]
    scene.frame_set(0)
    return near, arms


def check_glb(gen, path, base):
    gltf, binary = sc.read_glb(path)
    nodes, accessors = gltf.get('nodes', []), gltf.get('accessors', [])
    skins = gltf.get('skins', [])
    require(len(skins) == 1, f'expected one skin, found {len(skins)}')
    joints = skins[0]['joints']
    names = [nodes[i].get('name', '') for i in joints]
    wanted = set(base) | set(sc.SCARF) | set(NEW)
    require(len(names) <= sc.MAX_JOINTS, f'{len(names)} joints exceed {sc.MAX_JOINTS}')
    require(len(set(names)) == len(names) == len(wanted) and set(names) == wanted,
            f'joint names differ: {sorted(set(names) ^ wanted)}')
    parent = {child: i for i, node in enumerate(nodes) for child in node.get('children', [])}
    order = {node: k for k, node in enumerate(joints)}
    for k, node in enumerate(joints):
        up = parent.get(node)
        require(up not in order or order[up] < k, f'joint {names[k]} is listed before its parent')
    index = {nodes[i]['name']: i for i in joints}
    for name, expected in parents().items():
        require(parent.get(index[name]) == index[expected], f'{name} is not a child of {expected} in the GLB')
    skinned = [node for node in nodes if 'skin' in node]
    require(len(skinned) == 1 and sum('mesh' in node for node in nodes) == 1,
            'expected exactly one skinned mesh node')
    mesh = gltf['meshes'][skinned[0]['mesh']]
    targets = mesh.get('extras', {}).get('targetNames', [])
    require(set(sc.SHAPES) <= set(targets), f'morph target names {targets} lack {sc.SHAPES}')
    best = [0.] * len(joints)
    for primitive in mesh['primitives']:
        attributes = primitive['attributes']
        require({'POSITION', 'JOINTS_0', 'WEIGHTS_0'} <= attributes.keys(), 'a primitive lacks skin weights')
        require(len(primitive.get('targets', [])) == len(targets), 'a primitive lacks morph targets')
        ids = sc.vec4(gltf, binary, attributes['JOINTS_0'])
        weights = sc.vec4(gltf, binary, attributes['WEIGHTS_0'])
        require(len(ids) == len(weights) == accessors[attributes['POSITION']]['count'],
                'skin channels do not match the vertices')
        for row, ws in zip(ids, weights):
            require(abs(sum(ws) - 1) < .02, 'skin weights do not sum to one')
            for joint, w in zip(row, ws):
                if w > 0:
                    require(joint < len(joints), 'a skin weight names a missing joint')
                    best[joint] = max(best[joint], w)
    for name in list(sc.SCARF) + NEW:
        require(best[names.index(name)] > .5, f'no exported vertex follows {name}')
    clips = {anim['name']: anim for anim in gltf.get('animations', [])}
    require(set(gen.FRAMES) <= clips.keys(), f'missing clips: {sorted(set(gen.FRAMES) - clips.keys())}')
    for clip, length in gen.FRAMES.items():
        anim = clips[clip]
        channels = anim['channels']
        times = [accessors[anim['samplers'][c['sampler']]['input']] for c in channels]
        start, end = min(t['min'][0] for t in times), max(t['max'][0] for t in times)
        require(abs(start) < 1e-4 and abs(end - length / sc.FPS) < 1.5 / sc.FPS,
                f'clip {clip} spans {start:.3f}-{end:.3f} s')
        turned = {c['target'].get('node') for c in channels if c['target']['path'] == 'rotation'}
        for name in base:
            require(index[name] in turned, f'clip {clip} lost its {name} channel')
        for name in list(sc.SCARF[1:]) + NEW:
            require(index[name] in turned, f'clip {clip} does not animate {name}')
    return len(joints), len(targets)


def main():
    dest = sc.destination()
    gen = sc.load_generator()
    a, ob, base = build(gen)
    near, arms = check_scene(gen, a, ob, base)
    blend, glb = dest / f'{VARIANT}.blend', dest / f'{VARIANT}.glb'
    require(not blend.exists() and not glb.exists(), f'{dest} gained files during the run; nothing was overwritten')
    bpy.ops.wm.save_as_mainfile(filepath=str(blend))
    result = bpy.ops.export_scene.gltf(filepath=str(glb), export_format='GLB', export_animations=True,
                                       export_animation_mode='ACTIONS', export_force_sampling=True,
                                       export_skins=True, export_morph=True, export_yup=True)
    require('FINISHED' in result, 'glTF export did not finish')
    joints, morphs = check_glb(gen, glb, base)
    print(f'{VARIANT}: {len(ob.data.vertices)} vertices, {joints} joints, {morphs} morph targets')
    print('closest distance to the torso in metres:', {f'{p} {c}': round(d, 4) for (p, c), d in near.items()})
    print('closest arm-to-pendant distance per clip (reported only):', {k: round(v, 4) for k, v in arms.items()})
    print(f'wrote {blend.name} and {glb.name} to {dest}')


if __name__ == '__main__':
    try:
        main()
    except sc.CheckFailed as error:
        print(f'cinema_strands: FAILED: {error}', file=sys.stderr)
        sys.exit(1)
