# Luro studio for AI agents

Start in the repository root. For MCP clients, use that folder as the server's working directory.
Read this guide at `luro://studio/guide` and the editable six-second JSON at
`luro://studio/shot`. Use `tools/list` for the installed schemas. If a tool or format is missing,
rebuild **the binary the client launches** and restart the client.

## Fast path with shell access

Build once after a fresh checkout or engine changes. Use Python 3.10+ and a working wgpu adapter.
The runner uses the Python standard library and calls the debug MCP binary over stdio.
MP4 needs FFmpeg with libx264 and AAC. Install ffprobe for output checks. The starter needs
no Blender, voice models, LFS videos, API key or connected editor.

```sh
cargo build --locked -p luro-mcp
python tools/luro_studio.py --out target/studio/take01 --wav
```

Inspect the five horizontal and five vertical PNGs, listen to `mix.wav` and read `report.json`.
This creates a new project using a copy of the sanctuary duel, with two characters, a camera
cut, movement, a charge, a nova and stereo ambience. Choose a **fresh** output folder for
each run or omit `--out` for a unique folder. Keep work you want to retain outside `target/`.
On Windows with the local voice environment installed you can substitute
`.luro/voices/env/Scripts/python.exe` for `python`.

Choose the source of truth for the next pass.

- **JSON direction.** Edit the generated `shot.json`, then build another take. The runner
  reconstructs the scene from the sanctuary template. Manual scene edits stay in the previous take.
- **Editor.** Open the generated scene, adjust it in **Animador → Cine y video**, then save.
  Pass `--scene` to render exactly the saved timeline. This reads the scene without replacing it.
  `--scene` and `--recipe` are mutually exclusive.

```sh
python tools/luro_studio.py --recipe target/studio/take01/shot.json --out target/studio/take02
cargo run --locked -p luro-editor -- target/studio/take02/scenes/main.lscene --studio
python tools/luro_studio.py --scene target/studio/take02/scenes/main.lscene --export --format both --resolution 1080 --fps 24 --out target/studio/final
```

For a quick test of both encoders use `python tools/luro_studio.py --export`. The default
recipe produces 144 frames per file at 24 fps. With `both`, `film.mp4` is horizontal and
`film-vertical.mp4` is portrait. The tool prints the report as JSON on stdout. Check the
`videos` entries, including `ffprobe`. No social platform receives a file.

## Direct MCP workflow

1. **Reuse.** Search `luro_library_3d` with `{"query":"personajes"}`. For a saved film, call
   `luro_direct_3d` and `luro_score_3d` separately with just `scene_path` to inspect the timeline
   and cast. Keep original examples intact. A copy in the same project's `scenes/` can resolve
   sibling `assets/`. Moving a project also requires its assets and `luro.toml`.
2. **Direct.** The [shot recipe](shot.json) is a container, not a single MCP request.
   Its `direction` object targets the existing actors `HeroPlayer` and `Yoru` in
   `examples/world3d/sanctuary/scenes/duel.lscene`. Merge the fields of `direction` with
   `scene_path`, `preview:true`, `times`, `format` and `framing` for `luro_direct_3d`.
   Using the original path is safe for preview. Save **only on a working copy** by
   sending the complete direction with its new path and `preview:false`. Supplying cameras
   replaces camera, actor, effect and cut tracks. Keep existing speakers until their lines
   have been reassigned or removed.
   Set `camera_rail: true` in the direction to glide through intermediate camera keys.
   Position, target and vertical FOV use bounded cubic interpolation within each shot.
   Use at least three keys per shot. Reversals ease to rest; cuts isolate tangents.
   Omit this flag for classic easing at every key. Send it again when replacing a rail.
   A rail does not detect obstructions: check eyelines, subject clearance and the horizon.
3. **Time.** Use seconds, world meters, Y up and yaw in degrees. Give every actor a unique existing
   entity name and strictly increasing keys. Use 2–1024 camera keys, FOV 10–135°, each cut at
   a camera key, final key at the desired length (0.1–600 s). Keep effects and audio inside the take.
   Check clip names with `luro_preview_animation_3d`.
