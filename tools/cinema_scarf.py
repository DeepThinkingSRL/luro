'''Mara with a burgundy winter scarf, a project-local variant of the shipped LuRo humanoid.

Blender 5.3, metres, -Y forward, Z up, as in tools/humanoids/generate.py.

Usage, with a new or empty destination directory outside this repository:

    blender --background --factory-startup --python-exit-code 1 --python tools/cinema_scarf.py -- DEST

It writes DEST/mara_scarf.blend and DEST/mara_scarf.glb. The shipped generator is imported
unchanged and its rig, mesh, morph and animation functions are reused directly. This script
never writes into tools/humanoids or target/humanoids. Importing the generator only creates
its output folder if that folder is missing. The script adds five connected scarf bones under
Chest, a knitted collar and a tapered tail with narrow golden trim. It checks the scene,
exports, then re-reads the GLB and fails loudly when a bone, weight channel, clip or morph is
missing.
'''
import importlib.util
import json
import struct
import sys
from math import pi, sin
from pathlib import Path

import bpy
from mathutils.kdtree import KDTree

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
GENERATOR = HERE / 'humanoids' / 'generate.py'
BASE, VARIANT = 'mara', 'mara_scarf'
SHAPES = ('Blink', 'Smile', 'JawOpen')
SCARF = ('Scarf1', 'Scarf2', 'Scarf3', 'Scarf4', 'Scarf5')
# Joint positions in the generator design space (feet at z=0; it lowers everything by 0.85).
# Scarf1 anchors the collar at the back of the neck; Scarf2-5 hang down the back.
JOINTS = ((.010, .095, 1.475), (.030, .125, 1.400), (.038, .142, 1.300),
          (.041, .148, 1.190), (.043, .152, 1.080), (.045, .156, 1.030))
MAX_JOINTS = 64
FPS = 24
# build() appends these two shared colours after the palette; art() refers to them as 9 and 10.
DARK, WHITE = (.006, .005, .007), (.95, .97, .97)
BURGUNDY, GOLD = (.30, .018, .03), (.80, .48, .12)  # linear RGB
WOOL, TRIM = 11, 12  # material indices of the scarf colours in the extended palette
REST_GAP, MOTION_GAP = .012, .008  # metres between the hanging tail and the body

# Cross-sections (z, x, y, half width, half depth), bottom to top, in design space.
COLLAR = ((1.432, 0, .004, .168, .098), (1.442, 0, .004, .152, .097),
          (1.458, 0, .006, .130, .094), (1.474, 0, .008, .112, .090),
          (1.488, 0, .009, .100, .086), (1.498, 0, .010, .094, .083))
ROLL = ((1.436, 0, -.004, .174, .104), (1.449, 0, -.006, .162, .103),
        (1.462, 0, -.006, .146, .099))
TAIL = ((1.030, .045, .156, .030, .0070), (1.055, .044, .154, .032, .0075),
        (1.080, .043, .152, .034, .0080), (1.135, .042, .150, .037, .0085),
        (1.190, .041, .148, .040, .0090), (1.245, .040, .145, .043, .0095),
        (1.300, .038, .142, .045, .0100), (1.350, .035, .135, .047, .0105),
        (1.400, .030, .125, .048, .0110), (1.440, .020, .110, .048, .0110),
        (1.470, .012, .098, .046, .0110))
# Per clip: backward lift, flap and side sway in radians per hanging bone. Lift always
# exceeds flap, so the baked clips only swing the tail away from the back.
MOTION = {'Idle': (.015, .010, .012), 'Walk': (.050, .035, .030),
          'Run': (.100, .050, .040), 'Act': (.020, .015, .020), 'Fear': (.070, .020, .012)}
COMPONENTS = {5121: ('B', 1, 255), 5123: ('H', 2, 65535), 5125: ('I', 4, 0), 5126: ('f', 4, 0)}


