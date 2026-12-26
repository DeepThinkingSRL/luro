'''Original storm lantern prop for LuRo cinema. Blender 5.3, metres, Z up (glTF +Y up).

Usage (from any folder; nothing is written except OUTPUT):

    blender --background --factory-startup --python-exit-code 1 --python tools/cinema_lantern.py -- OUTPUT.glb

Contract checked before export: the origin is the exact centre of the straight top grip, which
runs along X from -0.09 to 0.09 m with radius 0.011 m, so a LuRo hand grasp socket (+X along
the grip, +Y up) holds it directly. Nothing rises above the grip radius, the bail drops 0.115 m
to the hood, the body stays within 0.073 m of the vertical axis and the foot rests at -0.32 m.
One bone carries a gentle Idle sway about the grip. The bright core is an opaque material
colour (with an emissive factor), not a light. Generated files are not stored in git.
'''
import sys
from math import cos, pi, sin, sqrt
from pathlib import Path

import bpy
from mathutils import Euler, Vector

GRIP_HALF, GRIP_RADIUS = .09, .011
HOOD_TOP, BOTTOM, BODY_RADIUS = -.115, -.32, .073
IDLE_FRAMES = 48
# name: (base colour, metallic, roughness, emission strength)
MATERIALS = {
    'enamel': ((.012, .075, .085), .15, .32, 0.),
    'brass': ((.78, .53, .22), 1., .28, 0.),
    'core': ((1., .80, .47), 0., .45, 1.2),
    'stay': ((.008, .05, .058), .2, .38, 0.),
}
ORDER = list(MATERIALS)


def output():
    argv = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
    if len(argv) != 1 or not argv[0].lower().endswith('.glb'):
        raise SystemExit('Usage: blender --background --factory-startup --python-exit-code 1 '
                         '--python tools/cinema_lantern.py -- OUTPUT.glb')
    out = Path(argv[0]).expanduser().resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    return out


