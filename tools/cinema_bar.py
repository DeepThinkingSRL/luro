'''Straight handle bar prop for LuRo cinema two-hand contacts. Blender 5.3, metres, Z up
(glTF +Y up).

Usage (from any folder; nothing is written except OUTPUT):

    blender --background --factory-startup --python-exit-code 1 --python tools/cinema_bar.py -- OUTPUT.glb

Contract checked before export: the origin is the exact centre of a straight shaft that runs
along X from -0.35 to 0.35 m with radius 0.016 m, so the luro_direct_3d two_hand_handle
contact (handle +X axis, +Y up, radius 0.016, length 0.7) matches it. Two slightly wider end
caps (radius 0.02) stop at the shaft ends. No armature, no animation. Generated files are not
stored in git.
'''
import sys
from math import cos, pi, sin
from pathlib import Path

import bpy

HALF, RADIUS, CAP_RADIUS, CAP = .35, .016, .02, .025
SIDES = 40
MATERIALS = {
    'steel': ((.55, .56, .58), 1., .3),
    'rubber': ((.02, .02, .022), 0., .8),
}
ORDER = list(MATERIALS)


def output():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    if len(argv) != 1 or not argv[0].lower().endswith('.glb'):
        raise SystemExit('Usage: blender --background --factory-startup --python-exit-code 1 '
                         '--python tools/cinema_bar.py -- OUTPUT.glb')
    out = Path(argv[0]).expanduser().resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    return out


def tube(verts, faces, mats, x0, x1, r, mat):
    '''Closed cylinder along X between x0 and x1.'''
    base = len(verts)
    for x in (x0, x1):
        for k in range(SIDES):
            t = 2 * pi * k / SIDES
            verts.append((x, r * cos(t), r * sin(t)))
    for k in range(SIDES):
        j = (k + 1) % SIDES
        faces.append((base + k, base + j, base + SIDES + j, base + SIDES + k))
        mats.append(ORDER.index(mat))
    faces.append(tuple(base + k for k in reversed(range(SIDES))))
    mats.append(ORDER.index(mat))
    faces.append(tuple(base + SIDES + k for k in range(SIDES)))
    mats.append(ORDER.index(mat))


def main():
    out = output()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    verts, faces, mats = [], [], []
    tube(verts, faces, mats, -HALF + CAP, HALF - CAP, RADIUS, 'steel')
    tube(verts, faces, mats, -HALF, -HALF + CAP, CAP_RADIUS, 'rubber')
    tube(verts, faces, mats, HALF - CAP, HALF, CAP_RADIUS, 'rubber')
    # Contract: shaft radius and extent along X.
    shaft = [v for v in verts[:2 * SIDES]]
    assert all(abs((v[1] ** 2 + v[2] ** 2) ** .5 - RADIUS) < 1e-6 for v in shaft)
    assert abs(min(v[0] for v in verts) + HALF) < 1e-6 and abs(max(v[0] for v in verts) - HALF) < 1e-6
    mesh = bpy.data.meshes.new('cinema_bar')
    mesh.from_pydata(verts, [], faces)
    for name, (colour, metallic, roughness) in MATERIALS.items():
        m = bpy.data.materials.new(name)
        m.use_nodes = True
        bsdf = m.node_tree.nodes['Principled BSDF']
        bsdf.inputs['Base Color'].default_value = (*colour, 1.)
        bsdf.inputs['Metallic'].default_value = metallic
        bsdf.inputs['Roughness'].default_value = roughness
        mesh.materials.append(m)
    for poly, m in zip(mesh.polygons, mats):
        poly.material_index = m
        poly.use_smooth = len(poly.vertices) == 4
    mesh.validate()
    obj = bpy.data.objects.new('cinema_bar', mesh)
    bpy.context.scene.collection.objects.link(obj)
    bpy.ops.export_scene.gltf(filepath=str(out), export_format='GLB', export_yup=True,
                              export_apply=True, export_animations=False)
    print(f'wrote {out}')


main()