4. **Score.** Call `luro_score_3d` with the working path and the full `score` object.
   Add `preview:true` and a fresh `wav_path` to audition. Save with preview off. Keep
   `cast` consistent across shots. `Narrator` is special, every other speaker must match
   an actor. Require `ready:true`, inspect `takes[].seconds` for overlap and end time, then
   preview the saved scene again for lip sync. Baked voices work offline. For new lines
   run `python tools/setup_voices.py` once with Python 3.12 and network access.
5. **Frame.** Pass the same `format` and `framing` to preview and export. Check both sides of cuts,
   moving faces, weapons, effects and text margins. With `both`, all horizontal PNGs precede the
   vertical group. Use 1–6 times per call. Vertical `auto` estimates actor coverage per shot,
   `fit` keeps the full 16:9 width, and `native` uses the original vertical FOV.
6. **Export.** Merge `export` from the recipe with `scene_path` and a new `output_path` for
   `luro_export_video`. Use `horizontal`, `vertical` or `both` with resolution 720 or 1080.
   Alternatively supply even width and height alone. Check the returned paths and frame
   counts. Deliver the editable source, settings and videos. Report any missing checks.

### Ready-to-run tool arguments

Review the baked Spanish film with `luro_direct_3d`.

```json
{"scene_path":"examples/world3d/sanctuary/scenes/guardian.lscene","preview":true,"times":[1.25,5.5],"format":"both","framing":"auto"}
```

Export the saved version with `luro_export_video` to two unused paths.

```json
{"scene_path":"examples/world3d/sanctuary/scenes/guardian.lscene","output_path":"guardian-review.mp4","format":"both","resolution":1080,"fps":24,"framing":"auto"}
```

## Reuse larger projects

- **Dialogues and dubbing.** Start with `examples/world3d/sanctuary/guardian-shots.json` and
  `guardian-score.json`. They already contain tool arguments. Replace both `scene_path`
  values before saving. See [audio and voice setup](../../../docs/ESTUDIO_AUDIO.md).
- **Five-minute film.** Under `examples/world3d/sanctuary/La-tercera-luz/`, folders `01`–`05`
  pair `direccion.json` with `sonido.json`. Each targets a 60-second scene with its own clock.
  [montaje.py](../../../examples/world3d/sanctuary/La-tercera-luz/README.md) uses NumPy and
  FFmpeg to add titles, music, chapters and timed subtitles. Use `--vertical` for portrait.
  Run it on a separate copy for a new film. Update its input and output paths, chapter lengths
  and music cues before rendering. Raw MCP exports do not include this post-production.
- **Playable game.** Follow the [MCP guide](../../../docs/MCP_GUIDE.md). Preview with
  `luro_preview_3d`, reuse the seed with `luro_create_game_3d` in a fresh project, inspect
  `luro_review_3d` and `luro_render_screenshot`, exercise controls with `luro_playtest_3d`,
  then run `luro_run_qa_and_smoke` before `luro_export_game`.


## Reusable camera moves

In a direction request or a studio recipe, replace cameras with one camera_move object.
Do not provide cuts or disable camera_rail. Use native framing and match the export fps.
The move is baked into normal camera keys (up to 1024 including the endpoint).
Rebake after changing a tracked actor. The runtime needs no new controller.

Orbit a fixed center, Y up, from +Z toward +X with smooth acceleration and braking:

    {"kind":"orbit","duration":6,"fps":24,"fov_degrees":38,"center":[0,1.02,3.65],"radius":4.2,"height":0.55,"start_degrees":-38,"sweep_degrees":76}

Follow an actor in the supplied actors list. Offsets are world-space meters relative to the
actor origin, not the animated head. Ease the actor keys if the character should slow to a stop.
This tracks the authored path without obstacle avoidance or artificial lag.

    {"kind":"follow","duration":6,"fps":24,"fov_degrees":38,"actor":"HeroPlayer","offset":[1.25,0.55,3.6],"look_offset":[0.38,0.16,0]}


## Dolly zoom and crane

