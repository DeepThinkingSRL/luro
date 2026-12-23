# Humanoids

Mara, Elias and Hollow are original stylized characters built from cross-sections and weighted
geometry. No downloaded meshes, likenesses or network services are needed. Game, editor and
movie playback share the GLBs in crates/luro-render/assets. No Blender install is needed at runtime.

## Regenerate

From the repository root with Blender 5.3 and Python 3:

    blender --background --factory-startup --python-exit-code 1 --python tools/humanoids/generate.py
    python tools/humanoids/verify.py target/humanoids

Outputs are GLBs and editable Blender files in target/humanoids. Back up any edits before
regenerating. Review the results before copying the three GLBs to crates/luro-render/assets.
Keep the manifests in assets/recipes synchronized. Rebuild the binaries after replacing GLBs.

## Contract

Metres, +Y up and +Z forward in glTF; feet 0.85 m below the entity origin. The shared 53-joint
skin includes forearms, 30 finger joints and facial bones. The five clips are Idle, Walk, Run,
Act and Fear. These are in-place actions; animate world movement on the actor track or use the
player controller. There are no dedicated combat clips. Blink, Smile and JawOpen are editable
morphs in Blender and glTF, not a claim of real-time morph playback in LuRo.

Run the render library tests and open examples/world3d/cinema before shipping changes.
