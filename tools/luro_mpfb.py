import sys
from pathlib import Path

import bpy


source, output = sys.argv[sys.argv.index('--') + 1:]
if Path(source).suffix.lower() == '.mhm':
    bpy.ops.object.select_all(action='SELECT')
    bpy.ops.object.delete()
    lines = Path(source).read_text(encoding='utf8').splitlines()
    lines = [line for line in lines if not line.startswith('skeleton ')]
    lines.insert(0, 'skeleton game_engine.mhskel')
    preset = Path(output).with_suffix('.mhm')
    preset.write_text(chr(10).join(lines) + chr(10), encoding='utf8')
    if 'FINISHED' not in bpy.ops.mpfb.human_from_mhm(filepath=str(preset)):
        raise RuntimeError('mpfb.import')
    rig = next(obj for obj in bpy.context.scene.objects if obj.type == 'ARMATURE')
    root = next(bone for bone in rig.pose.bones if bone.parent is None)
    for frame in (1, 25):
        root.keyframe_insert(data_path='location', frame=frame)
    rig.animation_data.action.name = 'Idle'
    bpy.context.scene.frame_end = 25
if 'FINISHED' not in bpy.ops.export_scene.gltf(filepath=output, export_format='GLB',
                                              use_visible=True, export_skins=True, export_morph=True):
    raise RuntimeError('mpfb.export')
