'''Original writing pen prop for LuRo cinema. Blender 4.2 or newer, metres, Z up (glTF +Y up).

Usage (from any folder; nothing is written except OUTPUT):

    blender --background --factory-startup --python-exit-code 1 --python tools/cinema_pen.py -- OUTPUT.glb

Contract checked before export: the origin is the exact pen tip and the straight shaft runs
along +Z (glTF +Y) to 0.14 m. The tip cone widens from the point to the 0.005 m shaft radius
over the first 0.014 m, and nothing is wider than the shaft, so the LuRo tripod pen socket
(`pen_socket`, radius 0.005) holds it directly. One bone `Pen` at the origin carries every
vertex; there is no animation. Generated files are not stored in git.
'''
import sys
from math import cos, pi, sin
from pathlib import Path

import bpy

LENGTH, RADIUS = .14, .005
SIDES = 32
# (height, radius, material of the band below this row), from the tip upward.
PROFILE = [
    (0., .0004, 'tip'), (.006, RADIUS * .55, 'tip'), (.012, RADIUS * .92, 'tip'),
    (.014, RADIUS, 'barrel'), (.115, RADIUS, 'barrel'), (.117, RADIUS, 'cap'),
    (.137, RADIUS, 'cap'), (LENGTH, RADIUS * .6, 'cap'),
]
# name: (base colour, metallic, roughness)
MATERIALS = {
    'tip': ((.75, .72, .68), 1., .25),
    'barrel': ((.04, .05, .09), .1, .35),
    'cap': ((.02, .02, .025), .05, .5),
}
ORDER = list(MATERIALS)


def output():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    if len(argv) != 1 or not argv[0].lower().endswith('.glb'):
        raise SystemExit('Usage: blender --background --factory-startup --python-exit-code 1 '
                         '--python tools/cinema_pen.py -- OUTPUT.glb')
    out = Path(argv[0]).expanduser().resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    return out


def material(name):
    colour, metallic, roughness = MATERIALS[name]
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes['Principled BSDF']
    bsdf.inputs['Base Color'].default_value = (*colour, 1.)
    bsdf.inputs['Metallic'].default_value = metallic
    bsdf.inputs['Roughness'].default_value = roughness
    return mat


def build():
    verts, faces, mats = [], [], []
    for z, r, _ in PROFILE:
        for i in range(SIDES):
            a = 2 * pi * i / SIDES
            verts.append((r * cos(a), r * sin(a), z))
    for k in range(len(PROFILE) - 1):
        for i in range(SIDES):
            j = (i + 1) % SIDES
            faces.append((k * SIDES + i, k * SIDES + j, (k + 1) * SIDES + j, (k + 1) * SIDES + i))
            mats.append(PROFILE[k + 1][2])
    tip = len(verts)
    verts.append((0., 0., 0.))
    for i in range(SIDES):
        faces.append((tip, (i + 1) % SIDES, i))
        mats.append('tip')
    top, last = len(verts), (len(PROFILE) - 1) * SIDES
    verts.append((0., 0., LENGTH))
    for i in range(SIDES):
        faces.append((top, last + i, last + (i + 1) % SIDES))
        mats.append('cap')
    mesh = bpy.data.meshes.new('WritingPen')
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    for name in ORDER:
        mesh.materials.append(material(name))
    for poly, m in zip(mesh.polygons, mats):
        poly.material_index = ORDER.index(m)
        poly.use_smooth = True
    pen = bpy.data.objects.new('WritingPen', mesh)
    scene = bpy.context.scene
    scene.collection.objects.link(pen)
    rig = bpy.data.objects.new('PenRig', bpy.data.armatures.new('PenRig'))
    scene.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode='EDIT')
    bone = rig.data.edit_bones.new('Pen')
    bone.head, bone.tail = (0., 0., 0.), (0., 0., LENGTH)
    bpy.ops.object.mode_set(mode='OBJECT')
    pen.parent = rig
    pen.modifiers.new('Armature', 'ARMATURE').object = rig
    pen.vertex_groups.new(name='Pen').add(list(range(len(verts))), 1., 'REPLACE')
    return pen


def check(pen):
    co = [v.co for v in pen.data.vertices]
    zs = [c.z for c in co]
    radii = [(c.x * c.x + c.y * c.y) ** .5 for c in co]
    if abs(min(zs)) > 1e-9 or abs(max(zs) - LENGTH) > 1e-9:
        raise SystemExit('The shaft must run from the tip at the origin to 0.14 m')
    if max(radii) > RADIUS + 1e-9:
        raise SystemExit('Nothing may be wider than the 0.005 m shaft')
    if sum(1 for c in co if c.length < 1e-9) != 1:
        raise SystemExit('The origin must be the single tip vertex')


def main():
    out = output()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    pen = build()
    check(pen)
    bpy.ops.export_scene.gltf(filepath=str(out), export_format='GLB', export_yup=True,
                              export_skins=True, export_animations=False)
    print(f'Wrote {out}')


if __name__ == '__main__':
    main()