Use one of these objects as camera_move. Keep native framing; auto crop can override the lens.
The dolly moves along the initial sightline and changes the vertical FOV to preserve the size
of the plane through the target, not the apparent size of every point on a 3D mesh.
The request fails if the lens would leave the 10 to 135 degree range.

    {"kind":"dolly_zoom","duration":6,"fps":24,"fov_degrees":21.5,"start":[0,1.02,10.45],"target":[0,1.02,3.65],"end_distance":2.55}

The crane rises or falls on a fixed arm, pans along the shortest yaw arc, and aims at a fixed
target. Positive pitch lifts the camera. Pitch must stay within +/-89 degrees. Check overhead
clearance and occlusion in preview; the move does not perform collision avoidance.

    {"kind":"crane","duration":6,"fps":24,"fov_degrees":36,"pivot":[0,0.95,3.65],"target":[0,1.02,3.65],"arm":5.25,"yaw_start":-22,"yaw_end":17,"pitch_start":2,"pitch_end":48}


## Focus pulls and handheld

Add a lens object to a complete direction (manual cameras or camera_move). The MCP preview
and export share it with editor and game cutscene playback. Free gameplay does not use it.
Omitting the lens preserves the normal
scene postprocess. Send it again when replacing the timeline.

    "lens": {"handheld":0.7,"strength":1.25,"range":1.15,"focus":[{"time":0,"distance":3},{"time":1.55,"distance":3},{"time":3.65,"distance":5.5},{"time":6,"distance":5.5}]}

Focus is measured along the camera forward axis in meters (1 to 500). The GPU uses depth-buffer
blur, not ray-traced optics. Strength ranges from 0 to 1.5; range sets the falloff in meters
(1 to 500). While a focus track is active, chromatic aberration is disabled to keep color channels
aligned. Keys must increase in time and fit the shot. Equal depths hold focus. Transitions use
smooth reciprocal distances. Place a key at each cut; a segment spanning a cut holds until its
next key. An empty focus list preserves the scene DOF. Handheld is independent (0 to 1); use
0.3 for restrained drift or 0.8 for a visible shoulder camera. It is a reproducible function of
scene time, applied once per frame. Check clearance after camera framing.


## Two-person dialogue coverage

Any MCP client can pass `dialogue` to `luro_direct_3d` with two stationary `actors`.
Example: `"dialogue":{"duration":6,"lines":[{"time":2,"speaker":"B"},{"time":4,"speaker":"A"}]}`.
Use existing actor targets A and B at least 0.5 m apart. Do not send manual camera controls.
Use `preview:true` first. Narrator is reserved and does not trigger a cut. This bakes normal
camera and lens keys, not audio. For audio use the score tools separately.

For two actors with fixed positions, set dialogue_duration in direction instead of cameras,
camera_move, lens or cuts. The Python runner reads speaker and time from score.lines, ignores
the narrator, and writes standard MCP camera keys. It starts wide, then chooses reverse shots
on the same side of the action axis. Shots last at least two seconds before a cut, with a
minimum 1.2 seconds left for the final reaction. Repeated lines from the same person do not
force a cut. Frame with native landscape, check shoulder occlusion in the storyboard and adjust
the blocking before export. Actor origins should be at torso height. This version does not
infer emotion from speech, handle roaming actors or inspect obstacles.


## Reuse one humanoid in a game and a film

1. Send {"op":"search","query":"humanoid"} to luro_library_3d. The built-in IDs are mara, elias
   and hollow. For horror try query horror. Request op recipe with an ID to read the clip
   manifest. A bundled_humanoid manifest is not a parts recipe for luro_model_3d.
2. Set character to the ID in luro_preview_3d or luro_create_game_3d with gameplay adventure.
   For an existing Player call luro_set_character_3d with mesh_uri builtin://mara and preview
   true, then save. Use luro_place_model_3d to add a separate scene actor instead.
3. Inspect clips via luro_preview_animation_3d. Use the exact same entity name in actors on
   luro_direct_3d. The common clips are Idle, Walk, Run, Act and Fear. Use time and position keys
   to move in-place animations. Preview with times before saving and use autoplay for game entry.
4. For ready-to-run scenes see examples/world3d/cinema. These files use no external service.