class CheckFailed(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckFailed(message)


def destination():
    '''The single path after --, created when missing; refused when it is not empty.'''
    args = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    require(len(args) == 1, 'pass exactly one new or empty destination directory after --')
    raw = Path(args[0]).expanduser()
    require(not raw.is_symlink(), f'{raw} is a symbolic link')
    dest = raw.resolve()
    require(dest != REPO and REPO not in dest.parents,
            'choose a destination outside the repository so generated media is not committed')
    if dest.exists():
        require(dest.is_dir(), f'{dest} is not a directory')
        require(not any(dest.iterdir()), f'{dest} is not empty; nothing was written')
    else:
        dest.mkdir(parents=True)
    return dest


def load_generator():
    require(GENERATOR.is_file(), f'missing {GENERATOR.name} in tools/humanoids')
    spec = importlib.util.spec_from_file_location('luro_humanoids_generate', GENERATOR)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    for name in ('rig', 'build', 'animate', 'pose', 'art', 'blend', 'PALETTES', 'FRAMES'):
        require(hasattr(module, name), f'the humanoid generator no longer defines {name}')
    require(len(module.PALETTES[BASE]) == 9, 'the Mara palette changed size; update WOOL and TRIM')
    return module


def lowered(p):
    return p[0], p[1], p[2] - .85


def at(rows, z):
    '''Cross-section of a profile at height z, linearly interpolated.'''
    for low, high in zip(rows, rows[1:]):
        if low[0] <= z <= high[0]:
            u = (z - low[0]) / (high[0] - low[0])
            return tuple(a + (b - a) * u for a, b in zip(low, high))
    raise CheckFailed(f'height {z} is outside a scarf profile')


def band(rows, z0, z1, extra):
    '''A narrow trim ring sitting just outside a profile between two heights.'''
    return [(z, x, y, rx + extra, ry + extra) for z, x, y, rx, ry in (at(rows, z0), at(rows, z1))]


def knit(x, y, z, t):
    k = 1 + .01 * sin(24 * t)
    return x * k, y * k, z


def flow(x, y, z, t):
    return x + .005 * sin(30 * z), y, z


def add_scarf(gen, ring):
    '''Adds the scarf through the generator ring builder, so it joins the same skinned mesh.'''
    collar = gen.blend((1.435, 'Chest'), (1.495, 'Scarf1'))
    tail = gen.blend((1.055, 'Scarf5'), (1.135, 'Scarf4'), (1.245, 'Scarf3'),
                     (1.35, 'Scarf2'), (1.4375, 'Scarf1'))
    ring(collar, WOOL, COLLAR, 48, knit)
    ring(collar, WOOL, ROLL, 48, knit)
    ring(collar, TRIM, band(COLLAR, 1.4925, 1.4975, .0025), 48, knit)
    ring(tail, WOOL, TAIL, 24, flow)
    for z0, z1 in ((1.040, 1.046), (1.058, 1.063)):
        ring(tail, TRIM, band(TAIL, z0, z1, .0022), 24, flow)
    _, x, y, half, _ = TAIL[0]
    for u in (-.8, -.4, 0, .4, .8):
        ring('Scarf5', WOOL, [(.996, x + u * half, y, .0032, .0028),
                              (1.036, x + u * half, y, .0036, .0030)], 8, flow)


def add_bones(a):
    bpy.context.view_layer.objects.active = a
    bpy.ops.object.mode_set(mode='EDIT')
    bones = a.data.edit_bones
    for k, name in enumerate(SCARF):
        require(name not in bones, f'the shipped rig already has a bone named {name}')
        bone = bones.new(name)
        bone.head, bone.tail = lowered(JOINTS[k]), lowered(JOINTS[k + 1])
        bone.roll = 0
        # Look the parent up by name: new() may invalidate earlier edit bone references.
        bone.parent = bones['Chest' if k == 0 else SCARF[k - 1]]
        bone.use_connect = k > 0
    bpy.ops.object.mode_set(mode='OBJECT')


def build_variant(gen):
    '''Runs the shipped rig, build and animate steps with the scarf hooked into art and pose.'''
    art, pose = gen.art, gen.pose

    def art_with_scarf(ring, ball, name):
        art(ring, ball, name)
        if name == VARIANT:
            add_scarf(gen, ring)

    def pose_with_scarf(clip, t):
        rotations, locations = pose(clip, t)
        lift, flap, sway = MOTION.get(clip, (0, 0, 0))
        beat = 2 if clip in ('Walk', 'Run') else 1
        for k, name in enumerate(SCARF[1:], 1):
            phase = 2 * pi * t - .7 * k
            rotations[name] = (lift + flap * sin(beat * phase), sway * sin(phase), 0)
        return rotations, locations

    gen.PALETTES[VARIANT] = list(gen.PALETTES[BASE]) + [DARK, WHITE, BURGUNDY, GOLD]
    gen.art, gen.pose = art_with_scarf, pose_with_scarf
    try:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        a = gen.rig()
        base = [b.name for b in a.data.bones]
        add_bones(a)
        ob = gen.build(a, VARIANT)
        for index, roughness in ((WOOL, .85), (TRIM, .42)):
            node = ob.data.materials[index].node_tree.nodes.get('Principled BSDF')
            node.inputs['Roughness'].default_value = roughness
        gen.animate(a)
        bpy.context.view_layer.objects.active = a
    finally:
        gen.art, gen.pose = art, pose
        gen.PALETTES.pop(VARIANT, None)
    return a, ob, base


def gap(coords, body, hanging):
    '''Smallest distance from a hanging scarf vertex to any body vertex.'''
    tree = KDTree(len(body))
    for i in body:
        tree.insert(coords[i], i)
    tree.balance()
    return min(tree.find(coords[i])[2] for i in hanging)


def check_scene(gen, a, ob, base):
    names = [b.name for b in a.data.bones]
    require(len(base) == 53, f'the shipped rig has {len(base)} bones, expected 53')
    require(len(names) == len(base) + len(SCARF) <= MAX_JOINTS, f'unexpected bone count {len(names)}')
    require(set(names) == set(base) | set(SCARF), 'bone names differ from the shipped rig plus the scarf')
    for k, name in enumerate(SCARF):
        bone, parent = a.data.bones[name], 'Chest' if k == 0 else SCARF[k - 1]
        require(bone.parent is not None and bone.parent.name == parent, f'{name} must be a child of {parent}')
        require(k == 0 or bone.use_connect, f'{name} must be connected to {parent}')
    meshes = [o for o in bpy.data.objects if o.type == 'MESH']
    require(meshes == [ob], f'expected one skinned mesh, found {len(meshes)}')
    require(ob.parent == a and any(m.type == 'ARMATURE' and m.object == a for m in ob.modifiers),
            'the mesh is not skinned to the rig')
    keys = ob.data.shape_keys
    require(keys is not None and [k.name for k in keys.key_blocks] == ['Basis', *SHAPES], 'shape keys changed')
    basis = keys.key_blocks['Basis'].data
    for shape in SHAPES:
        data = keys.key_blocks[shape].data
        require(any((data[i].co - basis[i].co).length > 1e-6 for i in range(len(data))),
                f'shape key {shape} has no offsets')
    group = {g.index: g.name for g in ob.vertex_groups}
    best, hanging = dict.fromkeys(SCARF, 0.), []
    for v in ob.data.vertices:
        weights = [(group[g.group], g.weight) for g in v.groups if g.weight > 0]
        require(weights and len(weights) <= 4 and abs(sum(w for _, w in weights) - 1) < 1e-4,
                f'vertex {v.index} has bad skin weights')
        for name, w in weights:
            if name in best:
                best[name] = max(best[name], w)
        if sum(w for name, w in weights if name in SCARF[1:]) >= .5:
            hanging.append(v.index)
    for name, w in best.items():
        require(w > .5, f'no vertex follows {name}')
    scarf = {i for p in ob.data.polygons if p.material_index in (WOOL, TRIM) for i in p.vertices}
    require(hanging and set(hanging) <= scarf, 'scarf weights leaked onto the body')
    body = [i for i in range(len(ob.data.vertices)) if i not in scarf]
    gaps = {'rest': gap([v.co for v in ob.data.vertices], body, hanging)}
    rest = gaps['rest']
    require(rest >= REST_GAP, f'the scarf tail rests {rest * 1000:.1f} mm from the body')
    scene, data = bpy.context.scene, a.animation_data
    for clip, length in gen.FRAMES.items():
        action = bpy.data.actions[clip]
        data.action = action
        data.action_slot = action.slots[0]
        worst = None
        for frame in sorted({0, length // 4, length // 2, 3 * length // 4, length}):
            scene.frame_set(frame)
            evaluated = ob.evaluated_get(bpy.context.evaluated_depsgraph_get())
            mesh = evaluated.to_mesh()
            try:
                require(len(mesh.vertices) == len(ob.data.vertices), 'the armature changed the vertex count')
                distance = gap([v.co.copy() for v in mesh.vertices], body, hanging)
            finally:
                evaluated.to_mesh_clear()
            worst = distance if worst is None else min(worst, distance)
        gaps[clip] = worst
        require(worst >= MOTION_GAP, f'the scarf tail comes within {worst * 1000:.1f} mm of the body in {clip}')
    data.action = bpy.data.actions['Idle']
    data.action_slot = data.action.slots[0]
    scene.frame_set(0)
    return gaps


def read_glb(path):
    data = path.read_bytes()
    require(len(data) >= 28, f'{path.name} is too short')
    magic, version, length, size, kind = struct.unpack_from('<5I', data)
    require(magic == 0x46546C67 and version == 2 and length == len(data), f'{path.name} is not a GLB 2.0 file')
    require(kind == 0x4E4F534A, f'{path.name} does not start with a JSON chunk')
    gltf = json.loads(data[20:20 + size])
    binary, offset = b'', 20 + size
    if offset + 8 <= len(data):
        size, kind = struct.unpack_from('<2I', data, offset)
        require(kind == 0x004E4942, f'{path.name} has an unexpected second chunk')
        binary = data[offset + 8:offset + 8 + size]
    return gltf, binary


def vec4(gltf, binary, index):
    accessor = gltf['accessors'][index]
    require(accessor['type'] == 'VEC4' and 'sparse' not in accessor and 'bufferView' in accessor,
            f'accessor {index} is not a dense VEC4')
    require(accessor['componentType'] in COMPONENTS, f'accessor {index} has an unknown component type')
    view = gltf['bufferViews'][accessor['bufferView']]
    require(view.get('buffer', 0) == 0, f'accessor {index} is not in the GLB binary chunk')
    code, size, scale = COMPONENTS[accessor['componentType']]
    stride = view.get('byteStride', 4 * size)
    start = view.get('byteOffset', 0) + accessor.get('byteOffset', 0)
    count = accessor['count']
    require(count == 0 or start + stride * (count - 1) + 4 * size <= len(binary),
            f'accessor {index} overruns the binary chunk')
    values = [struct.unpack_from('<4' + code, binary, start + i * stride) for i in range(count)]
    if accessor.get('normalized') and scale:
        values = [tuple(v / scale for v in row) for row in values]
    return values


def check_glb(gen, path, base):
    gltf, binary = read_glb(path)
    nodes, accessors = gltf.get('nodes', []), gltf.get('accessors', [])
    skins = gltf.get('skins', [])
    require(len(skins) == 1, f'expected one skin, found {len(skins)}')
    joints = skins[0]['joints']
    names = [nodes[i].get('name', '') for i in joints]
    wanted = set(base) | set(SCARF)
    require(len(names) <= MAX_JOINTS, f'{len(names)} joints exceed {MAX_JOINTS}')
    require(len(set(names)) == len(names) == len(wanted), f'unexpected joints {names}')
    require(set(names) == wanted, f'joint names differ: {sorted(set(names) ^ wanted)}')
    if 'inverseBindMatrices' in skins[0]:
        require(accessors[skins[0]['inverseBindMatrices']]['count'] == len(joints),
                'inverse bind matrices do not match the joints')
    parent = {child: i for i, node in enumerate(nodes) for child in node.get('children', [])}
    order = {node: k for k, node in enumerate(joints)}
    for k, node in enumerate(joints):
        up = parent.get(node)
        # The renderer propagates secondary rotations to later joints only.
        require(up not in order or order[up] < k, f'joint {names[k]} is listed before its parent')
    index = {nodes[i]['name']: i for i in joints}
    for k, name in enumerate(SCARF):
        expected = 'Chest' if k == 0 else SCARF[k - 1]
        require(parent.get(index[name]) == index[expected], f'{name} is not a child of {expected} in the GLB')
    skinned = [node for node in nodes if 'skin' in node]
    require(len(skinned) == 1 and sum('mesh' in node for node in nodes) == 1,
            'expected exactly one skinned mesh node')
    mesh = gltf['meshes'][skinned[0]['mesh']]
    targets = mesh.get('extras', {}).get('targetNames', [])
    require(set(SHAPES) <= set(targets), f'morph target names {targets} lack {SHAPES}')
    best, used, triangles = [0.] * len(joints), set(), 0
    for primitive in mesh['primitives']:
        attributes = primitive['attributes']
        require({'POSITION', 'JOINTS_0', 'WEIGHTS_0'} <= attributes.keys(), 'a primitive lacks skin weights')
        require(len(primitive.get('targets', [])) == len(targets), 'a primitive lacks morph targets')
        ids = vec4(gltf, binary, attributes['JOINTS_0'])
        weights = vec4(gltf, binary, attributes['WEIGHTS_0'])
        require(len(ids) == len(weights) == accessors[attributes['POSITION']]['count'],
                'skin channels do not match the vertices')
        for row, ws in zip(ids, weights):
            require(abs(sum(ws) - 1) < .02, 'skin weights do not sum to one')
            for joint, w in zip(row, ws):
                if w > 0:
                    require(joint < len(joints), 'a skin weight names a missing joint')
                    best[joint] = max(best[joint], w)
        if 'material' in primitive:
            used.add(gltf['materials'][primitive['material']].get('name'))
        triangles += accessors[primitive.get('indices', attributes['POSITION'])]['count'] // 3
    for name in SCARF:
        require(best[names.index(name)] > .5, f'no exported vertex follows {name}')
    require(f'{VARIANT}{WOOL}' in used and f'{VARIANT}{TRIM}' in used, 'the scarf materials were not exported')
    clips = {anim['name']: anim for anim in gltf.get('animations', [])}
    require(set(gen.FRAMES) <= clips.keys(), f'missing clips: {sorted(set(gen.FRAMES) - clips.keys())}')
    coverage = {}
    for clip, length in gen.FRAMES.items():
        anim = clips[clip]
        channels = anim['channels']
        require(channels, f'clip {clip} is empty')
        times = [accessors[anim['samplers'][c['sampler']]['input']] for c in channels]
        start, end = min(t['min'][0] for t in times), max(t['max'][0] for t in times)
        require(abs(start) < 1e-4 and abs(end - length / FPS) < 1.5 / FPS,
                f'clip {clip} spans {start:.3f}-{end:.3f} s')
        turned = {c['target'].get('node') for c in channels if c['target']['path'] == 'rotation'}
        for name in SCARF[1:]:
            require(index[name] in turned, f'clip {clip} does not animate {name}')
        coverage[clip] = len(turned & set(joints))
    return len(joints), triangles, len(targets), coverage


def main():
    dest = destination()
    gen = load_generator()
    a, ob, base = build_variant(gen)
    gaps = check_scene(gen, a, ob, base)
    blend, glb = dest / f'{VARIANT}.blend', dest / f'{VARIANT}.glb'
    require(not blend.exists() and not glb.exists(), f'{dest} gained files during the run; nothing was overwritten')
    bpy.ops.wm.save_as_mainfile(filepath=str(blend))
    result = bpy.ops.export_scene.gltf(filepath=str(glb), export_format='GLB', export_animations=True,
                                       export_animation_mode='ACTIONS', export_force_sampling=True,
                                       export_skins=True, export_morph=True, export_yup=True)
    require('FINISHED' in result, 'glTF export did not finish')
    joints, triangles, morphs, coverage = check_glb(gen, glb, base)
    print(f'{VARIANT}: {len(ob.data.vertices)} vertices, {joints} joints, {triangles} triangles, {morphs} morph targets')
    print('joints rotated per clip:', coverage)
    print('closest tail-to-body distance in metres:', {k: round(v, 4) for k, v in gaps.items()})
    print(f'wrote {blend.name} and {glb.name} to {dest}')


if __name__ == '__main__':
    try:
        main()
    except CheckFailed as error:
        print(f'cinema_scarf: FAILED: {error}', file=sys.stderr)
        sys.exit(1)
