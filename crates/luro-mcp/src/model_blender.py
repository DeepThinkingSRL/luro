"""Built-in Blender worker. Only structured shape data is read from the client."""
import json
import math
from pathlib import Path
import sys

import bpy
from mathutils import Euler, Quaternion, Vector

recipe = Path(sys.argv[sys.argv.index("--") + 1])
spec = json.loads(recipe.read_text(encoding="utf-8"))
parts = spec["parts"]
rigged = spec.get("rig") == "humanoid"
assignments = []
bpy.ops.wm.read_factory_settings(use_empty=True)
materials = {}


def material(rgb):
    if rgb not in materials:
        color = tuple((v / 255.0) ** 2.2 for v in bytes.fromhex(rgb[1:])) + (1.0,)
        mat = bpy.data.materials.new(rgb)
        mat.diffuse_color = color
        mat.use_nodes = True
        shader = mat.node_tree.nodes.get("Principled BSDF")
        shader.inputs["Base Color"].default_value = color
        shader.inputs["Roughness"].default_value = 0.44
        materials[rgb] = mat
    return materials[rgb]


def make_mesh(kind, sides):
    if kind == "box":
        bpy.ops.mesh.primitive_cube_add(size=1)
    elif kind == "sphere":
        bpy.ops.mesh.primitive_uv_sphere_add(segments=sides, ring_count=max(4, sides // 2), radius=0.5)
    elif kind == "gem":
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=0.5)
    elif kind == "torus":
        bpy.ops.mesh.primitive_torus_add(major_segments=max(12, sides), minor_segments=10,
                                        major_radius=0.45, minor_radius=0.05)
    else:
        bpy.ops.mesh.primitive_cone_add(vertices=sides, radius1=0.5,
                                        radius2=0 if kind == "cone" else 0.5, depth=1)
    return bpy.context.object


# Convert the editor's Y-up transforms to Blender Z-up. Bake dimensions
# before beveling so edges have a constant width even on long beams.
basis = Quaternion((1, 0, 0), math.pi / 2)
for i, part in enumerate(parts):
    kind = part["shape"]
    obj = make_mesh(kind, part["sides"])
    obj.name = f"{i:03d} {kind}"
    x, y, z = part["size"]
    obj.dimensions = (x, z, y)
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    obj.data.materials.append(material(part["color"]))
    if kind in ("sphere", "torus"):
        for poly in obj.data.polygons:
            poly.use_smooth = True
    if part["bevel"] > 0:
        bevel = obj.modifiers.new("Edge highlights", "BEVEL")
        bevel.width = min(part["bevel"], 0.4 * min(x, y, z))
        bevel.segments = 3
        bevel.harden_normals = True
        obj.modifiers.new("Face normals", "WEIGHTED_NORMAL")
    local = Euler(tuple(math.radians(a) for a in part["rotation_deg"]), "XYZ").to_quaternion()
    for n in range(part["repeat"]):
        item = obj
        if n:
            item = obj.copy()
            bpy.context.collection.objects.link(item)
        orbit = Quaternion((0, 1, 0), math.tau * n / part["repeat"])
        if rigged:
            assignments.append((item, part["bone"]))
        item.location = basis @ orbit @ Vector(part["position"])
        item.rotation_mode = "QUATERNION"
        item.rotation_quaternion = basis @ orbit @ local @ basis.inverted()
    bpy.ops.object.select_all(action="DESELECT")

if rigged:
    build_humanoid(assignments)

bpy.ops.wm.save_as_mainfile(filepath=str(recipe.with_suffix(".blend")), check_existing=False)
bpy.ops.export_scene.gltf(filepath=str(recipe.with_suffix(".glb")), export_format="GLB",
                          export_apply=True, export_animations=rigged, export_yup=True,
                          export_animation_mode='NLA_TRACKS' if rigged else 'ACTIONS')