class Builder:
    def __init__(self):
        self.verts, self.faces, self.mats, self.smooth = [], [], [], []

    def vert(self, p):
        self.verts.append(tuple(p))
        return len(self.verts) - 1

    def face(self, f, mat, smooth):
        f = [v for i, v in enumerate(f) if v != f[i - 1]]
        if len(f) >= 3:
            self.faces.append(tuple(f))
            self.mats.append(ORDER.index(mat))
            self.smooth.append(smooth)

    def lathe(self, mat, rows, n=48, smooth=True, offset=0., flute=None, centre=(0., 0.)):
        '''Surface of revolution about a vertical axis; rows are (z, radius) going down.'''
        rings = []
        for z, r in rows:
            if r <= 1e-9:
                rings.append([self.vert((centre[0], centre[1], z))] * n)
                continue
            ring = []
            for k in range(n):
                t = offset + 2 * pi * k / n
                rr = r * (flute(z, t) if flute else 1.)
                ring.append(self.vert((centre[0] + rr * cos(t), centre[1] + rr * sin(t), z)))
            rings.append(ring)
        for a, b in zip(rings, rings[1:]):
            for k in range(n):
                j = (k + 1) % n
                self.face([a[k], b[k], b[j], a[j]], mat, smooth)

    def ball(self, mat, c, r, n=16):
        rows = [(c[2] + r * cos(pi * i / (n // 2)), r * sin(pi * i / (n // 2))) for i in range(n // 2 + 1)]
        self.lathe(mat, rows, n, centre=(c[0], c[1]))

    def tube(self, mat, points, radius, n=16):
        '''Round tube swept along a polyline, capped at both ends.'''
        pts = [Vector(p) for p in points]
        rings = []
        for i, p in enumerate(pts):
            t = (pts[min(i + 1, len(pts) - 1)] - pts[max(i - 1, 0)]).normalized()
            ref = Vector((0, 1, 0)) if abs(t.y) < .9 else Vector((1, 0, 0))
            u = t.cross(ref).normalized()
            v = t.cross(u)
            rings.append([self.vert(p + radius * (cos(2 * pi * k / n) * u + sin(2 * pi * k / n) * v))
                          for k in range(n)])
        for a, b in zip(rings, rings[1:]):
            for k in range(n):
                j = (k + 1) % n
                self.face([a[k], a[j], b[j], b[k]], mat, True)
        self.face(rings[0][::-1], mat, True)
        self.face(rings[-1], mat, True)


def lantern():
    g = Builder()
    # Straight brass grip along X with rounded ends that stay inside its radius.
    g.tube('brass', [(-GRIP_HALF, 0, 0), (GRIP_HALF, 0, 0)], GRIP_RADIUS, 24)
    for s in (-1, 1):
        g.ball('brass', (s * GRIP_HALF, 0, 0), GRIP_RADIUS, 16)
        # Bail: drops from each grip end, then curves in to the hood collar.
        g.tube('brass', [(s * x, 0, z) for x, z in ((.09, 0), (.09, -.055), (.087, -.075), (.075, -.093),
                                                     (.055, -.106), (.03, HOOD_TOP))], .0045, 12)
    # Tiered hood: brass collar, two enamel tiers with slim brass rims.
    g.lathe('brass', [(HOOD_TOP, 0), (HOOD_TOP, .03), (-.118, .034), (-.124, .031)])
    g.lathe('enamel', [(-.124, .031), (-.146, .048), (-.149, .05)])
    g.lathe('brass', [(-.149, .05), (-.149, .053), (-.153, .053), (-.153, .047)])
    g.lathe('enamel', [(-.153, .047), (-.157, .052), (-.170, .066), (-.173, .068)])
    g.lathe('brass', [(-.173, .068), (-.173, .071), (-.179, .071), (-.179, .06)])
    # Broad faceted cream-amber core, flat shaded, faces turned toward the stays.
    g.lathe('core', [(-.179, 0), (-.179, .046), (-.195, .056), (-.2275, .06), (-.26, .056), (-.276, .046),
                     (-.276, 0)], 8, smooth=False, offset=pi / 8)
    # Slim brass guard hoops around the core.
    for z in (-.203, -.252):
        g.lathe('brass', [(z + .002, .0605), (z + .002, .064), (z - .002, .064), (z - .002, .0605),
                          (z + .002, .0605)], 40)
    # Four corner stays with brass ends.
    for k in range(4):
        t = pi / 4 + k * pi / 2
        x, y = .063 * cos(t), .063 * sin(t)
        g.tube('stay', [(x, y, -.178), (x, y, -.277)], .0045, 10)
        for z in (-.18, -.275):
            g.ball('brass', (x, y, z), .0055, 10)
    # Cage base ring, enamel fount with a brass band, fluted brass foot.
    g.lathe('brass', [(-.276, .06), (-.276, .069), (-.282, .069), (-.282, .062)])
    g.lathe('enamel', [(-.282, .062), (-.286, .066), (-.298, .066), (-.302, .056)])
    g.lathe('brass', [(-.288, .0662), (-.2885, .0685), (-.2915, .0685), (-.292, .0662)])

    def flute(z, t):
        return 1. - .06 * (.5 + .5 * cos(16 * t)) if z < -.303 else 1.
    g.lathe('brass', [(-.302, .056), (-.306, .05), (-.311, .056), (-.316, .066), (-.3185, .07), (BOTTOM, .069),
                      (BOTTOM, 0)], 64, flute=flute)
    return g


def check(g):
    eps = 1e-6
    zs = [v[2] for v in g.verts]
    assert max(zs) <= GRIP_RADIUS + eps, max(zs)
    assert abs(min(zs) - BOTTOM) < eps, min(zs)
    for x, y, z in g.verts:
        if z > eps:
            assert y * y + z * z <= GRIP_RADIUS ** 2 + eps and abs(x) <= GRIP_HALF + GRIP_RADIUS + eps, (x, y, z)
        if z < HOOD_TOP - .003:
            assert sqrt(x * x + y * y) <= BODY_RADIUS + eps, (x, y, z)
    xs = [v[0] for v in g.verts]
    assert abs(max(xs) - (GRIP_HALF + GRIP_RADIUS)) < eps and abs(min(xs) + GRIP_HALF + GRIP_RADIUS) < eps


def rig():
    data = bpy.data.armatures.new('LanternRig')
    a = bpy.data.objects.new('LanternRig', data)
    bpy.context.collection.objects.link(a)
    bpy.context.view_layer.objects.active = a
    a.select_set(True)
    bpy.ops.object.mode_set(mode='EDIT')
    b = data.edit_bones.new('Lantern')
    b.head, b.tail = (0, 0, 0), (0, 0, -.12)
    bpy.ops.object.mode_set(mode='OBJECT')
    assert 1 <= len(a.data.bones) <= 64
    return a


def build(a, g):
    mesh = bpy.data.meshes.new('StormLantern')
    mesh.from_pydata(g.verts, [], g.faces)
    mesh.update()
    for name in ORDER:
        rgb, metallic, roughness, glow = MATERIALS[name]
        m = bpy.data.materials.new('StormLantern.' + name)
        m.diffuse_color = (*rgb, 1.)
        m.use_nodes = True
        node = m.node_tree.nodes.get('Principled BSDF')
        node.inputs['Base Color'].default_value = (*rgb, 1.)
        node.inputs['Metallic'].default_value = metallic
        node.inputs['Roughness'].default_value = roughness
        if glow:
            node.inputs['Emission Color'].default_value = (*rgb, 1.)
            node.inputs['Emission Strength'].default_value = glow
        mesh.materials.append(m)
    mesh.polygons.foreach_set('material_index', g.mats)
    mesh.polygons.foreach_set('use_smooth', g.smooth)
    ob = bpy.data.objects.new('StormLantern', mesh)
    bpy.context.collection.objects.link(ob)
    ob.parent = a
    group = ob.vertex_groups.new(name='Lantern')
    group.add(list(range(len(g.verts))), 1., 'REPLACE')
    ob.modifiers.new('Skin', 'ARMATURE').object = a
    return ob


def animate(a):
    scene = bpy.context.scene
    scene.render.fps = 24
    scene.frame_start, scene.frame_end = 0, IDLE_FRAMES
    ad = a.animation_data_create()
    action = bpy.data.actions.new('Idle')
    action.use_fake_user = True
    slot = action.slots.new('OBJECT', a.name)
    ad.action, ad.action_slot = action, slot
    action.use_frame_range = True
    action.frame_start, action.frame_end = 0, IDLE_FRAMES
    pb = a.pose.bones['Lantern']
    matrix = pb.bone.matrix_local.to_3x3()
    inverse = matrix.inverted()
    pb.rotation_mode = 'QUATERNION'
    for frame in range(0, IDLE_FRAMES + 1, 2):
        w = 2 * pi * frame / IDLE_FRAMES
        # Pendulum sway about the grip axis plus a slight twist about the vertical; the grip
        # stays horizontal and centred on the origin.
        rotation = Euler((.035 * sin(w), 0, .015 * sin(w + 1.3)))
        pb.rotation_quaternion = (inverse @ rotation.to_matrix() @ matrix).to_quaternion()
        pb.keyframe_insert('rotation_quaternion', frame=frame, group=pb.name)
    scene.frame_set(0)


def main():
    out = output()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    g = lantern()
    check(g)
    a = rig()
    ob = build(a, g)
    animate(a)
    bpy.context.view_layer.objects.active = a
    result = bpy.ops.export_scene.gltf(filepath=str(out), export_format='GLB', export_animations=True,
                                       export_animation_mode='ACTIONS', export_force_sampling=True,
                                       export_skins=True, export_yup=True)
    assert 'FINISHED' in result
    print('storm lantern', len(ob.data.vertices), 'vertices', len(a.data.bones), 'bone ->', out)


if __name__ == '__main__':
    main()
