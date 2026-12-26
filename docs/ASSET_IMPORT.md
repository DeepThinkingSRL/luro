# Import assets into Cinema

Use Python 3.10+ from the repository root. The destination must already contain luro.toml.
Use trusted local sources only: authoring tools run with your account permissions.
No provider runs during playback. Check licenses for every model, texture and add-on.

    python tools/luro_import.py bob stone.pipe my_project stone
    python tools/luro_import.py mpfb actor.mhm my_project actor
    python tools/luro_import.py mpfb dressed.blend my_project dressed

- Bob 1.3.1: put bob on PATH or set LURO_BOB to its executable. A Pipe model becomes
  a single-piece environment_set. Procedural strands and render effects do not travel in GLB.
- MakeHuman: enable MPFB 2.0.18 in Blender 5.3 and set LURO_BLENDER if not on PATH.
  MHM import requests the game_engine rig in a temporary preset and keys a static Idle pose.
  Use the default MPFB preset settings and install required clothing and other data packs first.
  Review scale, materials, hair, pose and facial mappings manually. No automatic lip sync,
  performance capture or conversion of third-party bone names is provided.
- For a dedicated Blender character scene, only visible objects are exported. Supply a rig
  with 1–64 joints, parents first, and skeletal animation. No re-rigging of blend files.
- Both commands accept a self-contained .glb instead of a source file, without the authoring tool.
  Use a fresh lowercase ASCII id (letters, digits, underscores; start with a letter; max 48).

The CLI writes assets/models/ID.glb and assets/library/ID.json without replacing existing files.
Use luro_library_3d with op assets_validate and project_dir pointing to the project. Check
valid and individual errors before assets_apply with preview=true. Import checks are not a
substitute for loading the asset or inspecting it in a shot. To undo an unused import, remove
only that pair of files. Keep source files outside the published project.
