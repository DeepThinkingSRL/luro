# Luro studio for AI agents

Start in the repository root. For MCP clients, use that folder as the server's working directory.
Read this guide at `luro://studio/guide` and the editable six-second JSON at
`luro://studio/shot`. Use `tools/list` for the installed schemas. If a tool or format is missing,
rebuild **the binary the client launches** and restart the client.

## Grounded locomotion (Cinema 47a)

Opt-in for `luro_direct_3d`, sent with the complete `cameras`, `actors`, `acting` and `presence`
of a take. It extends the terrain adaptation and `footing_auto`; nothing else changes and the
saved scene keeps ordinary data (a terrain actor with `grounded`, plus detected plants).

```json
"terrain": {"actors": [{"target": "Mara", "grounded": {"clips": ["Walk", "Idle"]}}]},
"footing_auto": [{"target": "Mara", "ground": 0, "speed": 10}],
"gait_audit": true
```

- While the actor's clip is listed (optionally inside `windows`), the pelvis moves vertically
  every frame so the lower sole, measured from the foot's skinned sole vertices in the final
  crossfaded, layered and presence pose, rests on the support: the footing `ground`, or a
  terrain surface top when `surfaces` are listed. It is a pure function of timeline time, so
  playback, seek, storyboards, exports and the audits agree. Selection edges inside the take
  ease over `ramp` (0.3 s); other clips (a jump) keep their authored height.
- `footing_auto` reads the same grounded heights. `speed: 10` detects contacts by height only.
  Every near-ground sample is fully held and each hold eases toward the animated foot around
  the swing apex, so the stride catch-up of a clip that travels slower than its route happens
  in the air. A hold the body walks more than 0.9 leg lengths away from (an idle stance merged
  with the first step) is split and reported in `meta.footing_detection[].warnings`; the
  released foot lifts on a short arc while the other foot is planted.
- Plants hold only X and Z for grounded actors; the swing clearance still lifts any sole out
  of the support. Route, yaw and the actor root are never edited.
- Measured on the reported take (bundled Mara, authored height 0.94 m, Walk and Idle with a
  0.35 s crossfade and presence): before, both feet were off the ground on all 228 frames
  (peak 0.17 m by `gait_audit`); lowering the keys to 0.85 m instead gives 12 sinking and 13
  airborne findings and about 0.24 m drift per straight step. Grounded: no sinking, airborne
  or hovering findings, the lower sole stays within 0 to 4 cm of the ground on every frame,
  held ankles move under 1 cm, and straight steps drift about 5 cm (heel-to-toe roll and the
  ease into each hold).

### Phase-aware walking (`stride`, opt-in)

Height-based contacts cannot tell stance from swing once the pelvis rests the lower sole on
the ground: on the reported take both feet were held for about 0.9 s of every 1 s cycle, both
feet stayed held from Idle until 2.96 s although the route moves at 2.35 s, the legs crossed
by 0.32 m in the 4.04 to 4.29 s turn and the knees nearly touched the ground. Add `stride` to
the grounded terrain actor (all fields optional, defaults shown):

```json
"terrain": {"actors": [{"target": "Mara",
  "grounded": {"clips": ["Walk", "Idle"]},
  "stride": {"step": 0.45, "stance": 0.56, "lift": 0.06, "min_speed": 0.06,
             "max_drop": 0.06, "reach": 0.6}}]},
"footing_auto": [{"target": "Mara", "ground": 0, "speed": 10}],
"gait_audit": true
```

- Steps are timed from the route only (`luro_core::stride`): a foot is released when the root
  starts moving (turning in place counts at the feet), the first step is a half step, each
  foot stands for `stance` of its cycle with at least 40 ms of double support between swings,
  and after the root stops a closing step sets the feet side by side. Pauses under 0.2 s are
  bridged and moves under 3 cm take no step.
- Holds sit under the hip at the middle of their stance with the lateral spacing (`width`,
  default the rig's hip joint spacing) in the hip frame of that time and of the landing time;
  swings ease with a C1 trapezoid (peak at most 4 m/s, longer swings when needed), rise in the
  first 20 % and bow around the standing foot. Feet are kept at least 75 % of the width apart
  in the body's current hip frame and at most `reach` leg lengths from the hip horizontally.
- The pelvis height comes from the rig's standing hip height above the support (legs at 0.96
  extension), lowered for reach by a tapered maximum over +/-0.25 s, linear up to half of
  `max_drop` and then saturating; knees point forward and slightly outward; held soles stay
  level on the planned heading.
- `footing_auto` stores the planned holds as ordinary plants and reports the step count in
  `meta.footing_detection[].warnings`. `stride` without `grounded`, unknown fields or values
  outside the ranges are refused. Without `stride` nothing changes.
- Measured on the same take with `stride: {}` (24 fps, `gait_audit` defaults): no findings at
  all (no crossing, inter-leg penetration, sinking, hovering, airborne or stance drift); the
  first foot leaves at 2.35 s; holds while walking last 0.42 to 0.46 s at about 2.6 steps per
  second; ankles stay at least 0.14 m and knees 0.22 m apart in the hip frame; the pelvis
  drops at most 5.1 cm below standing and moves at most 1.9 cm per frame; leg joints
  accelerate at most 0.113 m per frame squared; feet stay within 0.48 leg lengths of the hip.
- Limitations: the pelvis ignores the clip's own vertical hip motion; held feet stay flat (no
  heel strike or toe-off roll); the clip's leg phase is not matched to the plan, so the knees
  are posed by IK; the trailing leg nears full extension at the end of a turn stance; only flat
  ground and box supports were exercised; garments are not deformed (Cinema 47b).

Limitations: the 90-degree turn while walking still reports 0.14 to 0.17 m stance drift and a
brief leg crossing (the clip does not turn its feet); the walk start from Idle keeps about
0.1 to 0.2 m of slide; feet keep their animated orientation; plants need `footing_auto` (or
manual `footing`) and a rig with connected thigh, shin and foot bones and a mesh bound to each
foot. Garment deformation is not part of this step. Without `grounded` poses and files are
unchanged.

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

## Lower-body gait audit (Cinema 46, opt-in, read-only)

`gait_audit` on `luro_direct_3d` (true or options) adds `meta.gait_audit`; it never edits the
track, never writes the scene and fixes nothing. It samples the **final drawn poses** (clip,
crossfade, motion layers, footing, IK, presence, as rendered) and CPU-skins the actual mesh into
world space every sample. Send it with `scene_path` alone to review a saved scene, with a
direction and `"preview": true` to check a take before saving, or list `"gait"` in preflight
`checks` (it is never a default check).

| code | measured on | meaning |
|---|---|---|
| `garment_leg_crossing` | skinned leg vertices vs skinned garment triangles | a leg vertex lies outside **every** garment layer that covers it (so a leg between two overlapping coat shells is not reported) by more than `min_depth`, and its body path (hip joint, down the thigh or shin bone, out to the vertex) passes through that layer, per side |
| `leg_crossing` | knee and ankle joints | one leg passes the other across the posed hip axis by more than `crossing_margin` |
| `inter_leg_penetration` | thigh and shin capsules with core radii measured from the skin | the legs overlap (an estimate, `estimate: true`) |
| `foot_sinking` | evaluated sole vertices | the sole is below the ground by more than `sink_tolerance` |
| `stance_drift` | sole vertices in contact | the most stationary contacting sole point slides more than `drift_tolerance` (heel-to-toe roll is not drift) |
| `foot_hovering` | sole vertices | a stationary foot stays above `contact_band` while the other foot is down (a ground gap) |
| `both_feet_off_ground` | sole vertices and hip height | `class: airborne` (info) when the hips rise, `class: hover` (warning) when the body floats |

A single moving foot above the ground is a normal swing: it is only counted in
`coverage.actors_audited[].swing_samples`. Each finding has `start`, `end`, `seconds`,
`peak_time`, `peak_m`, `peak_point`, `side`, `phase` (`idle`, `locomotion` or `turning`, from the
root path), `phases`, `evidence`, `estimate` and `kind: physical` (nothing is measured in screen
space, so legs that only overlap in a side view are not reported). `summary` counts findings by
code and severity.

**Selecting garment and legs.** `garment` and `legs` take glTF material indices or exact names.
Read `meta.materials.actors` (Cinema 44) to list them. Garment triangles weighted to arm bones
(sleeves) and outside the band `above_hip` / `below_hip` around the hip joint are ignored; by
default the band ends 2 cm below the garment's lowest vertex (its hem). Without `legs` the
vertices weighted to the thigh, shin and foot bones are used. Leg vertices within
`seam_tolerance` of a garment vertex at rest are seams. Crossings already present in the bind
pose are reported in `actors_audited[].rest` and excluded from the animated check, so rest
problems and walk problems stay apart.

Review a saved walk of an imported GLB whose coat is material 4 (two shells plus sleeves) and
trousers material 6:

```json
{"tool":"luro_direct_3d","arguments":{"scene_path":"scenes/walk.lscene",
  "gait_audit":{"actors":["Walker"],"garment":[4],"legs":[6],"step":0.041667}}}
```

Check only one window (for example a turn) with a preview, tighter depth and an explicit
ground:

```json
{"tool":"luro_direct_3d","arguments":{"scene_path":"scenes/walk.lscene","preview":true,
  "gait_audit":{"actors":["Walker"],"garment":["Coat"],"legs":["Trousers"],"start":3.8,"end":4.6,
    "below_hip":0.45,"min_depth":0.008,"ground":0}}}
```

As a preflight check before export:

```json
{"tool":"luro_export_video","arguments":{"scene_path":"scenes/walk.lscene","output_path":"renders/walk.mp4",
  "preflight_only":true,"preflight":{"checks":["gait"],"gait":{"garment":[4],"legs":[6]}}}}
```

A finding looks like:

```json
{"code":"garment_leg_crossing","severity":"error","actor":"Walker","side":"left","start":4.125,"end":4.333,
 "seconds":0.25,"peak_time":4.25,"peak_m":0.041,"peak_point":[0.12,0.71,2.43],"phase":"turning",
 "phases":["turning"],"samples":6,"vertices":38,"class":null,"kind":"physical",
 "evidence":"skinned_leg_vertices_vs_skinned_garment_triangles","estimate":false,
 "detail":"Up to 38 left leg vertices lie outside every covering garment layer, 0.041 m at the peak"}
```

**Garment evidence.** `coverage.actors_audited[].garment_check` explains how the garment check
ran. Leg vertices are binned on a grid and every garment triangle queries its search prism
(the triangle grown by `search_depth` along its normal); a stretched triangle spanning more
cells scans the occupied cells instead (`large_triangle_scans`), so no triangle is dropped.
`samples_untested`, `first_untested_time` and `untested_reasons` (`max_pair_tests`,
`max_cell_visits`) name samples that did not finish: they report **no** crossing, never a
verdict that may have missed an outer layer. `rest_complete` is false when the bind-pose check
was cut (rest crossings are then neither verified nor excluded). `projection_only` counts leg
vertices that project onto a face from outside it while their body path never passes through
it (a distant or unrelated panel): counted, never reported. `surface` is independent evidence:
proper (non-coplanar, strictly piercing) triangle-triangle intersections between the posed leg
and garment surfaces, with `rest_pairs` and `rest_point` for the bind pose, and for animated
samples only pairs not already intersecting at rest: `samples_with_new_pairs`, `peak_new_pairs`,
`peak_time`, `peak_point` and up to 32 `intervals` with start, end, peak and left/right counts.
Seams, shared vertices and coplanar contacts are not counted. A crossing finding without
surface pairs nearby deserves a closer look; surface pairs without findings usually mean
poke-through deeper than `search_depth`.

Review a 24 fps walk with coat material 4 over trousers material 6, with both budgets explicit:

```json
{"tool":"luro_direct_3d","arguments":{"scene_path":"scenes/walk.lscene",
  "gait_audit":{"actors":["Walker"],"garment":[4],"legs":[6],"step":0.041667,
    "max_pair_tests":20000000,"max_surface_tests":20000000}}}
```

Part of the resulting `garment_check`:

```json
{"broadphase":"leg_vertex_grid_with_triangle_search_prisms","cell_m":0.06,"samples_tested":228,
 "samples_untested":0,"first_untested_time":null,"untested_reasons":[],"large_triangle_scans":2,
 "rest_complete":true,"projection_only":{"rest_vertices":0,"samples":0,"peak_vertices":0,"peak_time":null},
 "surface":{"evidence":"proper_triangle_triangle_intersection","rest_complete":true,"rest_pairs":0,
  "samples_with_new_pairs":5,"peak_new_pairs":7,"peak_time":4.25,"peak_point":[0.12,0.7,2.43],
  "intervals":[{"start":4.125,"end":4.292,"peak_time":4.25,"peak_new_pairs":7,"peak_point":[0.12,0.7,2.43],"sides":[7,0]}]}}
```

**Budgets.** At most 8 actors, 1800 samples per actor and 7200 poses per request (a finer step is
coarsened), `max_leg_vertices` and `max_garment_triangles` (even subsampling; the latter also
caps leg surface triangles), `max_pair_tests` and `max_surface_tests` per request (the bind pose
has its own allowance of each), 20 million grid cell visits per sample and check, 96 listed
findings. Anything capped or skipped is listed in `coverage.partial`, and `coverage.complete` is
then false; missing materials, rigs without primitive ranges and feet without bound mesh are in
`coverage.warnings`.

**Limitations.** Samples are discrete, so contacts shorter than `step` can be missed. A leg
vertex is judged only where a garment triangle covers it within `search_depth`, so poke-through
deeper than that is reported at its covered part, and on very thin bodies the opposite panel
within `search_depth` can hide a crossing. Garment normals are oriented from the nearest hip or
leg bone axis at rest. The body path assumes the hip joint lies inside the garment; a garment
that does not enclose the hips (for example a separate knee-high hem panel) still works when
the path enters through its opening. Surface evidence compares only the selected leg and
garment triangles inside the hip band. Inter-leg depth uses measured capsules, not triangle intersection. Feet
use a flat ground (terrain supports are not read). Morphs, attachments, props, other actors and
cloth are not tested. No automatic fix is offered yet. `meta.gait_audit.limitations` repeats
this.

## Cinematic material profiles (Cinema 44, opt-in)

The `materials` input of `luro_direct_3d` stores `SceneDocument.cinema_materials`: real WGPU
shading profiles, not metadata. It is scene level like `stage` and `atmosphere`: it survives
later direction edits, can be sent alone, and `"materials": null` removes it. It applies while
the cinematic cursor is set (cutscenes, editor preview, storyboards, video export) or always with
`scope: "always"`. Without it every entity is drawn exactly as before.

Each assignment has `entity`, `profile` (`skin`, `hair`, `cloth`, `metal`, `glass`) and either:

- no selector: the whole entity (meant for static props such as a brass lamp or a window pane), or
- `material` (exact glTF material name) or `material_index` (glTF index): only the primitives of
  that material of a **skinned GLB actor** (bundled characters, or project GLBs with an actor
  track). The rest of the actor keeps its original draw, vertex colors and textures.

Optional values: `tint` (0 to 2 per channel, multiplies the existing color; omit to keep colors),
`roughness` (0.05 to 1), `strength` (0 to 1; skin wrap, hair and cloth sheen, metalness) and, for
glass only, `opacity` (0.02 to 0.98, default 0.15).

**Picking selectors.** Send one whole-entity or selector assignment and read `meta.materials.actors`:
for every profiled skinned actor it lists each glTF material (`index`, `name`, `base_color`,
`triangles`, assigned `profile`). The bundled humanoids name their materials `<character><n>`;
on `builtin://mara`, `mara0` is the skin and `mara2` the hair and brows.

**What each profile draws.**

| profile | shading (approximation) |
|---|---|
| `skin` | wrapped diffuse with a warm band at the light terminator, broad and weak highlights (roughness at least 0.45, half intensity), reduced environment reflection; no subsurface diffusion |
| `hair` | Kajiya-Kay style primary and albedo-colored secondary strand lobes; strands are assumed to run down the surface (world up projected on it), since imported meshes carry no strand tangents |
| `cloth` | softly wrapped diffuse plus a Charlie-style grazing fiber sheen, no sharp highlight |
| `metal` | metallic GGX whose specular is colored by the (tinted) base color |
| `glass` | two draws after all opaque surfaces: the image behind is multiplied by tint x (1 - opacity) x (1 - Fresnel), then the Fresnel reflection and light highlights are added; depth tested without depth writes, so objects behind stay visible and objects in front hide it |

**Example** (`crates/luro-mcp/studio/cinema-materials.json`, run verbatim by the MCP tests):

```json
{"tool":"luro_direct_3d","arguments":{"scene_path":"scenes/camp.lscene","title":"Materials","preview":true,"times":[0,2],
  "cameras":[{"time":0,"camera_pos":[0.3,1.4,3.6],"camera_target":[0,1.2,0],"fov_degrees":35},
             {"time":4,"camera_pos":[0.3,1.4,3.6],"camera_target":[0,1.2,0],"fov_degrees":35}],
  "actors":[{"target":"Mara","keys":[{"time":0,"position":[0,0.85,0],"yaw":0,"clip":"Idle"}]}],
  "materials":{"assignments":[
    {"entity":"Mara","material":"mara0","profile":"skin"},
    {"entity":"Mara","material":"mara2","profile":"hair","strength":0.8},
    {"entity":"Mara","material_index":4,"profile":"cloth"},
    {"entity":"DeskLamp","profile":"metal","tint":[1.0,0.85,0.6],"roughness":0.25},
    {"entity":"Pane","profile":"glass","tint":[0.85,1.0,0.9],"opacity":0.06}]}}}
```

Spawn `Backdrop`, `DeskLamp`, `Pane` (cubes) and `Mara` first, as in the recipe; send the same
arguments with `"preview": false` to save, then export with `luro_export_video`.

**Refused (nothing is changed, previews included):** unknown entities or fields, an unknown
profile, an empty list, more than 64 assignments, `material` together with `material_index`, a
name or index no primitive of that actor uses (the error lists the available `index:name`
pairs), a name shared by several materials (use the index), selectors on anything that is not a
skinned GLB actor (cubes, static GLB props), two profiles for the same selector, a whole-entity
profile mixed with selectors on one entity, `opacity` outside glass, `strength` on glass, values
out of range, water or terrain surfaces, and 2D scenes. Warnings (not refusals): a whole-entity
profile on a multi-material actor (it shades every material), glass that casts the actor's full
shadow or is not mirrored, and a project GLB actor without an actor track (drawn static, so its
selectors do not apply).

**Limitations.** No refraction offset, blur, caustics or thickness absorption; glass is sorted
per entity by origin, not per triangle; glass is not drawn in the stage mirror reflection and
whole-entity glass casts no shadow; fog and depth of field use the depth behind glass; static
GLB props accept whole-entity profiles only; primitives with the glTF default material cannot
be selected; profiles are static over the timeline; no editor panel yet (renames and deletions
in the editor keep assignments consistent). `meta.materials.limitations` repeats this list.

## Beats, camera moves and focus (Cinema 36 to 38, opt-in)

The `director` input of `luro_direct_3d` accepts `beats` instead of `cues`, and an optional
`focus` with either. Both compile **once** into ordinary camera keys, cuts, the camera rail and
lens focus keys, so game cutscenes, the editor, storyboards and exports play them with nothing
new at runtime. Without `beats` and `focus` the director is byte-for-byte unchanged. When
`choreography` is also sent, beats and focus are compiled after it, so compiled prop keys (a
handoff photo, for example) can be framed and focused.

**Beats (Cinema 36).** Each beat has `start`, `duration` (at least `min_shot`), `intent`, a
`primary`, optional `secondary`, `intensity` 0 to 1 and optional `text` (a subtitle). Beats are
in time order and never overlap. Beats turn on the intelligent director (default
`visibility` when omitted): static occlusion, camera clearance, screen axis between the first
beat's primary and secondary (or `axis`), headroom and the 16:9 or 9:16 safe area.

| intent | coverage | default camera |
|---|---|---|
| `establish` | wide master | steadicam, strength 0.35 |
| `dialogue` | over the shoulder of the secondary onto the primary (single without one) | follow |
| `tension` | tightening single | push-in 0.12 + 0.18 x intensity |
| `reveal` | hold on the secondary (or an insert, or wide) until `reveal_at`, then cut to the primary | push-in |
| `reaction` | single | locked |
| `action` | wide action framing | handheld 0.35 + 0.5 x intensity |

`insert: {prop, offset, duration}` opens the beat on a close shot of a small moving prop,
framed at its origin plus `offset` and following it. Consecutive parts with the same framing
continue without a cut (listed in `skipped`); a blocked part falls back to a wide shot.
Contradictions are refused: cues with beats, `reveal_at` outside a reveal or without `min_shot`
on both sides, inserts on the primary or secondary, an insert duration on a reveal, unknown
names, overlaps, and cameras, cuts, rail or lens next to `director`.

**Camera moves (Cinema 37).** `camera: {style, strength, lead, push, seed}` per beat: `locked`,
`follow`, `handheld` (band-limited shoulder drift of up to 1.6 cm and 0.35 degrees at strength
1, 0.23 to 1.53 Hz, seeded), `steadicam` (raised-cosine smoothing over 1.2 s that leads the
subject by `lead` seconds and never looks across a cut) or `push_in` (eased dolly covering
`push` of the camera-subject distance by the shot end). Moving styles are keyed at 24 Hz on the
rail; values are pure functions of time, so playback and seeking agree, and the rail never
interpolates across a cut. The lens `handheld` is 0 for beats so drift is never doubled.

**Focus (Cinema 38).** `focus: {cues, strength, range}`. Before the first cue, focus tracks
each shot's subject (eyes; inserts track the prop origin). A cue `{time, target: {name, point:
eyes|head|origin, offset}, rack, settle}` pulls focus from the previous target to the new one
over `rack` seconds (eased in optical power) plus an ease-out `settle`, then holds on the
moving target; omit `target` to return to the shot subject. A new cue may start only after the
previous pull settled. Depths are axial distances from the export camera
(`movie::frame_camera` for the composed aspect and the request framing), keyed every 1/12 s
plus around every cut, clamped to the lens range 1 to 500 m; targets behind the camera or
without a sample hold the last depth and are listed in `guarded`.

`meta.director.film` reports, per shot, the intent, reason, camera style, the largest camera
step between 1/60 s samples, in-frame and headroom fractions and screen positions; `focus` has
the key count, `samples` (axial depth and the lens depth at the storyboard `times`, or every
0.5 s), `clamped_near`, `guarded`; `partial` lists the limits below.

Runnable recipe: [`photo-reveal.json`](photo-reveal.json) reuses the `photo-handoff.json`
staging and `already_held` handoff, then directs it:

```json
{"director":{"duration":5.5,"min_shot":1,
  "beats":[
    {"start":0,"duration":1.6,"intent":"establish","primary":"Mara","secondary":"Elias","intensity":0.3,"camera":{"style":"steadicam","strength":0.4,"lead":0.3}},
    {"start":1.6,"duration":2.0,"intent":"tension","primary":"Elias","secondary":"Mara","insert":{"prop":"Photo.card"},"camera":{"style":"handheld","strength":0.25,"seed":3}},
    {"start":3.6,"duration":1.9,"intent":"reveal","primary":"Elias","secondary":"Mara","reveal_at":3.6,"intensity":0.4,"camera":{"style":"push_in","push":0.15},"text":"It's her."}],
  "focus":{"cues":[
    {"time":1.6,"target":{"name":"Photo.card","point":"origin"},"rack":0,"settle":0},
    {"time":4.2,"target":{"name":"Elias","point":"eyes"},"rack":0.8,"settle":0.2}]}}}
```

Limits: coverage reads actor roots, measured eye points and static built-in meshes (skinned
limbs, props and project GLBs do not occlude); inserts frame the prop origin, not its drawn
extent; camera keys have no roll, so handheld has no roll; depths under 1 m are clamped; keys
and focus are composed for one aspect (other formats are not composition-checked); a target
can be in focus while outside the frame, which the samples and screen positions show; the
key budget (1024 camera keys) lowers the key rate of moving styles only for takes over about
33 s.

## Continuity audit and editorial planner (Cinema 39 and 40, opt-in)

Runnable recipe: [`continuity-edit.json`](continuity-edit.json) (the `photo-handoff.json`
staging with `already_held`, `director.visibility.aspect` vertical, `format` vertical,
`framing` native), run end to end by `continuity_edit_recipe_runs_end_to_end`.

**Continuity (Cinema 39).** `continuity: true` or options on `luro_direct_3d` adds a read-only
`meta.continuity`; preflight runs the same audit only when `"continuity"` is listed in
`checks` (it is never a default check). For every cut it composes the export camera
(`movie::frame_camera`, every audited aspect) and the world state one frame (1/30 s) before
the cut and at it, and reports:

| code | when |
|---|---|
| `screen_order_flip` | two characters visible on both sides swap screen order |
| `line_crossed` | the camera jumps across the line between two characters (cameras within 0.15 m of it are neutral) |
| `eyeline_mismatch` | authored gaze keys aimed at named entities read in inconsistent screen directions (the same look flips, or two people looking at each other look the same way) |
| `actor_position_jump`, `actor_orientation_jump` | a root moves over 0.15 m or turns over 20 degrees beyond what the frame before predicts |
| `prop_position_jump` | a prop origin moves over 0.05 m beyond the prediction |
| `prop_holder_change` | the arms holding a prop (reach keys anchored to it with weight and grip or grasp 0.5 or more) differ; in-frame visibility per aspect is included |
| `focus_target_off_screen` | while a focus cue holds a target, it leaves the composed frame for at least two 1/24 s samples |

Sides with no character in frame (inserts, cutaways) are neutral for axis and eyeline checks,
so an insert between opposite sides is not a finding. Each finding has `code`, `severity`,
`time`, `start`, `end`, `subjects` (actors and props), `before` and `after` state, `evidence`,
`message` and `suggestion`. `cuts` lists what each side shows per aspect; `coverage` lists
`partial` reasons, `skipped` checks, characters, props and focus cues checked. Status is
`clean` only with complete coverage and no warning. Explicit windows keep intended changes as
`info` with the window attached:

```json
"continuity":{"expected":[{"kind":"handoff","start":2.4,"end":3.9,"targets":["Photo.card"]},
  {"kind":"time_jump","start":12,"end":12,"note":"later that night"},
  {"kind":"insert","start":5,"end":6},{"kind":"line_cross","start":8,"end":8}],
  "aspects":["vertical"],"actors":["Mara","Elias"],"props":["Photo.card"]}
```

Focus cues come from the director `focus` of the same request; a saved track keeps only lens
depths, so review a saved shot with the cues (director cue objects are accepted as is):

```json
{"scene_path":"scenes/camp.lscene","format":"vertical","framing":"native",
 "continuity":{"focus":[{"time":1.6,"target":{"name":"Photo.card","point":"origin"}},{"time":4.2,"target":{"name":"Elias","point":"eyes"}}]}}
```

On [`photo-reveal.json`](photo-reveal.json) composed for 9:16 it reports the photo leaving the
vertical frame from the 3.6 s reveal while the authored cue keeps focus on it until 4.2 s; the
lens keys are never changed.

**Editorial planner (Cinema 40).** `director.editorial` replaces `beats` and `cues` and plans
real cuts from supplied timing only; nothing is generated or analysed from audio:

```json
"director":{"duration":5.5,"min_shot":0.6,"visibility":{"aspect":"vertical"},
 "editorial":{"cast":["Mara","Elias"],"min_shot":0.6,"max_shot":3,
  "dialogue":[{"speaker":"Mara","start":0.2,"end":1.4,"text":"I found this in the attic."},{"speaker":"Elias","start":4.8,"end":5.4}],
  "actions":[{"time":3.0,"actor":"Mara","kind":"transfer","prop":"Photo.card","to":"Elias"}],
  "silences":[{"start":4.2,"end":4.8,"reveal":"Elias"}],
  "protected":[{"start":2.0,"end":2.3,"reason":"look"}],
  "tension":[{"time":0,"value":0.2},{"time":4.4,"value":0.9}]}}
```

Rules: no cut inside a line (`protect_lines`, default true), a silence or a protected range;
motivated cut points by priority (reveal at a reveal silence start, an insert around a
transfer and the cut back to the receiver, dialogue turns between lines, cuts on action,
reactions after lines, after a pause, phrase breaks); a candidate closer than `min_shot` to a
stronger cut, or inside a protected range, is listed in `rejected` with the reason. Between
motivated cuts, pacing cuts follow the preferred length `max_shot - (max_shot - min_shot) x
tension` at allowed points; shots at tension 0.65 or more on a speaker become tightening
singles. Every shot lasts at least `min_shot`; a shot that must exceed `max_shot` is kept and
explained in `exceeded`. Neighbouring shots with the same framing are varied so each planned cut
is a real cut. The plan becomes ordinary beats and then the normal film director output
(camera keys, cuts, rail, lens), so focus, visibility and choreography work as before.
`meta.director.editorial` has `cuts`, `shots` (start, end, intent, primary, secondary,
insert, motivation, tension, reason), `rejected`, `exceeded`, `compiled_cuts` and
`matches_plan`. Refused: non-finite or out-of-take times, `min_shot` above `max_shot` or below
the director's, overlapping lines, silences overlapping lines, tension outside 0 to 1 or not
increasing, speakers outside the cast, transfers without a prop or with a cast member as prop,
and `editorial` together with beats or cues. Preview never writes; a save reloads to the
planned cuts.

Limits: continuity samples one frame before and at each cut; visibility is the eye point or
prop origin inside the frame, not silhouettes or occlusion; eyeline uses authored gaze anchors
relative to named entities, not presence looks or drawn eyes; holders come from reach keys, not
drawn contact; findings are advice and never edit tracks or cues. The planner supports one or
two cast members and one speaker at a time, and its shot choices are the film director's
framings.

## Stage atmosphere (Cinema 43, opt-in)

The `atmosphere` input of `luro_direct_3d` stores an optional scene-level
`SceneDocument.cinema_atmosphere`: a depth-aware fog and up to eight bounded world-space
particle volumes. Like `stage` it can be sent alone, survives later direction edits and is
removed with `"atmosphere": null`; without it scenes render and serialize exactly as before.
It applies while the cinematic cursor is set (cutscenes, editor preview, storyboards, video
export) or always with `"scope":"always"`. Nothing is generated or downloaded at playback.

Runnable recipe: [`hotel-storm.json`](hotel-storm.json) builds a closed hotel room whose window
wall stands at z = 2.2 (back face z = 2.1) with an open window x 0.9 to 2.1, y 1.0 to 2.2, and
keeps the rain in a box **outside** it:

```json
{"scene_path":"scenes/camp.lscene","preview":true,"times":[0,3,6],
 "atmosphere":{"seed":43,
  "fog":{"density":0.035,"color":[0.32,0.36,0.44],"start":1.5,"base_height":0,"height_falloff":0.35,"max_opacity":0.6},
  "volumes":[
   {"name":"Rain","kind":"rain","min":[0,0,-0.6],"max":[3.2,3.6,1.9],"count":2500,"wind":[0.9,0,0.35],"size":0.006,"color":[0.75,0.82,0.95,0.55]},
   {"name":"Dust","kind":"dust","min":[-1.2,0.6,2.5],"max":[0.4,2.4,4.0],"count":220,"size":0.012,"color":[1.0,0.9,0.75,0.6]}]}}
```

**Fog.** `density` (above 0, at most 2) is the extinction per metre at `base_height`; density
thins by `exp(-height_falloff * (y - base_height))`; fog starts `start` metres from the camera
and never exceeds `max_opacity`. It is integrated per pixel along the view ray to the depth
buffer (16 midpoint steps, the same as `luro_core::atmosphere::DepthFog::opacity`), so near
faces stay clear while far walls and the sky fade.

**Volumes.** `kind` is `rain`, `dust` or `snow`; `min` and `max` are world corners (edges 0.05 to
200 m); `count` 1 to 6000 (12000 in total). Optional `wind` (m/s), `fall_speed` (terminal speed
under gravity, 0 to 30 m/s), `turbulence` (0 to 2 m), `size` (half width, 0.0005 to 0.2 m),
`streak` (exposure, 0 to 0.1 s) and `color` (rgb 0 to 4, alpha 0 to 1) default per kind (rain
9 m/s, 1/30 s, 4 mm; dust 0.12 m sway, 6 mm; snow 1 m/s, 0.25 m sway, 15 mm). Rain streaks run
along `wind - fall_speed * Y` and are `|velocity| * streak` long. Every particle is a pure
function of `seed`, the volume `name`, its index and timeline time and wraps inside its box;
streaks are shortened at the faces and fade near them, so nothing ever leaves the box.
Seeking, scrubbing, cuts and a single-frame export give the same particles as playback.

**Keeping interiors dry.** Put falling volumes only outside the walls and leave a gap behind
the wall (0.2 m in the recipe). Particles are drawn in the depth-tested particle pass, never as
a screen overlay, so walls hide them and an actor standing in front of the window hides the
rain on her face and body. Never put a camera key inside a volume.

`meta.atmosphere` (read-only) lists the resolved volumes (velocity, streak length, size,
color), the fog opacity on each actor's face (root + 0.75 m) per camera key, a
`sample_checksums` entry per camera key (identical across previews, saves, reviews and seeks;
use it to verify determinism), `limits`, `warnings` (a camera key inside a volume, an actor's
face inside a falling volume, particles next to a stage mirror) and `limitations`. Refused,
with nothing saved or rendered: unknown fields (for example `screen_space` or `clouds`), an
empty atmosphere, non-finite or out-of-range values, `min` not below `max`, duplicate names,
more than 8 volumes or 12000 particles, a negative seed and 2D scenes.

Proof tests: `luro-core` `atmosphere` (validation, seek stability, bounds, wind and gravity,
fog math), `luro-render` `atmosphere_render` (real WGPU pixels: rain only through the opening,
zero rain behind a sealed window, zero rain inside an actor in front of the window, exact
seeking, distance and height fog) including `hotel_storm_example_keeps_the_room_and_faces_dry`
on this recipe, and `luro-mcp` `atmosphere` (preview never saves, save and reload, review,
refusals change nothing).

Limits: particles are additive, unlit and do not write depth, cast no shadows and are not
fogged by their own distance; the stage mirror does not reflect them and fog is applied at the
mirror surface depth; antialiasing and bloom may tint a few pixels on the silhouette edge of
an actor in front of bright rain (her interior is always clean); rain has no splashes,
puddles, wet shading or drops on glass and does not collide inside its box; one global fog,
no volumetric light; the editor viewport particle toggle hides them; no editor panel yet (MCP
and scene files only); no audio is generated or read.

## Material profiles in the stage mirror (Cinema 44 caveat)

The stage mirror reflection is a second scene pass that draws every entity with its
**original** shading. Opaque material profiles (`skin`, `hair`, `cloth`, `metal`) therefore
appear unprofiled in the mirror, and glass is absent from it. `meta.materials` warns when a
scene has both a stage mirror and opaque profiles, and its limitations say so. Frame mirror
shots so the difference is not the subject, or exclude the profiled entity from the reflection
with the mirror `exclude` list.

## Film finish (Cinema 45, opt-in)

`finish` on `luro_direct_3d` stores a reusable, scene-level look in
`SceneDocument.cinema_finish`. It is applied once in the shared post-process pass of cutscene
playback, editor preview, storyboards and video export (`scope: always` also applies it in
game play). It survives later direction edits; `"finish": null` removes it. Without it,
scenes render and serialize exactly as before. Nothing runs a model or service at playback.

Profiles: `neutral` (no grade, keeps the scene vignette), `hotel_noir` (restrained: warm skin
and highlights, cool lifted shadows, saturation 0.88, vignette 0.25) and `archival_photo`
(faded print: warm raised blacks, softened whites, saturation 0.4, vignette 0.45).

Controls: `exposure_ev` (-3 to +3 stops; the scene exposure is multiplied by `2^ev`),
`grade_strength` (0 to 1), `temperature` (-1 to 1), `saturation` (0 to 2), `shadow_tint` and
`highlight_tint` (each -0.5 to 0.5), `fade` (0 to 0.25 extra warm lift of the blacks),
`vignette` (0 to 1.2) and `depth_of_field`, which is exactly one of:

- `{"follow_lens": true}`: keep the track lens focus keys (an authored `lens` or director
  `focus`, moving focus included) with their strength and range. Requires lens focus keys.
- `{"focus_m": 3, "strength": 1, "range": 1.2}`: a fixed focus for a track **without** lens
  focus keys. Refused when the lens has focus keys.

The complete recipe is [hotel-noir-finish.json](hotel-noir-finish.json): Mara in front of a
dark backdrop with a warm lamp behind her, an authored lens that racks focus from Mara
(2.6 m) to the lamp (4.2 m) between 0 and 3 s, the `hotel_noir` finish at -0.3 EV following
the lens, a preview, a save and an `archival_photo` preview of the saved film. Its key request:

```json
{"scene_path":"scenes/camp.lscene","title":"Hotel noir","preview":true,"times":[0,3],
 "cameras":[{"time":0,"camera_pos":[0.2,1.45,2.6],"camera_target":[0,1.35,0],"fov_degrees":35},
            {"time":4,"camera_pos":[0.2,1.45,2.6],"camera_target":[0,1.35,0],"fov_degrees":35}],
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[0,0.85,0],"yaw":0,"clip":"Idle"}]}],
 "lens":{"strength":1.2,"range":1.0,"focus":[{"time":0,"distance":2.6},{"time":3,"distance":4.2}]},
 "finish":{"profile":"hotel_noir","exposure_ev":-0.3,"grade_strength":0.85,"depth_of_field":{"follow_lens":true}}}
```

Other ready-to-use requests:

```json
{"scene_path":"scenes/camp.lscene","preview":true,"times":[1],"finish":{"profile":"archival_photo","exposure_ev":0.3,"fade":0.05,"depth_of_field":{"follow_lens":true}}}
{"scene_path":"scenes/still.lscene","finish":{"profile":"archival_photo","depth_of_field":{"focus_m":3,"strength":1,"range":1.2}}}
{"scene_path":"scenes/camp.lscene","finish":{"profile":"hotel_noir","temperature":0.25,"saturation":0.8,"vignette":0.15}}
{"scene_path":"scenes/camp.lscene","finish":null}
```

The first previews another look on a saved film without saving; the second saves a fixed
focus on a film without lens focus; the third keeps the noir profile with warmer, less
saturated color and a lighter vignette; the last removes the finish. With director `beats`
and `focus`, send `"depth_of_field":{"follow_lens":true}` in the same request: the finish is
validated after the director has baked its focus keys.

**Precedence (no silent overrides).** Lens optics are applied first and kept; the finish
multiplies exposure once, replaces the vignette only when its profile or request sets one and
fills depth of field only with a fixed focus on a track without lens focus. A finish that
grades is refused together with track `lighting` that also grades (a look other than
`neutral` or an explicit grade with `grade_strength` above 0), so the LUT is never applied
twice; lighting rigs, fog and shadow softness combine freely. A later direction edit that
removes lens focus while the finish uses `follow_lens` is refused until the finish changes.

`meta.finish` (read-only) reports `profile`, `scope`, `exposure_ev`, `exposure_scale`,
`grades`, `grade_strength`, the resolved `grade`, `vignette`, `depth_of_field` (`mode`
`none`, `lens` with key count, focus range and `moving`, or `fixed`), `warnings`,
`precedence` and `limitations`. Refused, with nothing saved or rendered: unknown fields,
unknown profiles, values out of range or non-finite, a `depth_of_field` with neither or both
of `focus_m` and `follow_lens`, `follow_lens` with `strength` or `range`, the conflicts above
and 2D scenes.

Proof tests: `luro-core` `finish` (looks, overrides, EV, precedence, validation, files),
`luro-render` `finish_render` (real WGPU pixels: neutral finish identical to legacy, +1 and
-1 EV, cool noir shadows, lifted archival blacks and faded color, fixed focus blurring the far
or the near cube, moving lens focus kept at both ends with exact seeking, finished pixels in
the raw movie pipe, scope off in game play and 2D) and `luro-mcp` `finish` (this recipe:
preview never saves, save, reload, review, archival preview, direction edits keep it,
refusals change nothing, removal).

Limitations: a post-process look only (no relighting or material change); static over the
timeline (moving focus comes from lens keys); 16^3 8-bit LUT, so slight banding is possible
on smooth gradients; the existing single-pass depth-aware blur (no bokeh shapes, approximate
foreground blur, glass takes the depth behind it); no grain, halation or gate weave; no
editor panel yet (MCP and scene files only).

## Lower garment fit (Cinema 47c, opt-in)

`garments` on `luro_direct_3d` stores `CinematicTrack.garments`: per actor, the lower band of
a long coat or skirt is rebuilt every frame from its rest shape carried by the posed pelvis
(the thigh rotations it inherited from skinning are dropped below `anchor`) and widened into
a smooth, taut envelope around both final skinned legs, after IK, footing and `stride`. All
shells are widened alike, so layers keep their order; the hem is lifted slightly to keep the
waist-to-hem length; borders with sleeve-weighted or upper parts of the same mesh are pinned.
It is a pure function of the drawn pose (exact seeking, no simulation), bounded per frame,
and the result is written as bind-space positions into the actor's own GPU vertex buffer, so
the main, shadow and mirror passes, storyboards, exports and `gait_audit` all use the same
geometry. Source GLBs and other actors sharing them are never modified. Absent: unchanged.

Fields: `target`, `garment` (1 to 32 glTF material indices or names), `legs` (trouser or leg
materials; only leg-weighted vertices are used; empty uses leg-weighted vertices of any other
material), `above_hip` (0 to 0.5, default 0.06), `below_hip` (0.05 to 1.5, default the hem),
`anchor` (0.02 to 0.6, default 0.14), `clearance` (0 to 0.1, default 0.025), `strength` (0
to 1, default 1), `max_flare` (0.02 to 0.4, default 0.2). It needs the complete camera track,
like every timeline layer. Refused with nothing saved: unknown fields, values out of range,
materials no primitive uses, rigs without two leg chains under one pelvis, actors that are not
track actors, repeated targets and `builtin://hero`.

For the reported Mara coat (material 4: two coat shells plus upper coat and sleeves; trousers
material 6), add to the walk with `stride` (Cinema 47b):

```json
"garments":[{"target":"Mara","garment":[4],"legs":[6]}]
```

The band is measured from the hip joints, not the mesh origin, and its bottom defaults to the
lowest non-sleeve vertex of the selected materials (the hem, about 0.486 m below the hips), so
the same request suits the original and the rebound model. If the rebound export renumbers
materials, select by name (`"garment":["Coat"]`, as listed by `meta.gait_audit`
`garment_materials`). If the waist still follows the thighs on a rebound rig, raise `anchor`
(for example 0.2); if the coat opens too far, lower `max_flare`; if trousers still touch the
inner shell, raise `clearance`. Check the result with the same request plus
`"gait_audit":{"actors":["Mara"],"garment":[4],"legs":[6]}`: the audit samples the
fitted coat. The bundled `builtin://mara` only has a short pelvis-weighted jacket (material
4) over trousers (6); it engages with `"below_hip":0.5,"clearance":0.06`.

Proof tests: `luro-core` `garment` (validation, RON files), `luro-render` `garment_fit`
(a thigh-weighted two-shell coat: leg vertices outside every shell drop at least 20-fold, no
spikes or flipped panels, shell order kept, identity at rest, strength 0 keeps the original;
a long coat on the real Mara rig through the Cinema 47b stride walk: at least tenfold fewer
leg vertices outside the coat with no hem turn above 45 degrees; seek-stable; a second actor
sharing the GLB unchanged; the exact vertex records uploaded to the GPU buffer and restored)
and `luro-mcp` `garment` (preview never saves, save, reload, audit sees the fit, refusals).

Limitations: it is a geometric drape, not cloth (no wind, inertia, folds or self-collision);
the envelope is radial around the pelvis axis, so a garment that must pass between the legs
(a split skirt) is widened rather than split; shallow dents up to about 15 degrees of hem
turn remain near a knee on the real rig; normals are blended, not recomputed; morph targets
on fitted vertices are replaced while the fit applies; legs beyond `max_flare` still poke out
(by design, no ballooning); arms and props are not avoided; the leg sample is capped at 1500
vertices. In this test environment storyboard pixels of skinned humanoids did not change even
with 3 cm of widening (the known storyboard debt in `CONTEXT.md`); the GPU upload itself is
tested. No editor panel (MCP and scene files only); editor renames do not update garment
targets, and a stale target is refused at validation.

## Motion audit (opt-in, read-only)

Add `"motion_audit": true` to any `luro_direct_3d` call to get `meta.motion_audit`. It flags
arm reach keys anchored to the actor itself (`relative_to` is the actor's own target) that keep
a hand on the wrong side of the body while the actor walks or turns, a common sign error that
buries the arm in the torso. Actors face +Z, so their left is +X and their right is -X: a
`right_arm` target at positive local X, or a `left_arm` target at negative local X, is crossed.
It never edits the track: preview stays unsaved, saving stores exactly what it would without
the flag, and without the flag responses are unchanged. Review a saved film without replacing
its timeline:

```json
{"scene_path":"scenes/main.lscene","motion_audit":true}
```

Or add it to a preview direction (`"preview":true,"motion_audit":true` with your cameras,
actors and acting). A finding looks like:

```json
{"code":"wrong_side_self_reach","target":"MaraA","limb":"right_arm","start":7.73,"end":14.0,
 "evidence":{"crossed_seconds":6.27,"moving_seconds":2.4,"moving_start":10.57,"moving_end":13.2,
  "max_weight":1.0,"max_cross":0.2,"peak_time":7.87,"peak_local":[0.2,-0.13,0.0],"self_keys":[7.85,12.3]},
 "suggestion":"..."}
```

The fix is usually a proper-side target (for example `[-0.23,0,0.04]` for the right hand) or
fading `weight` to 0 once the hand should be released. The report also lists its thresholds:
weight at least 0.5, more than 0.05 m past the spine plane for at least 0.75 s, with at least
0.5 s of root travel above 0.1 m/s or turning above 15 degrees per second.

Limitations: it is a conservative advisory from key data, not a collision test. It samples
playback interpolation every 1/30 s (at most 18000 samples per arm), ignores meshes, posed
bones, legs, released or low-weight keys, brief crosses and stationary actors, and skips spans
anchored to other entities. Values are approximate to one sample.

## Reach fix (opt-in, reversible)

`reach_fix` corrects the findings above on a **saved** track by mirroring local X of the
self-relative keys that cause them. Send only `scene_path` and `reach_fix`; any other input
is refused. Preview never writes:

```json
{"scene_path":"scenes/main.lscene","reach_fix":{"mode":"preview"}}
{"scene_path":"scenes/main.lscene","reach_fix":{"mode":"preview","arms":[{"target":"MaraA","limb":"right_arm"}]}}
```

The response `reach_fix` holds `fingerprint`, the audit `findings`, the proposed `edits`,
`corrected` findings with the edited key times, `rejected` findings with reasons and the
exact `inverse`. An edit looks like:

```json
{"target":"MaraA","limb":"right_arm","index":2,"time":7.85,"field":"target","before":[0.2,-0.13,0.0],"after":[-0.2,-0.13,0.0]}
```

Apply only what you reviewed, with the preview fingerprint:

```json
{"scene_path":"scenes/main.lscene","reach_fix":{"mode":"apply","fingerprint":"<from preview>","edits":[<edits from preview>]}}
```

The apply response has `saved: true`, the new `fingerprint`, `applied`, `inverse` and the
motion audit of the saved track. To undo, send `mode: apply` with that new fingerprint and
the returned `inverse` as `edits`; the track comes back exactly.

Rules and limits: a finding is corrected only when every wrong-side key anchored to the actor
itself that drives its interval can be mirrored and the mirrored track no longer has the
finding; otherwise nothing changes for it and it is listed in `rejected`. Keys with a grasp
(special grip, pen or contact), plants, poles anchored to another entity or the world, and two
keys at the same time are never edited; keys on props, other actors or world points are not
touched, and brief crossings or stationary actors are never findings. A self-relative pole is
mirrored with its target. Apply refuses a stale fingerprint, any key that no longer holds its
`before` value, duplicate or conflicting edits, unknown actors and anything other than a
mirror of X (at most 256 edits), validates the timeline before saving and leaves every other
key, layer and file untouched. Playback is unchanged until you apply.

## Motion quality (opt-in, read-only)

`motion_quality` samples the final drawn poses (as rendered) and reports `pose_pop`
(a hips, forearm or hand position that jumps between samples far more than around it),
`angular_snap` (a hips, chest, head or arm bone that turns at least 30 degrees in one sample,
at least 4 times its neighbourhood) and `implausible_joint` (an elbow folded below 20
degrees, a hand swung more than 110 degrees from its forearm, or an arm segment stretched by
more than 15 %, held for 0.1 s). Hips are measured in the world so root keys count; arm
bones in rig space so walking never reads as an arm pop.

```json
{"scene_path":"scenes/main.lscene","motion_quality":true}
{"scene_path":"scenes/main.lscene","motion_quality":{"actors":["MaraA"],"start":4,"end":9,"step":0.0333}}
```

A finding carries `code`, `severity`, `actor`, `group` (`body`, `left_arm`, `right_arm`),
`limb`, `bone`, `start`, `end`, `peak_time`, `evidence` (`metric`, `unit`, `peak_value`,
`threshold`, `local_median`, `events`) and a `recommendation`. Coverage lists the probed
bones, skipped rigs, `partial` reasons (step coarsened, missing arm chains, capped findings)
and `cuts_excluded`. In preflight it is selectable only, never a default check:

```json
{"scene_path":"scenes/main.lscene","preflight":{"checks":["timeline","motion_quality"],"motion_quality":{"actors":["MaraA"]}}}
```

Limitations: thresholds are fixed and generic, not per rig; sample windows spanning a camera
cut are skipped, so a jump exactly at a cut is never reported; a loop seam that really jumps
is reported. Sensitivity depends on the step (velocity changes below 0.06 m divided by the
step are not reported, events shorter than a step can be missed). Legs, fingers, face,
strands, props and other actors are not probed, and twist is not modelled. At most 16 actors,
1800 samples per actor, 7200 poses and 64 findings per request.

## Pose audit torso width

Each `meta.pose_audit` region now reports `lateral_basis` and `lateral_measured_m`. When the
skinned vertices of the abdomen band give a half-width narrower than half the spacing of the
hip joints (a sparse band such as a belt seam or a central strip), the abdomen is raised to
that spacing, marked `estimated: true` and labelled `hip_joint_landmarks`; the chest and well
sampled waists stay `skinned_vertices`. Joint centres lie inside the body, so the floor is a
lower bound of the real width. Thresholds and the clothing margin are unchanged.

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


## Intelligent director: scene visibility and 9:16 composition

Add `"visibility":{...}` inside a `director` input of `luro_direct_3d` to let the director
read the scene. Without it the director, its keys and its report are exactly as before.

```json
"visibility": {"aspect": "vertical", "clearance": 0.3, "scene_geometry": true}
```

- **Geometry.** Every static mesh entity of the scene that is not a directed actor or a worn
  attachment is an occluder, taken from the same world transforms the renderer draws
  (parents included). `builtin://cube` is an exact transformed box; `plane`, `water`, `sphere`,
  `capsule`, `pyramid`, `pine_tree`, `crystal`, `ruin_arch`, `sentinel`, `house`, `tower`, `rock`,
  `chest` and `crate_wood` use the renderer's own triangles. Project GLBs, procedural terrain,
  other built-ins and skinned non-actors are not modelled; they are listed in
  `director.visibility.ignored`. Explicit `blockers` and the other actors still count. Budget:
  1024 occluders and 200 000 triangles. `scene_geometry:false` keeps only blockers and actors.
- **Key points.** Faces are measured from the drawn head joint of each actor (the shared pose
  function, so clips, acting and motion layers count) every 0.25 s, plus 6 cm to eye level;
  rigs without a head bone fall back to the classic 0.22 m above the origin. Action shots also
  check the actor origin. Wide shots check every axis actor.
- **Checks.** Each candidate camera must stay `clearance` metres from every surface and see
  every key point of its shot on samples every 50 ms over the **whole shot**, travelling with
  the actors (up to 400 samples per check). Shots that become hidden while actors move are
  re-aimed (note `alternative angle clear for the whole shot`) or fall back to a wide shot.
  Cuts still land only on cues, keep `min_shot` and the 180-degree side; repeated framings are
  still skipped. The camera follows actor roots, not heads, with uniform 0.25 s keys played on
  the camera rail, so it glides without stop-and-go easing or idle head jitter.
- **Composition.** `vertical` composes for 9:16 with `framing: native` (the keyed vertical FOV);
  `horizontal` for 16:9. Singles place the face on the upper third, over-shoulders slightly
  lower, wides keep both faces inside |x| <= 0.78 of the half-width with 12 cm of headroom under
  0.9 of the half-height. Two-person 9:16 wides move back or turn along the line of action
  until both faces fit. A request whose format or framing differs from the aspect gets a
  warning, because those frames are not composition-checked.
- **Report.** `director.visibility` lists `occluders`, `ignored`, measured `faces`
  (`above_origin` in metres) and one entry per shot with `samples`, `clear` (fraction of clean
  samples), `blocked` spans `{from,to,reason}` and `key_points` (screen positions at the cut).
  Partial blocks also appear in `warnings`. If no shot of the take has a clean sample the
  request is refused with the blocking names and what to change; nothing is written.

The complete A/B recipe is [director-visibility.json](director-visibility.json), run end to end
by `director_visibility_example_previews_saves_reloads_and_matches_the_render_camera`. Mara walks
from `[-2.6,0.85,4.6]` to `[-0.7,0.85,4.0]` (yaw 90, `Walk` then `Idle`) past a 0.4 x 3 x 0.4 m
pillar at `[-1.1,1.5,5.2]`; Elias stands at `[0.7,0.85,4.0]` (yaw -90); a 6 x 3 x 0.2 m back wall
stands at z = 2.2, a bench at `[1.8,0.225,3.3]`, a warm point lamp at `[0,2.8,5.0]`, and the
direction uses the `drama` look with a key rig on Mara. Take A (request 5 previews, 6 saves):

```json
{"scene_path":"scenes/camp.lscene","title":"Pillar A","preview":true,"times":[1.2,3.0,5.0,7.0,9.0],"format":"vertical","framing":"native",
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[-2.6,0.85,4.6],"yaw":90,"clip":"Walk"},{"time":2.5,"position":[-0.7,0.85,4.0],"yaw":90,"clip":"Idle"}]},
           {"target":"Elias","keys":[{"time":0,"position":[0.7,0.85,4.0],"yaw":-90,"clip":"Idle"}]}],
 "director":{"duration":10,"min_shot":1.5,"axis":["Mara","Elias"],"cues":[
   {"time":2.5,"speaker":"Mara","text":"You came back."},{"time":4.5,"speaker":"Elias","text":"I never left."},
   {"time":6.5,"speaker":"Mara","emotion":"fear","text":"Then who was at the door?"},{"time":8.3,"speaker":"Elias","emotion":"tense"}],
   "visibility":{"aspect":"vertical","clearance":0.3}},
 "lighting":{"look":"drama","rig":{"subject":"Mara","key":6,"key_angle":35},"fog":{"density":0.03}}}
```

Take B (request 7) is the same request without `visibility`. Export A with
`{"scene_path":"scenes/camp.lscene","output_path":"pillar-a.mp4","format":"vertical","resolution":1080,"fps":24,"framing":"native"}`;
save B on a copy of the scene and export it the same way for the comparison.

Measured by that test on the saved take, every frame at 24 fps with the camera that
storyboards and exports sample (`preview_camera`, 9:16 native, identical to the keys): every
shot `clear` 1.0, no warnings, no camera within 0.25 m of a surface, no subject face hidden by
scene geometry, measured eye heights 0.4-1.1 m above the origins, preview leaves the file
unchanged and the save reloads to the previewed keys. Take B, measured the same way, hides a
subject face behind the set in at least one frame. Director tests cover an actor behind a
pillar, an actor walking behind one mid-shot, a camera that would stand inside a wall, a fully
blocked scene (refused), 9:16 and 16:9 safe areas with headroom on every frame (the classic keys
fail 9:16), axis, cut timing, follow smoothness and determinism.

Limitations: occlusion is geometric (sightline segments to points), not per-pixel; partial
cover of a face edge, hair and props held by actors are not tested, and actors occlude only as
the classic capsules. Faces are measured every 0.25 s and interpolated. Unmodelled meshes
(project GLBs, terrain) can still hide actors. Composition uses face points with fixed
headroom, not silhouettes. Only one alternative angle per shot is chosen; the director does not
insert extra cuts mid-shot, so a long shot that has no clear camera keeps its best angle and is
reported. Storyboard pixels of bundled humanoids in the headless GPU path have a known
anomaly (see Known debt in CONTEXT.md); this change verified the camera and geometry that the
GPU preview and export share, not rendered actor pixels.

## Acting: IK, gaze, face, lip sync and mocap

Add `acting` (and optionally `lipsync`) to a complete `luro_direct_3d` direction. Each
entry targets an actor of the same request and is saved in the scene, so game cutscenes,
editor playback, storyboards and video export show the same performance. Everything is
evaluated from the timeline time, so seeking gives the same pose. Nothing calls a model or
service at playback. Omit `acting` and scenes behave and serialize exactly as before.

This request was checked against the bundled `builtin://mara` humanoid with an actor named
`Mara` and an entity named `Cup`. Preview first, then save on a working copy:

```json
{"scene_path":"scenes/acting.lscene","preview":true,"times":[0.6,1.4],
 "cameras":[{"time":0,"camera_pos":[0,1.5,3],"camera_target":[0,1,0],"fov_degrees":40},
            {"time":3,"camera_pos":[0.5,1.5,3],"camera_target":[0,1,0],"fov_degrees":40}],
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[0,0.85,0],"clip":"Idle"}]}],
 "acting":[{"target":"Mara","crossfade":0.3,
   "reach":[{"time":0.5,"limb":"right_arm","target":{"position":[0,0.9,0],"relative_to":"Cup"},"grip":0.8},
            {"time":2,"limb":"left_leg","target":{"position":[0.1,0.05,0.1]},"plant":true}],
   "gaze":[{"time":0,"target":{"position":[0,1.2,0],"relative_to":"Cup"}}],
   "face":[{"time":0,"expression":"smile","weight":0.6}],
   "blinks":[1.2],
   "motions":[{"time":1,"source":"builtin://elias","clip":"Act","fade":0.3}]}],
 "lipsync":[{"target":"Mara","time":0.4,"alignment":{"characters":["H","o","l","a"],
   "character_start_times_seconds":[0,0.08,0.16,0.24],"character_end_times_seconds":[0.08,0.16,0.24,0.4]}}]}
```

- **Reach** solves a two-bone chain per limb (`UpperArm/Forearm/Hand`, `Thigh/Shin/Foot`
  with `.L`/`.R`, or Mixamo-style `LeftArm/LeftForeArm/LeftHand`). Keys of one limb blend
  with smoothstep; `weight` fades the IK in and out. `pole` bends the elbow or knee toward a
  point; without it the animated bend is kept. `relative_to` puts the target in the frame
  of another actor or entity at the same time, so a hand stays on a moving object.
  `plant:true` resolves the target once at the key time (foot planting, a palm on a table).
  `grip` curls all fingers toward the palm; for a held handle use `grasp` (see
  [Handle grasp](#handle-grasp-and-hand-held-props)). Unreachable targets stretch the limb straight.
- **Gaze** turns neck (35%) and head toward the target (75 degrees max), then the eyes (30).
- **Face** blends `smile`, `sad`, `angry`, `fear` and `surprise` on the `Mouth`, `Eye` and
  `Brow` bones. `blinks` lists times of fully closed eyes. glTF morph targets named
  `Blink`, `Smile` and `JawOpen` (the bundled humanoids) or ARKit-style names such as
  `eyeBlinkLeft`, `mouthSmileRight`, `jawOpen` are driven too.
- **Lip sync.** Save the `alignment` object of a text-to-speech response with timestamps
  (for example ElevenLabs) next to your project and pass it with the line start `time`.
  Spanish letters become `visemes` keys (`a e i o u mbp fv l s rest`); you can also write
  `visemes` directly. Viseme keys replace phone-driven lip sync for that actor. Lines of one
  actor may abut: a line that starts where the previous one ends (within 0.1 ms) replaces its
  closing rest key; a line that starts earlier is refused as an overlap. No audio is
  generated or downloaded; add the audio with the score tools or in post-production.
- **Motions** layer an imported motion over the body clip. `source` is a project-relative
  `.bvh`, `.glb` or `.gltf`, or `builtin://mara|elias|hollow` with a `clip`. Bones are
  matched by name (LuRo, Mixamo, CMU-style BVH) or `bones` overrides, then retargeted to
  the actor's proportions. `fade` blends in; the next motion key blends the previous out.
  The same file can be reused by any actor with matching bones.

Preview and save validate every number, time order, followed name, the actor's bones and
that each motion source loads and retargets. A failing request leaves the scene untouched.

Limitations: IK has no spine or full-body solve, collision or ground detection, and the
hand or foot keeps its animated orientation (except a grasp with `upright` or `wrist`).
Grip is one curl for all fingers; `grasp` gives per-digit curls for handles. Gaze may
add slight head roll. Expressions are six presets on LuRo face bones; face acting requires
a `Mouth` bone. The viseme rules are for Spanish spelling; other languages are approximate.
Retargeting is rotation-only with limb rest-direction alignment and no twist correction;
it assumes Y-up sources facing +Z, keeps only vertical hip motion (scaled by hip height;
move actors with actor keys) and ignores non-root BVH translations. Acting applies to
directed actors during cinematic playback, not free gameplay, and is paused while the
animator scrubs a clip.

## Precision pen grasp and writing

Add `"pen":{...}` inside the `grasp` of arm `reach` keys to hold a straight pen in a tripod
grasp and drive its **tip** along a world path: thumb and index pads oppose on the shaft,
the middle finger supports it, ring and little fingers curl. The key `target` is then the pen
tip (world, or `relative_to` an actor or entity), not the wrist. The arm is solved with the
key `pole` (elbow), the wrist orients the shaft relative to the paper, and the pen prop,
attached with `pen_socket`, follows the final drawn hand. Keys without `pen` and old scenes
behave and serialize exactly as before; the cylinder `grasp` is unchanged.

The complete recipe is [pen-writing.json](pen-writing.json), run end to end by the MCP test
`pen_writing_example_seats_the_pen_and_writes_on_the_paper`. Mara stands at `[0, 0.85, 0]`
facing +Z; the paper is the plane Y = 1.05 m (normal `[0,1,0]`, a standing desk) in front of her.

1. Generate the pen GLB once: `blender --background --factory-startup --python-exit-code 1
   --python tools/cinema_pen.py -- <project>/assets/models/writing_pen.glb` (origin at the tip,
   +Y along a 0.14 m shaft of radius 0.005 m, one bone `Pen`). Any pen model with that origin
   and axis works.
2. Save the manifests of the recipe in `<project>/assets/library/` and seat the pen:

```json
{"op":"assets_apply","project_dir":"<project>","id":"writing_pen","scene":"scenes/camp.lscene","actor":"Mara","pen_socket":true,"pen_radius":0.005,"pen_tip":0.022}
```

   For Mara's `Hand.R` this stores offset `[0.0685, 0.1114, -0.0369]` and rotation_degrees
   `[43.79, 32.98, 122.18]`. Use the same `pen_radius` and `pen_tip` as the reach keys.
3. Direct the writing (abridged; keys at 1.4, 1.8 and 2.2 s continue the strokes, see the file):

```json
{"reach":[
  {"time":0,"limb":"right_arm","target":{"position":[-0.14,1.09,0.30]},"weight":0,"pole":{"position":[-0.45,1.0,-0.15]}},
  {"time":0.6,"limb":"right_arm","target":{"position":[-0.14,1.09,0.30]},"pole":{"position":[-0.45,1.0,-0.15]},"grasp":{"pen":{"radius":0.005,"tip":0.022,"paper":[0,1,0],"incline":55,"heading":20}}},
  {"time":1.0,"limb":"right_arm","target":{"position":[-0.14,1.05,0.30]},"pole":{"position":[-0.45,1.0,-0.15]},"grasp":{"pen":{}}},
  {"time":2.6,"limb":"right_arm","target":{"position":[-0.04,1.10,0.32]},"pole":{"position":[-0.45,1.0,-0.15]},"grasp":{"pen":{}}},
  {"time":3.2,"limb":"right_arm","target":{"position":[-0.04,1.10,0.32]},"weight":0}]}
```

- **Pen fields** (all optional): `radius` 0.003-0.01 m (0.005), `tip` 0.01-0.04 m from the
  index pad to the tip (0.022), `paper` world normal (`[0,1,0]`), `incline` 30-80 degrees of
  the shaft above the paper (55), `heading` -90 to 90 degrees from pointing back at the writer
  toward the writing hand's side (20), `roll` -60 to 60 degrees of hand roll toward the body
  midline (0). `amount` and `thumb` of the grasp scale the finger closure. `upright` and
  `wrist` must be unset with a pen.
- **Path.** Approach (tip above the paper), contact (tip on the plane), strokes, lift, then a key
  without grasp and `weight:0` to release. Keys ease with smoothstep, so the tip stops at each
  key; use dense keys for flowing handwriting (up to 1024 per track). A key without grasp next
  to a pen key only fades between the animated arm and the pen pose; its target is ignored.
  Separate cylinder and pen grasp keys with such a key. Both hands work (`left_arm` mirrors).
- **Camera.** A close three-quarter view from the writing side, slightly above the hand:
  `camera_pos [-0.6, 1.4, 0.85]`, target `[-0.08, 1.05, 0.3]`, 28-30 degree FOV. Avoid views along
  the shaft, which hide the tripod.
- **Validation.** Bounds, unknown fields, legs, `upright`/`wrist` with a pen, cylinder keys
  blending straight into pen keys, rigs without three-joint finger chains and pen keys whose
  tip misses its target by more than 10 mm (unreachable) are refused before anything is
  written.

Measured (render tests `mara_writes_strokes_with_the_pen_tip_on_the_paper_both_hands` and
`tripod_fingers_touch_the_shaft_without_penetration_from_skinned_vertices`, bundled Mara,
sampled every 20 ms; MCP test above with the Idle clip and the attached pen entity):

| Check | Right hand | Left hand |
|---|---|---|
| Tip vs eased path, 0.6-2.6 s | 0.24 mm | < 0.01 mm |
| Tip vs paper during contact | 0.11 mm | < 0.01 mm |
| Shaft incline vs 55 degrees | 2.44 degrees (wrist limit) | < 0.01 degrees |
| Largest change between 20 ms steps while writing | 0.002 rad, 1.05 mm | 0.002 rad, 0.86 mm |
| Skinned pad gap to shaft: index, middle, thumb | 0.4, 4.0, 0.4 mm | 0.4, 0.4, 1.0 mm |
| Ring, little gap | 21.5, 36.3 mm | 22.6, 42.8 mm |
| Deepest hand vertex inside the shaft | 1.83 mm | none (0.22 mm clear) |
| Attached pen tip in the MCP recipe (Idle clip) | 0.21 mm path, 0.12 mm paper | not run |

Limitations: on Mara's right hand the middle finger stays about 4 mm from the shaft (the
closest it reaches within 30 degrees of abduction) and the right wrist hits its 80 degree
limit, tilting the shaft by up to 2.4 degrees; the hands are not exact mirrors. Contacts
are solved once in the bind pose with each vertex moved rigidly by its dominant bone, so
blended skin may differ by about a millimetre. The pen only avoids the holding hand: there
is no collision with the paper, desk, other fingers or the other hand, and a key below the
plane puts the tip below it. Ink is optional (see below); there is no pressure. Forearm twist is
not limited. The 10 mm reachability check poses each pen key with the directed clip and
acting only (no motion layers, footing or terrain). Bone scale is assumed to be 1. Only
the bundled Mara was measured. Two-hand and interpersonal contacts use `contacts` (see
[Coordinated hand contacts](#coordinated-hand-contacts-two-hands-on-a-handle-and-palm-to-palm)), not the pen.

### Visible ink and the signature recipe

Add `"ink":{...}` inside `pen` to leave a line on the paper. Ink is not keyed by hand: the
final drawn pen tip (the same body pose, motion layers, acting and solved tripod pen frame
the renderer and `pen_socket` use) is sampled at 120 Hz between the first and last inked
key of the arm (at most 2400 samples). A sample writes only while both neighbouring pen keys
carry the ink and the tip lies within `contact` of the paper plane through `point` with the
key's `paper` normal; it is projected onto that plane. Any other sample ends the stroke, so
lifts are never bridged and nothing is drawn in the air. The strokes are cut at the
timeline time and drawn as a flat two-sided ribbon 0.3 mm above the paper through the
ordinary mesh path, so seeking, editor playback, game cutscenes, storyboards and exports show
the same ink. Pen keys without `ink` and old scenes behave and serialize exactly as before.

```json
{"time":1.0,"limb":"right_arm","target":{"position":[-0.052897,1.05,0.28765]},"pole":{"position":[-0.45,1.0,-0.15]},
 "grasp":{"pen":{"radius":0.005,"tip":0.022,"paper":[0,1,0],"incline":55,"heading":20,
   "ink":{"point":[-0.08,1.05,0.3],"width":0.0009,"color":[0.03,0.04,0.2,1],"contact":0.0015}}}}
```

- **Fields.** `point` (required) is a world point on the paper. `width` 0.0002-0.004 m
  (0.0009), `color` linear RGBA 0-1 (dark blue `[0.035,0.05,0.2,1]`), `contact` 0.0003-0.005 m
  (0.0015). Every inked key of one arm must carry the same ink and paper normal; anything else,
  out-of-range values and unknown fields are refused before the scene is written.
- **Response.** When the scene has ink, `luro_direct_3d` adds `ink`: one entry per inked arm
  with `target`, `limb`, `strokes`, `points`, `length_m`, `contacts` (`[start,end]` seconds of
  each stroke) and `extent_min`/`extent_max` (world metres). Without ink the field is absent.

The complete recipe is [pen-signature.json](pen-signature.json), run by the MCP test
`pen_signature_recipe_keeps_the_grip_and_inks_above_the_desk` (preview, save, reload, ink
before, during and after writing). It uses the same manifests and the same two
`luro_library_3d` requests as pen-writing. Mara stands at `[0,0.85,0]`, yaw 0, Idle. All 66
keys hold the pen at full weight from 0 to 4.8 s, so the arm never falls back to the idle
pose or into the desk; the tip starts 4.5 cm above the page, signs four small looped letters
and an underline flourish, then lifts 3.5 cm. Send the third request of the file as is:

```json
{"scene_path":"scenes/camp.lscene","preview":false,"times":[1.2,2.4,3.9],"format":"horizontal","framing":"native",
 "cameras":[{"time":0,"camera_pos":[-0.42,1.36,0.7],"camera_target":[-0.09,1.09,0.285],"fov_degrees":34},
            {"time":4.8,"camera_pos":[-0.38,1.35,0.68],"camera_target":[-0.09,1.09,0.285],"fov_degrees":34}],
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[0,0.85,0],"yaw":0,"clip":"Idle"}]}],
 "acting":[{"target":"Mara","reach":[ "... the 66 inked pen keys of pen-signature.json ..." ]}]}
```

Measured on that recipe (bundled Mara, every 20 ms from 0 to 4.8 s): tip vs key path at most
0.25 mm, tip vs paper while in contact at most 0.12 mm; one continuous stroke of 379 points,
247.8 mm, written from 0.84 to 4.06 s, all on the sheet. Skinned upper arm, forearm, palm and
fingers stay at least 3.7 mm above the desk top (1.048 m) and 1.7 mm above the paper; the pen
barrel stays 18.6 mm from the forearm and 0.7 mm from the palm. Render tests
`ink_follows_the_drawn_tip_only_in_contact_and_breaks_at_lifts`,
`written_ink_is_seekable_and_drawn_as_bounded_ribbons` and
`storyboard_frames_draw_ink_in_pixels_when_no_prop_hides_the_paper` cover the deposit, seeking
and rendered pixels.

Limitations: no pressure or line-width variation, and no ink pooling or texture. Contact is
judged only by the tip's distance from a flat paper plane; there is no collision with the
paper or desk, only measurement in tests. Strokes are recomputed when the track, scene name
or an acting actor's transform or mesh changes, and are cached per thread. On Mara's right
hand the fingers overlap the barrel by up to 1.8 mm (Middle1.R knuckle, 85 mm up the shaft,
at 2.54 s); lowering the grasp `amount` only moves the overlap to the index and thumb pads, and
incline and roll were not explored. Ink is drawn with a depth test like any mesh, so a prop or
hand between the camera and the paper hides it: the render storyboard test
`storyboard_frames_show_ink_only_after_contact_and_are_seek_stable` stands in a full-size
builtin lantern for the pen, which covers the whole line from its camera and makes that test
fail; use a real pen model. Only Mara's right hand was measured.

## Photographic light rig and planar mirror (Cinema 41 and 42)

Optional `stage` on `luro_direct_3d` stores `SceneDocument.cinema_stage` (`luro_core::stage`,
drawn by `luro-render` `stage_render` and `wgpu_renderer`). It is **scene level**: it is kept
when later requests replace the camera track, it may be sent alone (`{"scene_path":...,
"stage":{...}}`, the scene must already have a track) and `"stage":null` removes it. With
`scope` `cinematic` (default) it applies while the cinematic cursor is set: game cutscenes,
editor timeline preview, storyboards and `luro_export_video`; `always` also applies it in game
play and the editor viewport. It never edits scene lights or entities. Without `stage`
scenes, frames and files are exactly as before. Every response with a stage adds a read-only
`meta.stage`, also when only reviewing (`{"scene_path":...}`).

Angles are degrees. `azimuth` is where a light **comes from** around +Y: 0 = from +Z,
90 = from +X; `elevation` is above the horizon.

### Light rig (Cinema 41)

```json
"stage":{"light_rig":{"preset":"warm_practical",
  "key":{"azimuth":45,"elevation":35,"intensity":2.6,"color":[1,0.74,0.46],"shadows":true,
         "softness":0.6,"bias":1.0,"shadow_strength":0.85},
  "fill":{"azimuth":-55,"elevation":10,"intensity":0.3},
  "rim":{"azimuth":170,"elevation":30,"intensity":1.2},
  "ambient":{"color":[0.16,0.11,0.08],"level":0.9}}}
```

- **Key** replaces the scene sun while active and drives the real cascaded shadow map, so set
  geometry and skinned characters cast and receive drawn shadows. `softness` 0-1 widens the
  filter (the larger of it and `lighting.shadow_softness` is used), `bias` 0.25-4 multiplies the
  shadow bias (raise for acne, lower for detached shadows), `shadow_strength` 0-1 (0 equals
  `shadows:false`), `elevation` 5-89, `intensity` 0-20, colors 0-4.
- **Fill** and **rim** are directional lights without shadows (`elevation` -30 to 89); the rim
  adds a small edge term so backlight reads on silhouettes. **Ambient** `color` 0-1 and `level`
  0-4 replace the hemisphere ambient of lit surfaces.
- **Presets** give every value; any field overrides only itself:

  | Preset | Key (az, el, color, intensity) | Shadows (softness, strength) | Fill | Rim | Ambient |
  |---|---|---|---|---|---|
  | `neutral` | 35, 40, `[1,0.96,0.9]`, 2.2 | 0.3, 1 | -50, 15, 0.35 | 180, 35, 0.8 | `[0.12,0.13,0.16]` x1 |
  | `warm_practical` | 40, 28, `[1,0.74,0.46]`, 2.6 | 0.55, 0.9 | -55, 10, 0.3 warm | 170, 30, 0.9 | `[0.16,0.11,0.08]` x0.9 |
  | `cool_night` | 30, 55, `[0.55,0.68,1]`, 1.2 | 0.25, 1 | -50, 12, 0.18 blue | 190, 25, 1.4 | `[0.04,0.06,0.11]` x0.8 |

  The rig is world fixed: pick azimuths for your camera side (the presets assume a camera on
  the +Z side looking toward -Z). Point and spot lights, the `lighting` key/fill/rim spots,
  LUT grading and fog still apply on top.

### Planar mirror (Cinema 42)

```json
"stage":{"mirror":{"center":[0,1.45,2.31],"yaw_degrees":0,"width":1.2,"height":1.8,
  "tint":[0.92,0.94,0.96],"exclude":["Elias"]}}
```

One static, vertical, rectangular mirror. `yaw_degrees` is the facing direction (0 faces +Z,
90 faces +X); the reflecting side is the side it faces. While the camera is on that side the
renderer draws the whole scene a second time from the camera **reflected in the mirror plane**
(true reflected view and projection, so handedness, parallax and camera moves are exact),
with the same lights and shadow map, posed skinned characters and props, and discards every
fragment on or behind the plane (within 2 mm), so the wall the mirror hangs on and anything
behind it never appears. That image is shown only on the mirror rectangle, a quad 2 mm in
front of the plane that is depth tested in the direct view, so a foreground actor or prop
covers the glass correctly. From behind, the mirror shows a dark back. The mirror is not drawn
in its own reflection (no recursion). `exclude` lists entity names that stay in the direct
view but are absent from the reflection (a vampire, a ghost); unknown names, duplicates and
more than 32 names are refused. Mount a mirror on a wall by putting the wall face at or a
little behind the mirror plane, as in the recipe below.

### Hotel recipe: Mara, Elias and an optional exclusion

[hotel-mirror.json](hotel-mirror.json) is the complete recipe, run end to end by the MCP test
`hotel_mirror_example_previews_saves_reloads_reports_and_refuses_invalid_input` (spawn the
set, preview three frames without writing, save, reload, review, keep the stage across a new
direction, refuse bad input with the file untouched, remove with `null`). Start from a new 3D
project (default starter: ground plane at y = 0, Player capsule at the origin behind the wall).
Geometry (metres, Y up, actors face +Z at yaw 0):

| Item | Value |
|---|---|
| BackWall (`builtin://cube`) | centre `[0,1.5,2.2]`, scale `[6,3,0.2]`, front face z = 2.3 |
| Mirror | centre `[0,1.45,2.31]`, yaw 0 (faces +Z), 1.2 x 1.8 m: x -0.6..0.6, y 0.55..2.35 |
| SideWall | centre `[-3.1,1.5,4.2]`, scale `[0.2,3,4]` |
| Desk, DeskLamp | `[1.9,0.4,3.2]` scale `[1.2,0.8,0.6]`; warm point light at `[1.9,1.4,3.2]` |
| Mara (`builtin://mara`, Idle) | `[-0.5,0.85,3.6]` to `[-0.2,0.85,3.3]` over 6 s, yaw 180 (faces the mirror) |
| Elias (`builtin://elias`) | `[0.7,0.85,4.0]`, yaw 200, excluded from the reflection |
| Camera | `[1.6,1.6,6.6]` to `[-1.4,1.6,6.2]` over 6 s, target `[0,1.3,2.31]`, 40 degree FOV |
| Rig | `warm_practical`, key azimuth 45, elevation 35, softness 0.6, shadow strength 0.85, rim 1.2 |

The stage part of the direction:

```json
"stage":{"light_rig":{"preset":"warm_practical","key":{"azimuth":45,"elevation":35,"softness":0.6,"shadow_strength":0.85},"rim":{"intensity":1.2}},
         "mirror":{"center":[0,1.45,2.31],"yaw_degrees":0,"width":1.2,"height":1.8,"exclude":["Elias"]}}
```

What to check in the video: Mara appears twice (directly and in the glass), seen from the
front in the mirror while her back faces the camera; her reflection slides across the glass
as the camera moves from right to left, and its idle motion matches hers; Elias is in the room
but not in the mirror; the warm key throws soft shadows of both actors and the desk toward -X
and -Z. `meta.stage.mirror` gives `normal` `[0,0,1]`, `plane`, the four `corners` and, per camera
key, `sees_mirror` and for each actor the `probe` (root + 0.5 m) and `on_mirror`, the point on
the glass where its reflection is seen from that key (null when outside the glass or when the
actor is behind the plane), so a render can be checked independently. To see Elias in the
mirror, save again without `exclude`.

### Tests and limitations

Covered by tests: core `stage::tests` (preset resolution and overrides, refusal of out-of-range,
non-finite and unknown fields, reflection matrix with determinant -1 that is its own inverse,
wall mirrors, reflection points that follow the camera, plane and rectangle bounds, renames,
deletions, save and reload of legacy and staged scenes); render `stage_render::tests` on real
WGPU frames (a prop behind the camera appears only in the mirror, a box behind the mirror
plane never does, the direct view outside the mirror is unchanged, excluded entities vanish
from the reflection only, the reflection moves when the camera moves, the bundled Mara is
reflected with her pose and can be excluded, the key lights Mara, the rim reaches her,
`shadow_strength` 0 equals no shadows while full shadows darken the floor next to her,
softness changes the image, warm and cool presets shift color, `movie::validate` refuses bad
stages); editor `cinema_edit` (Inspector rename and Del keep exclusions consistent in one undo
step); MCP `stage::tests`.

Limitations: one static vertical rectangular mirror per scene; no curved, tilted, moving or
recursive mirrors. The reflection is a full second scene pass at the frame size (no frustum
culling), so a visible mirror roughly doubles scene draw cost. Particles, weather, debug lines
and custom shader-graph materials are not reflected the same way (custom materials use the
standard shader in the reflection). Excluded entities still cast shadows that remain visible in
the reflection, and worn items must be excluded by their own names. The mirror is drawn after
post-processing input like any surface, so SSAO and bloom treat it as a flat surface. The rig
key replaces the sun only (no per-light shadows for fill, rim or point lights). The editor has
no stage panel yet: author it through MCP or the scene file; the stage is not part of the
Cinema layers panel. Storyboard pixels of bundled humanoids have a known anomaly in the headless
test environment (see Known debt in CONTEXT.md); the mirror tests measure pixel differences, not
the figure's size.

## Choreography: hug, push, hold, handoff and locomotion to a chair

Optional `choreography` in a complete `luro_direct_3d` direction (cameras required) compiles
reusable routines once, through the pure `luro_core::choreo`, into **ordinary editable tracks**:
actor root keys, prop actor keys and acting reach keys (two-bone IK with elbow and knee poles,
prop grasp contacts). Playback, the editor, storyboards and exports never run choreography
code, so seeking is exact and nothing needs a model or service. Body landmarks (shoulder, hip
and ankle heights, arm and leg lengths, floor) and in-place clip stride speeds are measured
from each actor's rig (`luro_render::choreo`); nothing depends on clips the rig lacks (the
bundled Mara has `Idle`, `Walk` and `Run`). Without `choreography` the direction, the scene
and the file are exactly as before.

```json
"choreography":{"interactions":[ ... ], "locomotion":[ ... ]}
```

Locomotion compiles first, so interactions see where the actors moved. Nothing is merged or
saved unless every request is valid:

- **No implicit overwrites.** Each routine claims limb windows (`meta.choreography.windows`);
  an authored reach key of that limb inside a window, or two routines on one limb, is refused
  (`Conflicting choreography ...`). Push recoil only inserts root keys where the recipient has
  none; locomotion only appends after the actor's last authored key. A handoff prop must exist
  once in the scene, must not be listed in `actors` and must not be attached to a bone.
- **Staging and reach.** Distances, facing (within 50 degrees) and arm reach from the shoulder
  (98 % of the measured arm) are checked when compiling, and every plain reach is measured on
  the drawn wrist: more than 50 mm off is refused as `Unreachable on the drawn pose`. Held prop
  contacts more than 10 mm off are refused by timeline validation, as for `contacts`.

### Interactions (Cinema 34)

Every interaction has `phases {anticipation 0.05-2, approach 0.1-3, sustain 0.05-30, release
0.1-3}` around `touch`: arms rest at a ready point in front of the actor and rise to part
weight during the anticipation, reach the target at `touch`, hold for the sustain and return to
the animation over the release, on **both** participants at the same times.

- **`hug`** `{actors:[A,B], touch, phases, grip 0.4}`: A's hands go on B's upper back over the
  shoulders, B's around A's waist, all four relative to the partner (they follow if it moves),
  elbows out. Stage 0.25-0.75 m apart, facing; with the bundled humanoids (0.55 m arms) use
  about 0.3 m.
- **`push`** `{pusher, recipient, touch, phases (0.25/0.35/0.2/0.4), recoil {distance 0.35,
  duration 0.6, recover}}`: both open palms on the recipient's chest; from `touch` the
  recipient's root moves `distance` away from the pusher over `duration` with procedural
  backward steps and arms thrown out for balance (only when those limbs are free; otherwise
  `notes` says so). Without `recover` the recipient stays displaced and may have no later root
  keys; with it the root returns to the authored path `recover` seconds later. Stage 0.35-1.1 m.
- **`hold`** `{hands:[{actor, arm, pole}, {...}], touch, phases, grip 0.6}`: the two hands meet
  3 cm either side of a point midway between the actors just above hip-joint height, relative
  to the first actor. Stage 0.25-1.0 m; facing is not required (side by side works).
- **`handoff`** `{prop, giver, receiver, start, transfer, phases (0.3/0.8/0.6/0.5), meet,
  radius 0.005, fps 20}`; participants `{actor, arm, pole, grip, carry, palm, fingers}`. One
  prop, one actor track keyed at `fps` in the world, never a second entity: it follows the
  giver's carry point from `start` (the giver's hand blends on 0.3 s earlier), pulls back 3 cm
  during the anticipation, travels to `meet` (default midway at shoulder height minus 0.2 m)
  while the receiver's hand rises, is held still by **both hands** for the sustain, then
  follows the receiver to its carry point. The hands hold grasp contacts relative to the prop
  at `grip` offsets along prop +X (giver -0.05, receiver +0.05, at least 0.06 m apart), so the
  hand transforms follow the prop and the prop never jumps. Default arms are on the side of the
  meeting point, default elbow poles out to that side and down, default grips thumb-up side
  grips; `palm` and `fingers` are prop-frame directions. Prop frame: origin on the grip line,
  +X from giver to receiver while both hold it. Stage 0.45-1.6 m apart, facing.

[photo-handoff.json](photo-handoff.json) is the complete photograph recipe, run by the MCP
test `photo_handoff_recipe_passes_one_prop_between_two_drawn_hands` (save, reload, drawn grips
of the reloaded scene, refusals of a busy arm, a doubled prop, unknown fields, a missing prop,
staging too far or out of reach and overlapping grips, and a preview that never writes).
Staging: Mara at `[0,0.85,0]` yaw 0 and Elias at `[0,0.85,0.9]` yaw 180, both `Idle`, right
arms; the prop entity is `Photo.card` from an environment set; Mara holds from 0.6 s, both
hold from 2.7 to 3.3 s around `transfer` 3.0 s, Mara is free at 3.8 s and Elias carries it to
his waist by 4.1 s. Its choreography:

```json
"choreography":{"interactions":[{"kind":"handoff","prop":"Photo.card",
  "giver":{"actor":"Mara","arm":"right_arm","grip":-0.05},
  "receiver":{"actor":"Elias","arm":"right_arm","grip":0.05},
  "start":0.6,"transfer":3.0,
  "phases":{"anticipation":0.3,"approach":0.8,"sustain":0.6,"release":0.5},
  "radius":0.005,"fps":20}]}
```

`meta.choreography.interactions[i]` lists the phase `times`; for a handoff the drawn
`hands[].max_miss_mm`, `max_grip_span_error_mm` (socket spacing versus the grips),
`max_wrist_distance_mm`, `prop_max_step_mm_per_ms` over the whole handoff, `take_jump_mm` and
`release_jump_mm` (prop movement across 2 ms at the take and release), `prop_entities` and
`meet`; for hug, push and hold `hands[].max_wrist_miss_mm` on the drawn wrists, plus
`max_wrist_gap_mm` for hold and `recoil_m` for push. The MCP test
`hug_push_and_hold_reach_the_partner_on_the_drawn_pose` stages a hug at 0.3 m, a push at
0.5 m with a recovering recoil and held hands, all within 20 mm on the drawn wrists.

### Locomotion (Cinema 35)

`locomotion:[{actor, start, moves, clips {idle, walk, run}, rate 20, plant_feet}]`. The actor
must be directed and have no root keys after `start`. Moves:

- **`run`** `{to:[x,z], speed 3.5, accel 0.8}`: turns in place if needed, then a smoothstep
  speed ramp to full speed and cruise; root keys at `rate` choose `Run` (2 m/s and up) or `Walk`
  at a clip rate of ground speed over the clip's measured stance-foot speed, so strides match
  the ground. A run must end with a brake.
- **`brake`** `{distance}`: smooth deceleration to rest along the heading, refused above
  7 m/s^2 (the error names the shortest distance); the clip slows from Run to Walk to Idle.
- **`backpedal`** `{to:[x,z], speed 0.8}`: steps backward within 60 degrees of straight behind
  while facing forward, on `Idle` with procedural steps: each foot is planted at a fixed world
  point while the other swings in a low arc, at most 0.3 m per step, with the root lowered a few
  centimetres so the stance knee bends instead of locking. The last step squares both feet.
- **`sit`** `{seat {position, yaw}, duration 1.4, hold 1}`: `position` is the centre of the
  seat surface (y is the seat height) and `yaw` the seated facing. The actor must stand at the
  stand point, 0.85 thigh lengths in front of the seat centre, within 0.15 m and 25 degrees
  (a refusal names the exact point). The hips travel back over the seat first, then lower so
  the hip joints rest 8 cm above the seat, while both ankles stay planted by leg IK with knee
  poles forward. Seat height and leg reach are checked.
- **`stand`** `{duration 1.4, hold 0}`: weight forward, then rise back to the stand point; the
  legs return to the animation 0.3 s later.
- **`wait`** `{duration}`.

[chair-sit.json](chair-sit.json) is the complete chair recipe, run by the MCP test
`chair_recipe_runs_brakes_backpedals_sits_and_stands` (save, reload and validation, refusals of
a misplaced seat, a run without brake, authored keys after `start` and a missing clip).
Staging: Mara at `[0,0.85,0]` yaw 0; seat surface `[0,0.45,6.6]` yaw 0 (a built-in bench is
placed under it for the picture only); from 0.5 s she runs to `[0,6]` at 3.5 m/s, brakes over
1.8 m to about z 7.8, backpedals to the stand point `[0,6.95]`, sits from about 5.1 s, holds 1 s
and stands. Its choreography:

```json
"choreography":{"locomotion":[{"actor":"Mara","start":0.5,"moves":[
  {"kind":"run","to":[0,6],"speed":3.5,"accel":0.8},
  {"kind":"brake","distance":1.8},
  {"kind":"backpedal","to":[0,6.95],"speed":0.8},
  {"kind":"sit","seat":{"position":[0,0.45,6.6],"yaw":0},"duration":1.4,"hold":1.0},
  {"kind":"stand","duration":1.4,"hold":0.5}]}]}
```

`meta.choreography.locomotion[i]` lists the move start `times`, `root_keys`,
`top_speed_mps`, `max_root_accel_mps2` between key intervals, `planted_steps` and
`max_plant_error_mm` (drawn ankles versus every planted target), and per seat
`hips_above_seat_mm`, `knee_bend_deg` and `foot_slide_mm` on the drawn pose. On the recipe the
top speed is 3.5 m/s, planted feet stay within a few millimetres, the hips rest about 74 mm
above the seat and the knees bend about 95 degrees. Render tests in `luro_render::choreo`
check the drawn feet, hips and knees of Mara while sitting and backpedalling and the drawn
hands and prop through a handoff; core tests in `luro_core::choreo` check continuity, phase
timing, speed profiles and every refusal.

Limitations, honestly: arms and legs are two-bone IK with poles; there is no collision between
the two actors, the arms and the partner's body, or the actor and the seat. Hands in a hug rest
on the partner's back surface but the forearm may pass close to or through its sides. A handoff
grip is a power grasp around a thin edge cylinder, not a fingertip pinch. Push recoil and
backpedal steps are simple low arcs; recoil steps are not knee-bent, so a long recoil can leave
a foot slightly short of its plant. The root has no pitch: the torso does not lean forward when
sitting or standing, and braking has no backward lean. Run and brake play the rig's in-place
clips at matched rates; set `plant_feet` to add `footing_auto` plants on the clip-driven
stretch. Inserted recoil keys split an eased authored segment, which slightly reshapes it.
Only the bundled Mara and Elias rigs were measured.

## Facial performance: mixed emotions, microexpressions and Spanish speech

Optional `facial` in a complete `luro_direct_3d` direction adds an additive layer per actor
(`luro_core::facial`, applied by `luro-render` `facial` inside the shared body pose, so the
renderer, attachments, storyboards and exports draw the same face). It sits on the actor's
acting track; MCP adds an empty one when it is missing. Everything is a pure function of
timeline time, so seeking matches playback. Without `facial` and without `articulation`,
scenes, mouths and files are exactly as before. Playback uses no model, voice or service.

- **`emotions`** `{expression, start, end, weight, attack, release}`: sustained, may overlap.
  Weights add per channel on top of acting `face` keys, each channel clamps to 1 and all
  channels together to 1.6, so mixed emotions stay readable (sad 0.5 under a late smile 0.4).
- **`micro`** `{time, expression, weight <= 0.6, onset 0.02-0.12, hold 0-0.25, release 0.05-0.3}`:
  a brief eased peak, at most 0.67 s, that returns to nothing.
- **`darts`** `{time, yaw -12..12, pitch -8..8, hold, saccade}`: both eyes jump after gaze is
  applied, hold and return; the upper lids follow small vertical turns. Darts may not overlap.
- **`blinks`** `{time, weight, close 0.03-0.2, release 0.06-0.5}`: fully closed at `time`, fast
  close and slower release, combined with acting `blinks` by maximum. Blinks may not overlap.
- **`speech`** `{coarticulation, bilabial, jaw, lips, lead}` (all optional): the actor's
  imported visemes are played with neighbour blending, a full bilabial closure held from each
  m/b/p onset for `bilabial` seconds (capped by the next key), a first-order lagged jaw and
  lips and a small anticipation `lead`. Key times are kept. Emotions never reopen a held
  closure. After the last key the mouth settles to the same rest shape as without the layer.
  `speech` needs viseme keys from `lipsync`.

Rig capabilities: emotions, micro and speech need a `Mouth` bone; darts and blinks need `Eye`
bones (`Eye.L/R` or `LeftEye/RightEye`). Shapes go through the same channels as acting faces:
Mouth, Eye and Brow bones plus the `Blink`, `Smile` and `JawOpen` (or ARKit-style) morphs, so
rigs with few or no morphs still move. Custom characters work when they use those names.

### Articulated Spanish import

Add `"articulation":{"pause":0.18,"tags":true,"assimilation":true}` to a `lipsync` line.
Onsets keep their imported start times. Bracketed direction tags such as `[pausa]` are skipped,
also when split over several entries (`"["`, `"pau"`, `"sa]"`); unmatched brackets are refused.
Spaces and punctuation no longer close the mouth: it rests only when the silence between two
spoken letters is at least `pause` seconds, and after the last letter. `n` before b/v/m/p
closes the lips, and b/v between vowels of one phrase only nearly closes them (weight 0.7).
A line made only of tags produces no keys. The response lists, per line, `lipsync[i]` with
`keys`, `first_key`, `last_key` and `report` (`characters`, `spoken`, `speech` span, `pauses`,
`closures`, `ignored` tag spans, all in timeline seconds), and `facial[i]` with the cue
windows, the held `closures` (`time`, `until`, `weight`) and `layer_neutral_after`.

To use your own existing recording, replace only the placeholder alignment of the example:

```json
{"target":"Elias","time":<timeline second where the line starts>,
 "articulation":{"pause":0.18},
 "alignment":{"characters":["<one string per character>", "..."],
   "character_start_times_seconds":[<seconds from the line start, non-decreasing>],
   "character_end_times_seconds":[<same length, each >= its start>]}}
```

The three arrays must have the same length (1 to 20000); times are finite and at most
600 s. Nothing else from the source file is read, and no audio is generated or attached.

### Close-up example

[facial-closeup.json](facial-closeup.json) is a complete 4 s request for Elias standing at
`[0,0.85,0]`, yaw 0 (facing +Z), head joint at about `[0,1.54,0]`: camera `[0,1.6,0.7]` to
`[0.03,1.6,0.68]`, target `[0,1.57,0]`, 28 degree FOV, `framing:"native"` (`auto` refits to
actor centres and pulls back from a face). Its alignment is a synthetic placeholder for
"[pausa] Mamá, ven." starting at 0.5 s. It is run by the MCP test
`facial_closeup_example_previews_saves_reloads_and_refuses_bad_data` (preview, save, reload and
refusal of bad targets, ranges, pauses, brackets and NaN times without touching the file).

Covered by tests: core `facial::tests` (overlap and budget, micro and dart envelopes, blink
release, closures held exactly at onsets, continuous jaw at 240 Hz, rest recovery identical
to the plain mouth, articulated keys and diagnostics, validation) and render
`bundled_elias_and_mara_show_layered_performance_closures_and_recover_neutral`, which skins
the drawn vertices of the bundled Elias and Mara through the shared pose and morphs: the layer
moves the face by more than 1 mm, the dart turns the eye by more than 4 degrees, lips are
narrower than rest and than 60% of the open vowel at the m/v onsets, the jaw does not move
inside the tag, the pause returns to within 15% of rest, the blink closes, the face is
bit-identical to the plain take after the cues and evaluation order does not matter.

Limitations: letters map to ten mouth classes; there is no stress, prosody, tongue or teeth
model, and only Spanish spelling rules are used. Coarticulation is a neighbour blend with a
first-order lag, not a muscle model. Morph channels are only blink, smile and jaw; other
emotions use bones. Eye darts rotate the eye bones in bind space by small angles and do not
check the eyelid mesh. Only square brackets are treated as tags. Storyboard pixels of a face
close-up could not be verified in the test environment (see Known debt in CONTEXT.md); the
proof is on skinned vertices of the drawn pose. Check your first preview frames.

## Presence: breathing, emotional beats, eye-led looks and body language

Optional `presence` in a complete `luro_direct_3d` direction adds a living layer per actor
(`luro_core::presence`, drawn by `luro-render` `presence` inside the shared body pose, so the
renderer, attachments, the pose and motion-quality audits, storyboards and exports draw the same
bones). It sits on the actor's acting track; MCP adds an empty one when it is missing. It is
stored as `CinematicTrack.presence`, so game cutscenes and editor playback use it too. Every
value is a pure function of timeline time: seeking, replay and export agree and nothing
drifts. Outside `start`..`end` and outside every beat and look the pose is bit-identical to the
same take without the layer. Without `presence` scenes and files are exactly as before.
Playback uses no model or service, and no audio is generated.

[hotel-clerk-presence.json](hotel-clerk-presence.json) is a complete 10 s request: a hotel
clerk (`builtin://mara` as entity `Clerk`) at `[0,0.85,0]` facing +Z breathes, shifts weight and
moves slightly; at 3.0 s the eyes find a photograph on the desk (an entity named `Photograph`
at about `[0.55,1.0,0.45]`, no mesh needed), the head follows 0.25 s later, a surprise beat at
3.3 s recoils and settles, fear grows from 4.0 s with a nervous edge from 4.6 s, and everything
releases before 10 s. It is run by the MCP test
`hotel_clerk_example_previews_reports_saves_reloads_and_refuses_bad_data` (preview without
writing, five rendered frames, `meta.presence`, save, reload, review of the saved scene and
refusal of bad values with the file untouched). The layer itself, preview first:

```json
{"scene_path":"scenes/hotel_lobby.lscene","preview":true,"times":[1.0,3.15,3.5,5.5],
 "cameras":[{"time":0,"camera_pos":[0.5,1.55,2.1],"camera_target":[0,1.4,0],"fov_degrees":32},
            {"time":10,"camera_pos":[0.35,1.55,1.8],"camera_target":[0,1.4,0],"fov_degrees":30}],
 "actors":[{"target":"Clerk","keys":[{"time":0,"position":[0,0.85,0],"yaw":0}]}],
 "presence":[{"target":"Clerk","seed":11,"start":0,"end":10,"fade":0.6,
   "breathing":{"rate":13,"depth":1.0,"asymmetry":0.35},
   "weight_shift":{"period":8,"amount":0.5},"micro":{"amount":0.4},
   "looks":[{"start":3.0,"end":8.6,"target":{"position":[0,0.02,0],"relative_to":"Photograph"},
             "eye_time":0.1,"lead":0.25,"head_time":0.6,"head_share":0.7,"max_eye":25,"max_head":55}],
   "beats":[{"emotion":"surprise","start":3.3,"attack":0.2,"hold":0.6,"release":0.5},
            {"emotion":"fear","start":4.0,"attack":0.8,"hold":3.4,"release":1.2,"intensity":0.8},
            {"emotion":"nervous","start":4.6,"attack":1.0,"hold":3.0,"release":1.0,"intensity":0.5,"face":false}]}]}
```

Then send the same request with `"preview":false` to save. To review a saved scene, send only
`{"scene_path":"scenes/hotel_lobby.lscene","times":[3.4]}`; `meta.presence` is reported again.

- **Layer** `{target, seed, intensity 0-1.5, start, end, fade 0-3}`: `seed` gives each actor its
  own phase so two actors never breathe or sway in unison; `intensity` scales the body; the
  layer fades in after `start` and out before `end` (open-ended without `end`).
- **`breathing`** `{rate 6-30 bpm (14), depth 0-2 (1), asymmetry 0-1 (0.3)}`: eased inhale over
  40% of the cycle and a longer exhale; chest and upper spine lift, the neck counters so the head
  stays steady, and the right shoulder rises a little less and a little later than the left.
- **`weight_shift`** `{period 4-30 s (9), amount 0-1 (0.5)}`: the pelvis moves over one foot and
  back (up to 14 mm for a 0.85 m leg, scaled by the rig's legs), the unloaded hip drops and the
  spine and chest counter-roll. The feet are put back where the animation placed them by
  two-bone leg IK, with their animated orientation; the actor root never moves.
- **`micro`** `{amount 0-1 (0.5)}`: sub-degree, non-repeating head, neck and chest movement.
- **`beats`** `{emotion, start, attack 0.05-3 (0.3), hold 0-30 (1), release 0.05-5 (0.8),
  intensity 0-1 (1), face (true), body (true)}`. Beats may overlap and add up.

  | Emotion | Face channels | Body language |
  |---|---|---|
  | `fear` | fear 0.8, surprise 0.15 | withdrawal: weight back, chest back, shoulders raised and hunched, chin in |
  | `nervous` | fear 0.35, smile 0.2, sad 0.1 | asymmetry: left shoulder up, chest turned, head tilted, extra fidget |
  | `surprise` | surprise 0.9, fear 0.1 (eases to 70% while held) | recoil at the end of the ramp, then settles to 35% |
  | `anger` | angry 0.85 | forward tension: weight forward, chest in, head level and jutting |
  | `sadness` | sad 0.85 | slump: chest caved, head down, shoulders dropped and rolled forward |

  Face weights are mixed with acting `face` keys and the `facial` layer (each channel up to 1,
  all together up to 1.6). Mouth bone shapes from lip sync and every blink are kept exactly;
  the beat shows on brows, eyes and the `Smile` morph.
- **`looks`** `{start, end, target, weight (1), eye_time 0.03-0.4 (0.1), lead 0-1 (0.18),
  head_time 0.1-2 (0.5), head_share 0-1 (0.75), max_eye 5-35 (25), max_head 5-80 (60)}`: the eyes
  turn over `eye_time`, the neck (35%) and head take `head_share` of the turn, limited to
  `max_head`, starting `lead` seconds later over `head_time`; the eyes cover the rest up to
  `max_eye`. At `end` the eyes return first and the head follows after `lead`. `target` is a
  world point or `relative_to` an actor or entity (followed while it moves). A look must start
  after the previous one is released (`end + max(eye_time, lead + head_time)`).

Order in the drawn pose: motion layers, presence body, footing, reach IK, grasp and contacts,
presence look, acting gaze, face, secondary motion and strands. Authored plants, reaches,
grasps and hands therefore keep the last word, and an acting `gaze` at weight `w` leaves the
look only `1 - w` (full weight disables it). `meta.presence` lists per actor the `window`, each
beat's `start`, `peak`, `release` and `neutral`, each look's `eyes_on_target`, `head_starts`,
`head_settled`, `released` and `mode`, and the rig support (`eyes`, `head`, `neck`, `torso`,
`shoulders`, `feet_held`, `notes`).

Rig support and fallbacks:

| Rig | Body | Looks | Face beats |
|---|---|---|---|
| Bundled humanoids (`builtin://mara`, `elias`, the 53-joint pack) | hips, spine, chest, neck, head; shoulders move the upper arms when there are no clavicles | eyes lead, head follows | brows, eyes, Smile morph |
| Custom rig with `Shoulder.L/R` or `LeftShoulder` | clavicles lift and roll | as above | needs a `Mouth` bone |
| Rig without `Eye.L/R` (or `LeftEye/RightEye`) | unchanged | `mode: head_only`: neck and head take the whole turn (head_share 1), still starting after `lead`; nothing moves before | brows only if present |
| Rig without `Hips`, `Spine` or `Chest` (`builtin://hero`) | refused | needs a `Head` bone | refused unless `face:false` |
| Rig without leg chains | body moves, that foot is not held (reported in `notes`) | unchanged | unchanged |

Validation refuses unknown fields, out-of-range or non-finite values, beats or looks outside the
take, overlapping looks, a `relative_to` that is not a scene entity, targets that are not actors
of the track, duplicates, an empty layer and rigs that lack the bones a feature needs, before
anything is written.

Covered by tests: core `presence::tests` (asymmetric inhale and exhale, per-actor phase,
bounds, identity outside the window, continuity at 1 ms, distinct faces and bodies for every
emotion, surprise recoil and settle, eye lead timing, validation, rename and deletion), render
`presence::tests` on the bundled Mara through the shared body pose (neck, pelvis and shoulder
joints move while the root is identical and both feet stay within 2 mm; bit-identical outside
the window; seeking replays bit for bit; mouth bone relative to the head unchanged under fear
with visemes, brows different for fear and anger, blink kept; fear moves the neck back, anger
forward, sadness lowers the head, nervous lifts the left side more, surprise recoils then
settles; eyes turn more than 5 degrees before the head moves, the head gains more than 20
degrees within its limit; a Mara copy without eye joints stays identical until the head starts
and then turns further; full-weight acting gaze wins; `attach::drawn_pose` equals the drawn pose).

Limitations: the body is rotation offsets on named joints plus a pelvis shift, not a
physical or full-body balance solve; the centre of mass is not checked against the feet.
Feet are restored by leg IK only when the leg can reach (very straight legs may keep a
fraction of a millimetre of error). Breathing rate does not change with emotion. Face responses
use only the five supported channels (no asymmetric or per-muscle shapes), and with imported
visemes the emotion does not widen or open the lips at all. Looks do not check occlusion or
eyelid geometry, and the eyes do not converge separately beyond aiming each joint. Presence runs
only for directed actors during cinematic playback, is paused while the animator scrubs a clip,
and pelvis distances assume rig units of metres. Storyboard pixels of bundled humanoids have a
known anomaly in the headless test environment (see Known debt in CONTEXT.md); the proof is on
the drawn bone transforms.

## Coordinated hand contacts: two hands on a handle and palm to palm

Optional `contacts` in a complete `luro_direct_3d` direction coordinates hands that must
meet something exactly. Each request is baked once into ordinary saved tracks and plays
without MCP: actor keys for a handle entity and arm `reach` keys whose `grasp` carries a
`contact` (`luro_core::contact`). A contact key's `target` is the contact point itself (on
the handle axis, or on the palm skin), and the hand takes the world palm and finger
directions of the key: the renderer derives the hand rotation and the wrist position that put
the solved contact socket on the point and runs the two-bone arm IK with the key `pole`,
limiting the wrist bend to 80 degrees. Everything is a pure function of timeline time, so
seeking matches playback. Without `contacts` (and without `grasp.contact`) scenes behave and
serialize exactly as before.

- **`two_hand_handle`.** One directed `actor` holds one rigid horizontal handle `prop` (an
  existing entity, origin at the handle centre, +X along the axis, +Y up) at two distinct
  `grips` offsets along +X (at least 0.07 m apart, 0.04 m inside the ends of `length`). The
  `path` (world `center` and `yaw` in degrees per key, eased) keys the prop; each grip target is
  relative to the prop, so both hands follow the drawn handle at all times. `palm` and
  `fingers` are handle-frame directions (default palms down `[0,-1,0]`, knuckles away
  `[0,0,1]`), `radius` 0.004-0.05 m (0.016) shapes the finger wrap, `poles.left/right` are
  elbow hints in the actor frame, `fade` (0.4 s) blends the arms on before the first key and
  off after the last.
- **`palms`.** Two `hands` of different directed actors (`actor`, `arm`, optional `pole` in
  the actor frame) meet on the world contact `path` (`time`, `point`, where the palm skins
  touch). The first palm faces `normal`, the second `-normal`, both with `fingers` (default up).
  Each palm starts `separation` metres (0.12) back along its own palm direction `approach`
  seconds (0.5) before the first key and returns there `release` seconds (0.5) after the last;
  `fade` (0.4 s) blends from and to the animated arm. Fingers open flat (bind pose); the palm
  socket lies on the plane of the most palmar skin of that open hand, found from the rig's
  vertices.
- **Refused before anything is written:** unknown fields, an undirected or missing actor or
  prop, a prop that is also an actor in `actors` or a contact actor, or is attached to a bone
  (cyclic: the hands would follow a prop that follows a hand), coincident or off-handle grips,
  parallel or zero directions, the same actor twice in `palms`, legs, keys before 0 s or out
  of order, an arm used by two contacts or already carrying `reach` keys, the same handle in
  two requests, and any held contact whose drawn socket misses its point by more than 10 mm
  (unreachable).
- **Response.** `contacts` lists per request the samples (24 Hz over the hold), and per hand
  `max_miss_mm`, `max_palm_deg`, `max_fingers_deg` and `skin_mm` ([min, max]: handle, skin
  distance to the handle surface within 6 cm of the grip, negative inside; palm, how far the
  hand skin lies past its palm plane). Handles add `max_prop_grip_error_mm` (socket vs the
  prop's own grip point), `max_axis_deg` (socket +X vs prop +X) and
  `max_grip_span_error_mm`; palms add `max_palm_centre_gap_mm` and `max_opposition_deg`.
  All are measured on the final drawn pose (clip, layers, acting), like attachments.

The recipes [two-hand-handle.json](two-hand-handle.json) and
[palm-contact.json](palm-contact.json) are run end to end (apply manifests, direct, save,
reload, validate, seek, refused variants) by the MCP tests
`two_hand_handle_recipe_holds_the_moving_bar_and_refuses_bad_requests` and
`palm_contact_recipe_meets_two_actors_and_refuses_bad_requests`. Generate the bar once with
`blender --background --factory-startup --python-exit-code 1 --python tools/cinema_bar.py --
<project>/assets/models/cinema_bar.glb` (0.7 m, radius 0.016 m, origin at the centre, +X
axis); the test stands in `builtin://lantern` for it because generated GLBs are not in git.
The direction of the handle recipe (Mara at `[0,0.85,0]` facing +Z, Idle; bar entity
`Bar.handle` from the `push_bar` environment set; side camera from -X):

```json
{"scene_path":"scenes/camp.lscene","title":"Two-hand bar","preview":false,"times":[0.4,1.0,2.0,3.0,3.6],
 "cameras":[{"time":0,"camera_pos":[-2.2,1.2,0.3],"camera_target":[0,1.05,0.25],"fov_degrees":32},
            {"time":4,"camera_pos":[-2.2,1.2,0.3],"camera_target":[0,1.05,0.25],"fov_degrees":32}],
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[0,0.85,0],"yaw":0,"clip":"Idle"}]}],
 "contacts":[{"kind":"two_hand_handle","actor":"Mara","prop":"Bar.handle","radius":0.016,"length":0.7,
   "grips":{"left":0.2,"right":-0.2},"palm":[0,-1,0],"fingers":[0,0,1],"fade":0.4,
   "poles":{"left":[0.45,0.05,-0.2],"right":[-0.45,0.05,-0.2]},
   "path":[{"time":1.0,"center":[0,1.05,0.34],"yaw":0},{"time":2.0,"center":[0.02,1.12,0.32],"yaw":10},
           {"time":3.0,"center":[-0.03,1.0,0.36],"yaw":-8}]}]}
```

The high five (Mara at `[0,0.85,0]` yaw 0 and Elias at `[0,0.85,0.9]` yaw 180, both Idle;
camera from -X at the contact height):

```json
{"scene_path":"scenes/camp.lscene","title":"High five","preview":false,"times":[0.6,1.0,1.4,2.0,2.6],
 "cameras":[{"time":0,"camera_pos":[-2.4,1.35,0.45],"camera_target":[-0.15,1.3,0.45],"fov_degrees":34},
            {"time":3.2,"camera_pos":[-2.4,1.35,0.45],"camera_target":[-0.15,1.3,0.45],"fov_degrees":34}],
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[0,0.85,0],"yaw":0,"clip":"Idle"}]},
           {"target":"Elias","keys":[{"time":0,"position":[0,0.85,0.9],"yaw":180,"clip":"Idle"}]}],
 "contacts":[{"kind":"palms","hands":[{"actor":"Mara","arm":"right_arm","pole":[-0.5,0.15,0.1]},
                                     {"actor":"Elias","arm":"left_arm","pole":[0.5,0.15,0.1]}],
   "normal":[0,0,1],"fingers":[0,1,0],"separation":0.12,"approach":0.5,"release":0.5,"fade":0.4,
   "path":[{"time":1.4,"point":[-0.15,1.45,0.45]},{"time":2.0,"point":[-0.15,1.45,0.45]}]}]}
```

Measured on these recipes (bundled Mara and Elias, Idle clip, 24 Hz over each hold; values
are rounded to 0.1 mm and 0.01 degree): both grip sockets within 0.05 mm of the prop's own
grip points and of each other's 0.4 m span, palm and finger directions within 0.01 degree,
finger skin 0.4 mm outside the bar surface at its closest (never inside), socket axis within
1 degree of the bar axis (1.75 degrees before the handle keys were eased like the reach
keys). Palms: both palm sockets within 0.05 mm of the contact point, opposition and palm
direction within 0.01 degree. Render tests `two_hands_hold_one_rigid_handle_at_distinct_grips_while_it_moves`
(socket within 3 mm of the grip, +X within 15 degrees of the bar, palm within 20 degrees,
largest step per 1/48 s under 12 mm and 4 degrees) and `two_actors_meet_palm_to_palm_and_release`
(every skinned vertex of both hands and fingers within 4-5 mm of the shared contact plane on
its own side, i.e. touching without interpenetration; apart by 0.12 m at approach and release)
cover the solver without the MCP layer.

Limitations: the hands do not push or carry the prop physically; the handle follows its
explicit path and the actor its keys, so a path the arms cannot reach is refused rather than
moving the body (there is no spine, shoulder or step adaptation). The contact orientation is
exact only while the wrist stays within its 80 degree limit; beyond it the point is still met
and the orientation is limited. Finger poses are fixed per contact (the cylinder wrap or the
bind-pose open hand) and fingers do not adapt to the other hand or to the handle beyond the
canonical grasp; the open hand's palm plane is set by its most palmar vertex, which is often
a finger pad or the thenar pad, not the palm centre. Skin is measured with each vertex moved by
its blended bones, but there is no collision between hands, bodies or props. Only horizontal
cylindrical handles and flat palm contacts are covered (no wrapping around other shapes,
handshakes or interlaced fingers). Only bundled Mara (both hands on the bar, right hand palm)
and Elias (left hand palm) were measured; the bar was rendered with a stand-in mesh in tests.

## Garment, hair and pendant strands

Optional `strands` in a complete `luro_direct_3d` direction simulates hanging parts of a
character on its own bone chains: scarf tails, garment panel strips, hair strands and
pendants. Each strand is a chain of point masses on named bones (root to tip); the root joint
stays on the body, the rest is integrated at a fixed 240 Hz with exact bone lengths, a bend
limit away from the animated shape, damped inertia, gravity, wind with deterministic gusts,
optional soft `links` between strands and body capsules with a margin (`luro_core::strands`,
applied by `luro-render` `strands` in the shared body pose after `secondary`, so attachments on
a strand bone follow it). Every frame integrates a bounded window (0.75 to 3 s) that ends at
the frame time, so seeking, scrubbing, storyboards and exports at any fps give the same pose,
with no cache. Without `strands` scenes behave and serialize exactly as before.

- **Strand fields.** `bones` (1-8, parent to child, each bone in one strand), `preset`
  (`scarf`, `hair`, `pendant`, `panel`), and optional overrides: `mass` kg per point
  (0.001-5), `masses` one per bone (the point at the end of each bone; a leaf bone gets a
  virtual tip continuing its parent bone), `stiffness` Hz toward the animated shape (0-6),
  `damping` 1/s relative to the body (0.5-40), `drag` kg/s (0-5), `gravity` (0-3),
  `max_bend` degrees from the animated direction (1-175), `margin` m (0-0.1).
- **Track fields.** `links` `{a, b, stiffness}` keep the spacing of equal-index points of two
  strands (0-1); `colliders` `{from, to, radius}` are capsules between body bones (radius
  0.01-1 m); `wind` `{velocity:[x,y,z] m/s, gust 0-1, frequency 0.02-5 Hz}`; `iterations`
  1-8 (4).
- **Refused before anything is written:** unknown fields, bad numbers, missing bones,
  bones that are not parent to child, a strand hanging from another strand, a bone driven by
  both `secondary` chains and `strands`, a target that is not a unique actor.

On the five-joint scarf of `tools/cinema_scarf.py` (Scarf1 stays with the collar):

```json
"strands":[{"target":"Mara","strands":[{"bones":["Scarf2","Scarf3","Scarf4","Scarf5"],"preset":"scarf"}],
  "colliders":[{"from":"Spine","to":"Neck","radius":0.1}]}]
```

The comparison recipe is [strands-scarf.json](strands-scarf.json): Mara walks along +X with
yaw 90 through x -8.4, -7, -5.6, -5.6 at t = 0, 1, 2, 3 (y 0.85, Walk, Walk, Idle, Idle),
first with the baked clip motion only, then with the scarf strand, then on the 64-bone variant
with scarf, two linked hair strands and a pendant with a heavier charm. Generate the models
with Blender 5.3.1 into new empty folders outside the repository and copy the GLBs to
`<project>/assets/models/`:

```sh
blender --background --factory-startup --python-exit-code 1 --python tools/cinema_scarf.py -- <new empty folder>
blender --background --factory-startup --python-exit-code 1 --python tools/cinema_strands.py -- <new empty folder>
```

`tools/cinema_strands.py` imports `cinema_scarf.py` and the shipped generator unchanged and
writes a separate `mara_strands.glb`: the 53 original bones, Scarf1-5, HairL1-2 and HairR1-2
under Head and Pendant1-2 under Chest (64 joints, the renderer limit), weighted tubes and a
charm, every original clip and the Blink/Smile/JawOpen morphs, plus a small baked sway of the
new bones. It re-reads the GLB and fails on any missing bone, weight, clip, morph or a hanging
part closer than 4 mm to the torso in a clip. Generated media stays out of git.

Checked by tests (bounds asserted, not tuned per frame): render tests in `luro-render`
`strands` use the shipped Mara rig with the scarf (and hair and pendant) bones placed exactly
as the generators export them and the walk above, sampled at 24, 30 and 60 fps: drawn segment
lengths within 0.1 mm, capsule penetration under 1 mm, only strand bones move, the tail swings
forward after the stop and settles within 1 mm between 5.0 and 5.2 s, wind lifts it off the
back, shuffled seeks are bit-identical; the 64-bone layout keeps linked hair spacing within
1 cm. Core tests in `luro_core::strands` cover braking, a 90 degree turn, settling, light vs
heavy masses in wind, gusts, links and shuffled seeks at three frame rates. The MCP tests
`strands_preview_save_reload_and_validate` and `strand_example_requests_are_valid` cover
preview, save, reload and refusals.

Limitations: this is not cloth. There are no triangles, self collision, friction, twist or
strand-strand collision; links join only points of equal index. Only point joints are
tested against capsules, not whole segments. Inside each window the body is approximated by
the actor's root motion and the pose at the sampled frame, so limb swings of the clip itself
do not drive the strands (the baked clip motion of the strand bones still shows through the
spring). The animated shape is the rest equilibrium: gravity only adds the pendulum swing
away from it. A swing older than the window is forgotten (a 4 m/s dead stop leaves about
6 mm after 2.4 s). Rig units are assumed to be metres with unit scale. Cost grows with the
window and point count (up to 16 strands of 8 bones per actor). The GLB generator was not run
in this change; run it and check its printed clearances before use.

## Surface audit: coplanar faces of different materials (z-fighting risk)

Send `"surface_audit":true` with any `luro_direct_3d` request (review, preview or save) to add a
read-only `meta.surface_audit`. It never changes the track, the scene file or playback, and
without the flag the response is unchanged. Each distinct GLB used by scene entities is read
once, however many entities share it: bundled `builtin://` GLBs, and project models under
`assets/models/` resolved inside the project folder (or its `.lpak`) with the same checks as
the asset library (no absolute paths, `..`, symlinks or escapes). Only the GLB's embedded
binary chunk is read; nothing goes to the network.

Within one mesh, a pair of triangles of **different materials** is reported only when their
normals are within 2 degrees, every vertex of each lies within 0.05 % of the asset's bounding
diagonal of the other's plane (about 1 mm on a 2 m character), and the triangles, projected
onto one plane and clipped against each other, overlap by a positive area. Triangles that only
share a vertex or an edge, or lie on separate parallel planes, are not reported. Opposite-facing
faces count only when one of the materials is double-sided. Static meshes are read with their
node transforms; skinned meshes use their bind (rest) pose vertices.

```json
{"scene_path":"scenes/camp.lscene","surface_audit":true}
```

Abridged response for a coat whose sleeve end caps and cuff caps lie in one plane (shape of
the real output; names and numbers are illustrative):

```json
"surface_audit":{"findings":[{"code":"coplanar_material_overlap","mesh_uri":"assets/models/coat.glb",
  "entities":["Coat"],"materials":[{"index":4,"name":"Sleeve","double_sided":false},{"index":5,"name":"Cuff","double_sided":false}],
  "overlap_area":0.0105,"triangle_pairs":24,"regions":2,"max_plane_gap":0.0,"max_angle_deg":0.0,
  "plane_gap_tolerance":0.0003,"facing":"same","location_space":"asset: glTF bind/rest space in metres, entity transform not applied",
  "locations":[{"center":[-0.224,0.005,0.043],"min":[-0.267,0.005,0.0],"max":[-0.181,0.005,0.086],"normal":[0,-1,0],"overlap_area":0.00526,"triangle_pairs":12},
               {"center":[0.224,0.005,0.043],"min":[0.181,0.005,0.0],"max":[0.267,0.005,0.086],"normal":[0,-1,0],"overlap_area":0.00526,"triangle_pairs":12}],
  "reason":"Materials 4 (Sleeve) and 5 (Cuff) of assets/models/coat.glb have same-facing faces ...",
  "suggestion":"In the source model, move one of the two surfaces along its normal ..."}],
 "coverage":{"complete":true,"assets_audited":1,"assets_skipped":[],"not_glb":["builtin://cube"],
  "triangles":28,"degenerate_triangles":0,"pair_tests":96,"findings_total":1,"partial":[]},
 "thresholds":{"max_angle_deg":2.0,"plane_gap_ratio":0.0005,"max_pair_tests":4000000,"...":"..."},
 "limitations":"..."}
```

- **Findings** are one per mesh and material pair, largest overlap first (at most 32):
  `entities` that use the mesh, both `materials` (glTF index and name), `overlap_area` (sum
  of clipped triangle pairs, square asset units, metres for glTF), the largest gap and angle,
  and up to four `locations` (separate regions such as the left and right cuffs, with centre,
  bounds and normal in asset space), plus `reason` and `suggestion`.
- **Coverage** says what was not checked: `assets_skipped` (unsafe or missing paths, malformed
  or oversized GLBs, external or data-URI buffers, caps) with the reason, `not_glb` (built-in
  primitives, procedural meshes) and `partial` (triangles, grid entries, pair tests or findings
  past a cap, skipped primitives). `complete` is true only when nothing was skipped or capped.
- **Fix** in the source model: move one surface along its normal (a few millimetres; the
  regression coat was fixed by moving the sleeve end caps 18 mm), delete the hidden faces or
  merge them into one material, then export the GLB again and audit once more.

Covered by the render tests `surface_audit::tests` (coplanar caps found per side with the
expected area and centres, caps moved 18 mm apart, adjacent and vertex-touching triangles,
same material, crossing and tilted planes, gap, opposite faces, caps and determinism,
degenerate and non-finite triangles, malformed GLBs, path refusal and asset deduplication, and
the bundled skinned Mara within caps) and the MCP tests
`surface_audit_is_opt_in_and_preview_never_writes` and
`surface_audit_reviews_saved_scene_without_rewriting`, all on synthetic data.

Limitations: advisory and static. No animation, morphs, entity transforms or camera depth
precision are evaluated, so a reported overlap may never be visible and an animated overlap is
not found. Faces are compared only within one mesh asset and across distinct materials (not
between entities, between assets or within one material). Sparse or quantized positions,
non-triangle primitives and non-GLB formats are skipped and reported. The area can overcount
where faces of one material overlap each other. Work is capped (64 assets, 400,000 triangles
per asset, 1,000,000 per scene, 4,000,000 pair tests per asset) and reported as partial.
Real project GLBs were not part of the automated tests.

## Pose audit: forearms or hands buried in the torso

Send `pose_audit` with any `luro_direct_3d` request (review, preview or save) to add a
read-only `meta.pose_audit` (`luro-render` `pose_audit`). `true` uses the defaults; an object
selects actors and an interval. It never changes the track, the scene file or playback, and
without it the response is unchanged. Each selected actor's **final drawn pose** is sampled
every `step` seconds through the same shared body pose the renderer and exports use (clip and
crossfade, motion layers, footing and terrain, reach IK with grasp, pen and contacts, face,
secondary motion and strands); rigs and retargeted clips are loaded once per request.

The torso is two oriented ellipsoids built from rig landmarks: **abdomen** (hips joint to
chest joint) and **chest** (chest joint to neck joint), side axis across the upper-arm roots.
Their side and front-back semi-axes are measured once from the bind-pose vertices skinned
mostly to those torso bones (90th percentile, shrunk to 85 % so the core stays inside the
body); `clothing_margin` grows them for garments that are not part of the body mesh. Forearm
centre lines (from 40 % past the elbow to the wrist) and hand centre lines (wrist to an
estimated fingertip) are tested. Upper arms, shoulders and elbows are not, so arms hanging at
the sides and shoulder connections are not reported. Depth is a conservative lower bound of
the distance to the envelope surface; contacts shallower than `min_depth` or shorter than
`min_seconds` are ignored as grazing.

The real case: MaraA's right wrist was forced toward her left into the coat at 9-12 s. Review
the saved scene (replace the path):

```json
{"scene_path":"scenes/film.lscene","pose_audit":{"actors":["MaraA"],"start":8,"end":13}}
```

All options with their defaults: `{"actors":[],"start":0,"end":<duration>,"step":0.0667,
"clothing_margin":0,"min_depth":0.04,"min_seconds":0.2}` (`actors` empty means every actor and
acting target; up to 16; `step` 1/60-2 s; `clothing_margin` 0-0.15 m; `min_depth` 0.005-0.25 m;
`min_seconds` 0-5 s). Out-of-range values and unknown actors are refused. Abridged response
(shape of the real output; numbers illustrative):

```json
"pose_audit":{"interval":[8,13],"step":0.0667,
 "findings":[{"code":"limb_torso_intrusion","severity":"warning","actor":"MaraA","limb":"right_arm",
   "segment":"forearm","region":"chest","start":8.87,"end":12.13,"seconds":3.33,"peak_time":10.4,
   "peak_depth_m":0.066,"peak_point":[0.02,1.95,0.03],"reach_weight":1.0,
   "suggestion":"Fade the right arm reach weight to 0 over this interval, or move its target out in front of the torso (outside the coat) and set an elbow pole"}],
 "coverage":{"complete":true,"actors_audited":[{"actor":"MaraA","rig":"builtin://mara","samples":76,
   "arms":["left_arm","right_arm"],"regions":[{"name":"abdomen","anchor_bone":"Spine","half_extents_m":[0.1,0.12,0.08],"estimated":false},
   {"name":"chest","anchor_bone":"Chest","half_extents_m":[0.11,0.13,0.08],"estimated":false}]}],
   "skipped":[],"partial":[],"pose_evaluations":76},
 "thresholds":{"clothing_margin_m":0,"min_depth_m":0.04,"min_seconds":0.2,"severe_depth_m":0.08,"core_shrink":0.85,"extent_quantile":0.9},
 "limitations":"..."}
```

`severity` is `error` from 0.08 m deep. `reach_weight` is the blended weight of that arm's
reach keys at the peak (null without reach keys); a high weight points at a reach target
inside the body, a null or zero weight at the clip or a motion layer. The corrected take fades
the reach out (weight 0 on the 9 and 12 s keys) and reports no finding. `coverage.skipped`
lists actors without a drawn skinned rig or without hips, chest and neck bones (unsupported),
`coverage.partial` lists missing arm chains, a coarsened step or capped findings; `complete`
is true only when neither has entries.

Covered by the render tests `pose_audit_finds_right_wrist_buried_in_coat_and_clears_faded_reach`
(target measured from the drawn chest of bundled Mara, not hard-coded) and
`pose_audit_ignores_idle_arms_and_reports_unsupported_rigs`, and the MCP tests
`pose_audit_is_opt_in_and_preview_never_writes` (self-relative reach while MaraA walks) and
`pose_audit_reviews_saved_scene_without_rewriting`.

Limitations: an advisory self-intrusion check, not collision. Only the actor's own forearms and
hands against its own torso volumes are tested; legs, neck, head, other actors, props, worn
attachments and morphs are not. Ellipsoids approximate the body (a thin waist or a bulky coat
may be under- or over-estimated; use `clothing_margin` for separate garment meshes). Rigs with
fewer than 24 suitable torso vertices use landmark proportions and are marked `estimated`.
Hands resting on the chest stay below `min_depth` by design, and intrusions shorter than the
step can be missed. Work is bounded: 16 actors, 1800 samples per actor, 7200 poses per request
(a finer step is coarsened and reported), 64 findings. Only bundled Mara was measured.

## Preflight review before a video export

A reusable, read-only review combines the motion, surface and pose audits with timeline and
camera checks. Nothing is rendered or written. Use it in two ways:

- `luro_export_video` with `"preflight_only":true` returns only the report for the planned
  outputs (format, resolution or width/height and framing as for the real export): no render,
  no FFmpeg, no file or folder created. `preflight` without `preflight_only:true` is refused,
  so a preflight never combines silently with a render, and without either field the tool is
  unchanged.
- `luro_direct_3d` with `preflight` adds `meta.preflight` while reviewing, previewing or
  saving, for the request's `format` and `framing`.

```json
{"scene_path":"scenes/film.lscene","output_path":"renders/film.mp4","format":"both","framing":"auto",
 "preflight_only":true,
 "preflight":{"subjects":[{"target":"MaraA","start":8,"end":13},{"target":"Elias","times":[2.5,6],"part":"head"}],
   "step":0.5,"checks":["timeline","framing","motion","surface","pose"],
   "pose":{"actors":["MaraA"],"start":8,"end":13}}}
```

```json
{"scene_path":"scenes/film.lscene","format":"vertical","framing":"native",
 "preflight":{"subjects":[{"target":"MaraA","times":[1,9.5,11]}]}}
```

`"preflight":true` runs every check with defaults (framing is then skipped because no subject
is selected). Options: `subjects` (up to 8; `target` an existing entity; either `times`, up to
64, or `start`/`end` sampled every `step` seconds, 0.05-5, default 0.5, at most 120 samples per
subject; `part` `body` or `head`), `checks` (subset of `timeline`, `framing`, `motion`,
`surface`, `pose`; default all), `pose` (pose audit options).

- **timeline:** `timeline_gap` (warning) when the first camera key is after 0 s; `short_shot`
  (warning) for shots under 0.25 s between cuts. `details.timeline.shots` lists the shots.
- **framing:** at each sample the drawn head (eye level), chest and hips of the subject are
  projected with the exact export camera of every output aspect (authored keys and cuts,
  `auto`/`fit`/`native` framing, lens handheld). `subject_out_of_frame` (error: no point in
  frame), `head_out_of_frame` (warning, `body` only), `subject_occluded` (error: every framed
  point hidden by a static mesh, `evidence.occluder` names it) and `head_occluded` (warning).
  Consecutive samples merge into spans with `start`, `end`, `evidence.samples` and the aspect.
- **motion, surface, pose:** the findings of the three audits as warnings (pose keeps its own
  severity); their full reports are under `details`.

`status` is `issues` when any warning or error is found, `clean` only when none is found and
every requested check ran with complete coverage, and `incomplete` otherwise (for example
framing skipped for lack of subjects, unmodelled static meshes, partial surface or pose
coverage, a coarsened step or a subject without a rig). `coverage` lists `checks_run`,
`checks_skipped` with reasons, `checks_not_requested`, `partial`, `framing_samples` and the
`aspects`; checks you leave out are listed but do not make the status incomplete.

Covered by the MCP tests `preflight_reports_framing_and_occlusion_without_writing` (a
turned-away shot and a wall shot found per aspect at their exact spans, the clear first shot
not reported), `preflight_is_clean_only_with_complete_coverage` and
`export_preflight_only_returns_a_report_without_rendering_or_files`.

Limitations: points, not silhouettes: a hand, prop or the top of the hair can leave the frame
unreported, and depth of field, motion blur and exposure are not judged. Occluders are static
`builtin://` meshes only (exact `builtin://cube` boxes, renderer triangles for other built-ins);
other actors, worn attachments, project GLBs and terrain do not occlude and are listed as
partial coverage when present as static meshes. Subjects without a drawn rig are tested at
their root position only. Samples are discrete, so events between samples can be missed. The
motion, surface and pose checks keep their own limitations.

## Ground foot lock for walks and stops

In-place walk clips moved by actor keys slide when the clip's stride does not match the
root speed. Optional `footing` in a complete `luro_direct_3d` direction holds each foot on
the ground during the contact times you give. It is off unless sent and saved in the scene,
so game cutscenes, editor playback, storyboards and exports agree. Every pose is a pure
function of timeline time (seeking matches playback) and nothing calls a model or service.

This request is the MCP test `footing_walk_into_idle_preview_save_and_validate`: bundled
mara walks 2.8 m along +X (yaw 90) into Idle with a 0.24 s crossfade on a floor at y = 0.
Preview first, then save on a working copy with `preview:false`:

```json
{"scene_path":"scenes/walk.lscene","preview":true,"times":[1.0],
 "cameras":[{"time":0,"camera_pos":[-7,1.2,4.5],"camera_target":[-7,0.5,0],"fov_degrees":40},
            {"time":3,"camera_pos":[-5.6,1.2,4.5],"camera_target":[-5.6,0.5,0],"fov_degrees":40}],
 "actors":[{"target":"Mara","keys":[
   {"time":0,"position":[-8.4,0.85,0],"yaw":90,"clip":"Walk","speed":1},
   {"time":1,"position":[-7,0.85,0],"yaw":90,"clip":"Walk","speed":1},
   {"time":2,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1},
   {"time":3,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1}]}],
 "acting":[{"target":"Mara","crossfade":0.24}],
 "footing":[{"target":"Mara","ground":0,"plants":[
   {"limb":"right_leg","start":0,"end":0.0834},
   {"limb":"left_leg","start":0.4166,"end":0.5834},
   {"limb":"right_leg","start":0.9166,"end":1.0834},
   {"limb":"left_leg","start":1.4166,"end":1.5834},
   {"limb":"right_leg","start":1.9166,"end":3,"anchor":2.4}]}]}
```

- **Plants.** `limb` is `left_leg` or `right_leg`; the lock is complete from `start` to `end`
  and eases in before `start` and out after `end` over `blend` seconds (default 0.06). The
  ankle is held where the animated pose puts it at `anchor` (default: the middle of the plant,
  which splits the clip's own slide between plant and lift-off). The lowest sole point is
  fitted to `ground` for the animated foot orientation. `weight` scales the lock. Plants of
  one leg must increase and their blends may not overlap.
- **Timing is yours.** No gait phase is assumed for any model. The plants above are the
  contact frames measured on the rendered soles of bundled mara at 24 fps for this repro
  (right foot frames 0-2, 22-26, 46-50; left 10-14, 34-38). For another clip, speed or start
  time, find the frames where each sole touches the floor in a storyboard and use those.
  The last plant runs through the Idle crossfade; its anchor in the Idle part keeps the stop
  from sliding.
- **Knees and reach.** The leg is solved with the two-bone IK of `acting`: the knee pole comes
  from the animated bend, so it keeps its side, and the reach is soft-limited to 99.5 % of the
  leg (or the clip's own extension if straighter). Acting `reach` keys for a leg run after the
  lock and override it.

Measured on this repro (regression test `walk_into_idle_foot_lock_removes_stance_slide` in
`luro-render`), horizontal ankle slide and lowest/highest sole height over each contact:

| Foot, frames | Slide before | Sole before | Slide after | Sole after |
|---|---|---|---|---|
| left 10-14 | 0.147 m | -0.020..0.012 m | 0.0003 m | 0.000..0.001 m |
| left 34-38 | 0.147 m | -0.020..0.012 m | 0.0003 m | 0.000..0.001 m |
| right 0-2 | 0.072 m | -0.020..0.012 m | 0.0003 m | 0.000..0.002 m |
| right 22-26 | 0.147 m | -0.020..0.012 m | 0.0003 m | 0.000..0.001 m |
| right 46-50 (into Idle) | 0.185 m | -0.020..0.004 m | 0.0004 m | 0.000..0.003 m |

### Automatic contacts (`footing_auto`)

Instead of `footing`, send `footing_auto` to detect the plants from the posed animation.
This is the MCP test `footing_auto_detects_previews_saves_and_validates`; it is the request
above with the `footing` list replaced:

```json
"footing_auto":[{"target":"Mara","ground":0,"fps":24}]
```

- **How.** When the direction is previewed or saved, the shared body pose (clip, speed,
  crossfade, yaw, motion layers, acting) is sampled once per frame at `fps` without any foot
  lock. A sample is a contact when the lowest sole point is within `height` leg lengths
  (default 0.04) of that foot's lowest height relative to the actor root over the take and of
  `ground`, and the ankle does not outrun the body by more than `speed` leg lengths per
  second (default 2.5). Runs shorter than `min_contact` (0.08 s, two samples) are dropped.
  No gait phase, cycle length or bone-name table is assumed.
- **Result.** Each contact becomes an ordinary plant in `footing` (start and end on the
  sampled frames, anchor in the middle), so the saved scene plays identically in game
  cutscenes, editor, storyboards and exports, and nothing is detected at playback. Each
  plant's blend is the smoothest of whole-frame values from `blend` (0.06 s) up to 1 s that
  does not overlap its neighbours, judged by the predicted ankle acceleration.
- **Response.** `footing_detection` lists per actor the tolerances, peak uncorrected ankle
  acceleration, `warnings` (a foot that never rests on the ground) and `contacts` with
  `first_frame`, `last_frame`, `start`, `end`, `blend`, uncorrected `slide`, `sole_min`,
  `sole_max` and `predicted_peak`. Check them in a storyboard before saving.
- **Rules.** An actor may have `footing` or `footing_auto`, not both. Acting `reach` keys for
  a leg still override the lock. Unknown fields, bad numbers, repeated targets, rigs without
  leg chains or foot mesh, and actors without a clip are refused and nothing is written.

On this repro detection finds right frames 0-2, 22-26 and 46-72 (into Idle), left 10-14,
34-38 and 51-72 (Mara stands on both feet in Idle). Measured on the same frames as the table
above (render test `detected_walk_is_not_sharper_than_the_manual_recipe`): slide 0.0003 to
0.0004 m, soles 0.000 to 0.003 m above the floor, and the largest frame-to-frame ankle
acceleration stays at the clip's own 0.073 m per frame squared on both feet (the manual
recipe reaches 0.077 and 0.083).

Limitations: plant timing is detected only from the posed take; a foot that skims the floor
during a swing for two or more frames can be locked. On a 90 degree turn with a speed change
the contacts slide up to 0.24 m in the clip, the chosen blends grow to 0.35-0.52 s and the
foot is partly held during the start of the swing; peak acceleration rises by up to 6 %.
The sole estimate moves the foot's lowest bound vertices rigidly with the foot bone, so a
fully skinned sole can stay up to about 9 mm above the floor in Idle. The bundled humanoids
share one generated skeleton, so they are not a strong test of other rigs.

Limitations (both modes): without `terrain` (next section) the ground is one
flat height; there are never ray casts against scene meshes. Only the ankle position is locked: the foot
keeps its animated orientation, so heel-to-toe roll pivots about the ankle rather than the
toe. The hips are not lowered, so a target beyond the soft reach limit is left a little
short instead of straightening the knee. The plant and release blends slightly raise the
largest frame-to-frame ankle acceleration on this repro (left 0.073 to 0.077, right 0.073
to 0.083 m per frame squared); widen `blend` for softer transitions. The sole is estimated
from mesh vertices bound to the foot bone in the bind pose; feet without bound vertices are
rejected. Footing applies to directed actors with a clip during cinematic playback, not
free gameplay, and is paused while the animator previews a clip.

### Ramps, steps and weight transfer (`terrain`)

Optional `terrain` in a complete direction lists static support boxes and the actors whose
foot plants (from `footing` or `footing_auto`) adapt to them. Only the top face of a box
supports feet; at any X/Z the highest top, or the footing `ground` when higher or nothing
covers the point, wins. A tilted box is a ramp, level boxes are stair treads. It is off
unless sent, saved in the track, and evaluated from timeline time only.

This is the MCP test `terrain_recipe_previews_saves_reloads_and_validates` (it also adds
Elias walking on flat ground at z = -1.5). Mara walks up a ramp (0 to 0.2 m over x = -8.4 to
-7.0, 8.13 degrees), across a tread at 0.2 m, down a 0.1 m step to a tread at 0.1 m, and down
another 0.1 m to the floor at x = -6.07, then stops in Idle at x = -5.6. The static camera is
a side view. Preview first, then save on a working copy with `preview:false`:

```json
{"scene_path":"scenes/walk.lscene","preview":true,"times":[0.5,1.5],
 "cameras":[{"time":0,"camera_pos":[-7,0.8,5.5],"camera_target":[-7,0.45,0],"fov_degrees":40},
            {"time":3,"camera_pos":[-7,0.8,5.5],"camera_target":[-7,0.45,0],"fov_degrees":40}],
 "actors":[{"target":"Mara","keys":[
   {"time":0,"position":[-8.4,0.85,0],"yaw":90,"clip":"Walk","speed":1},
   {"time":1,"position":[-7,1.05,0],"yaw":90,"clip":"Walk","speed":1},
   {"time":2,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1},
   {"time":3,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1}]}],
 "acting":[{"target":"Mara","crossfade":0.24}],
 "footing_auto":[{"target":"Mara"}],
 "terrain":{"surfaces":[
   {"name":"ramp","center":[-7.685858,0.001005,0],"size":[1.414214,0.2,1.2],"roll":8.130102},
   {"name":"upper_tread","center":[-6.765,0.1,0],"size":[0.47,0.2,1.2]},
   {"name":"lower_tread","center":[-6.3,0.05,0],"size":[0.46,0.1,1.2]}],
   "actors":[{"target":"Mara"}]}}
```

The support boxes are data, not drawn meshes. For the side view render add matching visible
boxes with `luro_spawn_entity` (the builtin cube is 1 m and centred, so `scale` is the size):

```json
{"scene_path":"scenes/walk.lscene","name":"Ramp","mesh_uri":"builtin://cube","position":[-7.685858,0.001005,0],"rotation_deg":[0,0,8.130102],"scale":[1.414214,0.2,1.2]}
{"scene_path":"scenes/walk.lscene","name":"UpperTread","mesh_uri":"builtin://cube","position":[-6.765,0.1,0],"scale":[0.47,0.2,1.2]}
{"scene_path":"scenes/walk.lscene","name":"LowerTread","mesh_uri":"builtin://cube","position":[-6.3,0.05,0],"scale":[0.46,0.1,1.2]}
```

Spawn them before the direction (cameras replace the track, not entities).

- **Surfaces.** `center` and `size` (full extents, 0.001 to 1000 m) in world metres; `yaw`
  about world Y, then `pitch` about local X (positive lowers the local +Z end), then `roll`
  about local Z (positive raises the local +X end), each tilt within 40 degrees and the top
  at most 40 degrees from level. For a ramp of run `r` and rise `h` along +X use `roll` =
  atan(h/r), `size[0]` = sqrt(r² + h²), and move the centre from the top-face centre down by
  half the thickness along the tilted normal (-sin, cos, 0). Up to 64 surfaces, unique names.
- **Plants.** Each plant still holds the anchor ankle X/Z. Its height is the lowest that keeps
  every cached sole point on or above the support under that point, with the sole tilted
  onto the face under the ankle without turning its heading (`tilt`, 0 to 1, default 1).
- **Pelvis.** The hips (common parent of the thighs) lower only when a locked foot would be
  beyond 96 % of the leg or the clip's own extension, eased in over 2 cm (`lower`, default 1),
  and shift sideways toward the single stance foot by `transfer` (default 0.35) of half the
  hip width, eased over `transfer_blend` seconds (default 0.25) from the plant times; in double
  support the shift is zero.
- **Swing.** Every foot keeps a soft sole clearance of `clearance` metres (default 0.025) over
  the supports; the margin fades to zero as the plant weight reaches one, so a released foot
  lifts off smoothly and a swinging toe does not cut a riser or tread.
- **Root path.** The actor root still follows its keys exactly; nothing raises it. Give the
  keys the approximate grade height (here 0.85 m plus the support height under the root at
  each key). Between keys the root is interpolated linearly, so on the treads it is up to
  3.3 cm off the true grade; the plants, pelvis and clearance absorb it.
- **Detection.** With `terrain`, `footing_auto` compares each sole with the support under
  its ankle (within `height` leg lengths above it and not more than a quarter leg below)
  instead of the flat ground and the root-relative low, and the `speed` margin becomes an
  absolute world speed (a stance foot is still), so a swing dipping into a raised tread and
  airborne feet are not locked. `sole_min` and `sole_max` are then relative to the support.
- **Rules.** Terrain actors must be actors of the track with plants; acting `reach` keys for a
  leg still override the adapted lock; the final pose drives attachments. Steep or empty
  boxes, duplicate names, unknown fields or actors, out-of-range settings and terrain without
  plants are refused and nothing is written.

Measured with `footing_auto` defaults on this recipe and the reverse path (up the steps, down
the ramp) by the render test `ramp_and_steps_fit_soles_without_clipping_or_pops`. Clearance is
the lowest foot vertex above the support under it, pitch error the heel-to-toe sole pitch
minus the surface pitch along the heading (the Walk clip itself is 3.72 degrees off level on
flat ground), drift the horizontal ankle travel over each locked contact:

| Take | Clearance on contacts | Pitch error | Drift | Lowest clearance, all frames | Peak ankle accel. L/R | Peak hips accel. |
|---|---|---|---|---|---|---|
| flat floor (reference) | 0.000..0.010 m | <= 3.72 deg | <= 0.0004 m | 0.000 m | 0.073 / 0.073 | 0.059 |
| ramp up, steps down | -0.0006..0.010 m | <= 4.47 deg | <= 0.0038 m | -0.0006 m | 0.076 / 0.074 | 0.061 |
| steps up, ramp down | -0.0008..0.010 m | <= 4.58 deg | <= 0.0031 m | -0.0008 m | 0.077 / 0.070 | 0.061 |
| ramp up, flat lock (no terrain adaptation) | -0.074..0.013 m | 11.85 deg | 0.063 m | -0.074 m | 0.106 / 0.140 | 0.061 |

Accelerations are metres per frame squared at 24 fps. On the ramp stance the sole pitch error
is 2.57 degrees with `tilt:1` and 10.70 with `tilt:0`. Compared with the same plants without
adaptation the pelvis lowers by up to 0.042 m going up and 0.069 m going down, and moves up
to 0.033 m sideways toward the stance foot. Leg extension stays at the clip's 0.9964.

Limitations: supports are static boxes only (no meshes, height fields or moving platforms) and
are not collision for other bones, props or cameras. The sole is tilted to the face under the
ankle; a sole straddling a step edge rests on the higher tread and the rest of the foot may
hover. The pelvis drop is vertical and the shift lateral; there is no spine, arm or
centre-of-mass balance and no change of stride, so steep grades or tall steps (more than about
a fifth of the leg) need keys and clips that already climb. The root is never moved, so
vertical grade follows only the keys. Detection on terrain no longer adds the body speed to the
margin, so a foot dragged faster than `speed` leg lengths per second by a braking crossfade is
not locked. Only the bundled humanoids (one shared skeleton) were measured. This is cinematic
posing for directed actors, not a gameplay character controller.

## Editing cinema in the editor: renames, deletions and plant baking

Cinematic data refers to scene entities by name: actor poses, `acting` (and the
`relative_to` of reach, pole and gaze anchors), `footing`, `secondary`, `strands`, `facial`,
`terrain` actors and worn items (`attachments`, both the item and its carrier). The editor
keeps those references consistent through the shared, pure `luro_core::cinema_refs` and
`luro_editor::cinema_edit`. Every successful edit is one undo step (Ctrl+Z / redo); a refused
edit changes nothing, records nothing and explains what to do. Scenes without cinema data
behave exactly as before.

- **Rename (Inspector header).** If cinema does not use the entity's name, the name field
  edits live as before. If it does, the field is buffered: type the new name and press Enter
  or **Aplicar nombre / Apply name**. All references move at once. It is refused when the new
  name is empty, already borne by another entity or already referred to by cinema data (it
  would capture that data), or when several entities share the old name (give them unique
  names first). A live edit that would give a second entity a name cinema uses is reverted.
- **Delete (Del, Inspector **Eliminar**).** Entities without cinema data are deleted at once.
  Entities that own layers (their poses, acting, footing, secondary, strands, facial,
  terrain entry, their worn-item record) open **Eliminar con capas de cine / Delete with
  cinema layers**, listing what goes with them; confirm or cancel. Deletion is refused while
  a remaining entity depends on a deleted one: an item still worn by a deleted carrier, or a
  reach, pole or gaze anchor of another actor that follows it. Delete or detach those first,
  or select their owners too. Deleting one of several entities that share a name leaves the
  references to the others. Camera keys, cuts, effects, takes and other actors are never
  touched.
- **Last pose (Animator, Cine y video, actor pose list).** **Quitar / Remove** on a pose is
  undoable. The last pose of an actor that still has other layers is kept, with a refusal
  that points to **Quitar actor y sus capas / Remove actor and its layers** in the Cinema
  panel. An actor that only had poses leaves the track with its last pose, as before.
- **Cinema panel (Animator, Cine y video, below the effects).** **Cine: capas de actores /
  Cinema: actor layers** lists for each directed actor the counts of poses, reach, gaze, face,
  viseme and motion keys, plants, and whether it has secondary motion, strands, a facial
  layer or terrain adaptation. It lists worn items with carrier and bone and flags missing
  entities. **Previsualizar en el cursor / Preview at cursor** sets the cinematic cursor at
  the timeline time, so the viewport shows the renderer's shared pose (attachments
  included); **Salir de la previsualización / Exit preview** clears it. **Detectar apoyos de
  pies / Detect foot plants** runs the same detection as MCP `footing_auto` once
  (`luro_render::footing::detect_in_scene`, at the chosen samples per second) and stores
  ordinary plants; the timeline is validated before and after. An actor with plants offers
  **Reemplazar apoyos de pies / Replace foot plants**, which asks for confirmation and keeps
  the existing ground height. Removing an actor with its layers also asks for confirmation.
  The panel's language selector switches its copy between Spanish (default) and English.

The editor bake is equivalent to this MCP request on a working copy (the actor must already
have poses; an actor with manual `footing` is refused by MCP, so send the complete direction
without its old `footing` entry to replace plants):

```json
{"scene_path":"scenes/walk.lscene","preview":true,"times":[1.0],
 "cameras":[{"time":0,"camera_pos":[-7,1.2,4.5],"camera_target":[-7,0.5,0],"fov_degrees":40},
            {"time":3,"camera_pos":[-5.6,1.2,4.5],"camera_target":[-5.6,0.5,0],"fov_degrees":40}],
 "actors":[{"target":"Mara","keys":[
   {"time":0,"position":[-8.4,0.85,0],"yaw":90,"clip":"Walk","speed":1},
   {"time":1,"position":[-7,0.85,0],"yaw":90,"clip":"Walk","speed":1},
   {"time":2,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1},
   {"time":3,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1}]}],
 "footing_auto":[{"target":"Mara","ground":0,"fps":24}]}
```

To rename an actor over MCP, there is no rename tool: send the complete direction again with
every `target`, `relative_to` and terrain actor renamed, and rename the entity and its
`attachments` in the editor, which does all of that atomically.

Checked by tests: `luro_core::cinema_refs` (references of every layer, atomic rename and
round trip, refusals, delete planning, last-pose guard, legacy scenes serialize unchanged)
and `luro_editor::cinema_edit` (undo and redo of rename, delete and actor removal through the
existing snapshot stack, refusals record nothing, plain and no-cinema deletes unchanged, the
resulting timelines pass `luro_render::movie::validate`, the editor bake equals
`detect_in_scene` and replacing it is deterministic), plus `luro_editor::cinema_i18n` (every
key and refusal has Spanish and English text).

Limitations: references are by name only; the guard covers the Inspector, Del and the
timeline pose list, not edits that replace the whole scene or track (Live-Link reloads, MCP
`luro_direct_3d` with cameras, text editors), which are validated by their own paths. Detected
plant errors come from the shared engine in English. Deleting a parent does not delete or
check its child entities (unchanged behavior). Production edits (`luro.edit`) refer to scene
files, not entities, and are not updated. The language choice of the Cinema panel is not
saved between sessions, and the rest of the editor copy is not localized yet.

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

## Secondary motion, cinematic lighting and the automatic director

Three optional inputs of `luro_direct_3d`, all off unless sent. They compile to ordinary
track fields (`secondary`, `lighting`, camera keys, cuts, subtitles and focus keys), so game
cutscenes, editor playback, storyboards and video export share them. Nothing calls a model or
service at playback and no audio is generated. Omit them and scenes render and serialize
exactly as before.

This request is checked by the MCP test suite with entities `Mara` (`builtin://mara`) and
`Elias` (`builtin://elias`). Preview first, then save on a working copy with `preview:false`:

```json
{"scene_path":"scenes/director.lscene","preview":true,"times":[3],
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[-1,0.85,0],"clip":"Idle"},{"time":8,"position":[-1,0.85,2],"clip":"Idle"}]},
           {"target":"Elias","keys":[{"time":0,"position":[1,0.85,0]},{"time":8,"position":[1,0.85,2]}]}],
 "director":{"duration":8,"min_shot":1.5,"cues":[
     {"time":1.5,"speaker":"Mara","text":"Hola"},
     {"time":3.5,"speaker":"Elias","emotion":"fear"},
     {"time":5.5,"speaker":"Narrator","duration":2,"text":"Later"}],
   "blockers":[{"center":[0,1,-3],"radius":0.4,"height":3,"name":"pillar"}]},
 "secondary":[{"target":"Mara","chains":[{"bones":["UpperArm.L","Forearm.L"]}],
   "colliders":[{"from":"Hips","to":"Head","radius":0.12}],"breathing":{},"idle":{"seed":2}}],
 "lighting":{"look":"suspense","rig":{"subject":"Mara"},"fog":{"density":0.04},"shadow_softness":0.5}}
```

The response adds `director` with `shots` (start, kind, subject, note), `skipped` cues with
the reason and `warnings` for framing failures. Here the cuts are `[1.5, 3.5, 5.5]`.

- **Secondary motion.** Each chain lists bone names parent to child (hair, coat tails,
  straps). It swings like a damped pendulum against the actor's root acceleration and
  turning in its own frame (`frequency` Hz, `damping` ratio, `inertia`, `max_angle`). The
  spring is integrated over a fixed window ending at the sampled time, so seeking, scrubbing
  and exports match continuous playback. `colliders` are capsules between two bones that
  chain joints are pushed out of. `breathing` (`rate` per minute, `depth`) pitches spine and
  chest with a neck counter-rotation; `idle` adds a slow seeded sway of hips, spine and head.
  The bundled humanoids have no hair or cloth bones; use project GLBs that have them (the
  example uses the arm as a stand-in strap).
- **Lighting.** `look` is `neutral`, `horror`, `suspense`, `action` or `drama`. It grades the
  image through a 16³ LUT in the post-process shader (`grade_strength`, or a custom `grade`
  with lift, gamma, gain, saturation, temperature and split tints) and colors the rig. `rig`
  places key, fill (ratio of key) and rim spot lights around `subject`, relative to the camera,
  following its actor track. `fog` adds depth extinction (`density` per metre, `color`) and
  radial light shafts toward the sun through open sky (`shafts`). `shadow_softness` widens the
  shadow filter up to four times. A neutral look without rig or fog renders the legacy image.
- **Director.** Cues have `time` plus `speaker` (an actor or `Narrator`), optional `actor`,
  `action` (`fight run enter exit gesture`, a wide action shot), `emotion` (`fear`, `anger` and
  `shock` give a close single; `tense`, `joy`, `sad` tighten the over-shoulder), `text`
  (subtitle) and `duration`. The camera stays on one side of the line between the `axis` actors
  (default: first two) even while they move; follow keys every 0.5 s keep moving subjects
  framed. No cut happens sooner than `min_shot`, within `min_shot` of the end, during a
  narration with a duration, or to the same framing. Each shot tries alternative angles when a
  `blocker` (vertical capsule or sphere) or another actor hides the subject, falls back to the
  wide shot, and otherwise keeps the current shot with a warning. Every key is checked for line
  crossing, blocked views, cameras closer than 0.6 m and wide-shot actors out of frame.

Limitations: secondary chains react to root motion, not to the body clip's own limb motion,
and collisions only test chain joints against capsules (no self-collision or cloth). The rig
lights do not cast extra shadows; only the sun does. Fog is uniform in height and shafts need
open sky behind the scene. Blockers are explicit; scene meshes are not ray-cast. Emotion only
changes shot size (use `acting` for faces). Framing checks assume a 16:9 frame; check vertical
exports in the storyboard.

## Reusable asset library: characters, wearables, variants and sets

A project keeps reusable assets as one JSON manifest per asset in
`<project>/assets/library/<id>.json` (schema `luro.asset/1`, id equal to the file name). The
`luro_library_3d` tool reads them with four extra operations: `assets_list` (`query`, `kind`),
`assets_get` (`id`), `assets_validate` and `assets_apply`. Existing operations (`search`,
`recipe`, `save`, `install`) are unchanged. The complete, tested example is
[asset-library.json](asset-library.json); it uses only original assets shipped with Luro.

| kind | Fields | Result of `assets_apply` |
|---|---|---|
| `character` | `mesh`, optional `variants` (`id`, `age`: child, teen, adult, elder; `height` 0.5-1.5; `build` 0.6-1.6) | One entity named `name`, scaled by the variant, plus each `wear` item. `as_player:true` dresses the existing third-person Player instead. |
| `wearable`, `accessory` | `mesh`, `attach` (`bone`, `offset` m, `rotation_degrees` [yaw, pitch, roll], `scale`) | Entity `<actor>.<id>` that follows the bone of `actor`. |
| `environment_set` | `pieces` (`mesh`, `name`, `position`, `yaw`, `scale`, `color`) | Entities `<name>.<piece>` placed around `position` and `yaw`. |

Meshes are `builtin://<library id>` or a project model under `assets/models/*.glb`.
Scenes are `scenes/*.lscene` inside the project. Paths must be relative with forward
slashes; absolute paths, drive letters, `.`/`..` components and symlinks are refused, the
resolved file must stay inside the project, and manifests above 64 KiB or more than 512
files are rejected. Nothing outside `project_dir` is read.

```json
{"op":"assets_validate","project_dir":"my-film"}
{"op":"assets_apply","project_dir":"my-film","id":"night_camp","scene":"scenes/camp.lscene","name":"Camp","position":[0,0,-3],"preview":true}
{"op":"assets_apply","project_dir":"my-film","id":"mara_family","scene":"scenes/camp.lscene","name":"Mara","variant":"elder","position":[-1,0.85,0],"yaw":20,"wear":["hand_lantern","back_banner"]}
{"op":"assets_apply","project_dir":"my-game","id":"elias","scene":"scenes/main.lscene","as_player":true,"wear":["hand_lantern"]}
```

`assets_validate` loads every mesh, reports invalid files with their path, and lists for each
wearable the library characters whose skeleton has its bone (`compatible`). `assets_apply`
checks names, variants and bones before writing; a failing request leaves the scene
untouched and `preview:true` never saves. Worn items are stored in the optional scene field
`attachments` (omitted when empty, so other scenes serialize exactly as before). The shared
renderer places them every frame on the carrier's **final drawn bone**, computed by the same
function that skins the character: the directed clip with its crossfade in cutscenes,
storyboards and exports (the Player state in game play, the idle loop of a bundled character
otherwise), then, during cinematic playback, imported motion layers, acting IK, grip and gaze,
speech performance, face shapes and secondary motion. Each stage runs once, so a lantern in
`Hand.R` stays in the hand while acting raises it. `luro_direct_3d` validates them with the film.

Raise the lantern worn by `Mara` (from the `assets_apply` example above) with acting IK.
This request has the same shape as the render test `attachments_follow_the_final_acted_pose`;
preview it, then save on a working copy with `preview:false`:

```json
{"scene_path":"scenes/camp.lscene","preview":true,"times":[0.5,1.1,1.6],
 "cameras":[{"time":0,"camera_pos":[-1,1.6,3],"camera_target":[-1,1.2,0],"fov_degrees":40},
            {"time":3,"camera_pos":[-0.5,1.6,3],"camera_target":[-1,1.2,0],"fov_degrees":40}],
 "actors":[{"target":"Mara","keys":[{"time":0,"position":[-1,0.85,0],"clip":"Idle"},{"time":1,"position":[-1,0.85,0],"clip":"Walk"}]}],
 "acting":[{"target":"Mara","crossfade":0.4,
   "reach":[{"time":0,"limb":"right_arm","target":{"position":[-1.2,1.75,0.2]},"grip":0.6}],
   "gaze":[{"time":0,"target":{"position":[-1.2,1.85,0.2]}}]}],
 "secondary":[{"target":"Mara","breathing":{},"idle":{"seed":3}}]}
``` Reuse the same
manifests in any game or film project by copying `assets/library` (and any referenced
`assets/models` files).

Limitations: the bundled original meshes have no clothing, so the examples carry props
(lantern, banner). Attachments follow the final bone pose, including acting and secondary
motion, but are rigid: morph targets do not move them, and there is no cloth, skinning to the
wearer or collision. Acting and secondary motion exist only during cinematic playback, so in
free game play and while the animator previews a clip, items follow the plain body pose like
the character does. A carrier that is itself attached to another actor is posed from its own
scene or actor-track transform (no attachment chains). A non-skinned carrier, a 2D scene or
the thumbnail studio uses the bind pose. Variants scale the whole
mesh (non-uniform for `build`) and worn items inherit that scale; they do not change bone
lengths or faces. Environment sets are flat lists placed once (no live prefab link). Physics
and gameplay scripts see the bind-pose placement stored in the entity transform.

## Handle grasp and hand-held props

An arm reach key may carry an optional `grasp` object. Without it the scalar `grip` works
exactly as before; with it the fingers wrap a horizontal cylindrical handle and the legacy
grip fades out. The tested example is [lantern-grip.json](lantern-grip.json): it applies
Mara, seats a storm lantern in her right palm and directs a grasp on both hands.

```json
{"time":1,"limb":"right_arm","target":{"position":[-0.23,0.16,0.25],"relative_to":"Mara"},
 "grasp":{"radius":0.011,"amount":1,"thumb":1,"upright":true,"wrist":[0,0,0]}}
```

- **Socket.** For each hand the renderer derives a canonical socket from the bind pose: the
  origin on the handle axis inside the curled fingers, 12 mm past the knuckles and one
  handle radius plus 15 mm out of the palm, `+X` along the knuckles, `+Y` toward the wrist
  (up while the arm hangs) and `+Z` out of the palm. It is centred between the index and
  little knuckles.
- **Fingers.** Index, middle, ring and little curl joint by joint until each phalanx touches
  the cylinder (radius plus 9.5 mm to the finger centreline), so each digit gets its own
  angles from its own lengths (capped at 92, 109 and 80 degrees). The thumb curls and swings
  over the front of the wrapped fingers, opposite the knuckles. `amount` closes the fingers
  and `thumb` the thumb (0 keeps the animated digits). Curls are absolute targets blended
  with the animated fingers, so clips, crossfades and motion layers stay underneath.
- **Wrist.** `upright:true` turns the hand about the wrist joint so the socket `+Y` points
  to world up, which keeps a hanging lantern upright while the arm moves. `wrist` adds
  `[yaw, pitch, roll]` degrees about the socket Y, X and Z axes (each within 90). The IK
  wrist position is unchanged; only the hand orientation moves, so the prop is aimed by the
  gesture rather than welded to the forearm. The grasp bends the wrist at most 80 degrees
  from straight (never more than the animation already did).
- **Blending.** Keys interpolate radius, amount, thumb, wrist and upright with smoothstep;
  a neighbouring key without `grasp` fades the whole grasp in or out. Both hands work.
  Validation rejects grasps on legs, radius outside 0.004 to 0.05 m, `amount` or `thumb`
  outside 0 to 1, wrist angles beyond 90, non-finite numbers and unknown fields.

Seat a held model in the same socket with `grip_socket:true` on `assets_apply`. The offset
and rotation are solved from the actor's rig and replace the manifest values; the model
origin must be the handle centre with `+X` along the handle and `+Y` up.

```json
{"op":"assets_apply","project_dir":"my-film","id":"storm_lantern","scene":"scenes/camp.lscene","actor":"Mara","grip_socket":true,"grip_radius":0.011}
```

For the bundled Mara the result equals this manifest `attach`, usable without `grip_socket`:

```json
"attach":{"bone":"Hand.R","offset":[0.0268,0.0861,0.0062],"rotation_degrees":[76.10,8.39,177.93],"scale":1}
```

`tools/cinema_lantern.py` builds an original storm lantern that follows this contract
(grip along X from -0.09 to 0.09 m, radius 0.011 m, origin at its centre, body below, foot
at -0.32 m, one bone with an `Idle` sway). Generate it into the project, not into git:

    blender --background --factory-startup --python-exit-code 1 --python tools/cinema_lantern.py -- my-film/assets/models/storm_lantern.glb

Limitations: the socket assumes a horizontal handle across the palm (lantern bails, bags,
buckets); pinch grips, vertical poles and two-handed holds are not modelled. Contact is
solved in each finger's curl plane against an infinite cylinder, without finger spread, mesh
collision or soft-tissue deformation. Hands need three-joint index, middle, ring, little and
thumb chains named like the LuRo humanoids or Mixamo; `check_acting` reports missing ones.
The attached prop is rigid on the hand bone, so its own Idle sway is the only swing; there
is no pendulum physics. An upright hold needs the forearm pointing down or forward-down:
a level forearm needs more than the 80 degree wrist range and the lantern then tilts.

## Production pipeline: multi-shot edit, existing mix, QA and interchange

`luro_export_video` keeps its single-scene export. When the request has `op`, it assembles
saved films into a deterministic multi-shot program instead. Ops: `assemble` (QA and
interchange JSON, optionally written to a new `interchange_path`), `preview` (1-6 program
`times`, composited like the export), `export` (new MP4 files) and `analyze_mix`. Pass the
edit inline as `edit` or as a project-relative `edit_path`. The tested example is
[edit.json](edit.json); it directs the scene built by the asset example, then cuts it.

```json
{"title":"Night camp","fps":24,
 "shots":[{"scene":"scenes/camp.lscene","in":0,"out":4,"label":"wide","transition":{"kind":"dip_to_black","duration":0.5}},
          {"scene":"scenes/camp.lscene","in":3.5,"out":7,"transition":{"kind":"crossfade","duration":0.5}},
          {"scene":"scenes/camp.lscene","in":7,"out":10,"transition":{"kind":"dip_to_black","duration":0.5}}],
 "mix":{"path":"audio/mix.wav","offset":0}}
```

```json
{"op":"assemble","project_dir":"my-film","edit_path":"edits/night_camp.json","interchange_path":"edits/night_camp.interchange.json"}
{"op":"preview","project_dir":"my-film","edit_path":"edits/night_camp.json","times":[1,3.6,7.2],"format":"horizontal","framing":"native"}
{"op":"analyze_mix","project_dir":"my-film","path":"audio/mix.wav"}
{"op":"export","project_dir":"my-film","edit_path":"edits/night_camp.json","output_path":"exports/night_camp.mp4","format":"both","resolution":720,"framing":"native"}
```

- **Timing.** Each shot plays `[in, out)` of its track's timeline, rounded to whole frames at
  `fps` (1-60). A `crossfade` overlaps the previous shot's last frames with this shot's first
  ones, so the program is shorter by its length; `dip_to_black` fades out the previous shot for
  the first half and fades this one in for the second half; on the first shot it fades in from
  black. Transitions last up to 2 s and must fit both shots. Cuts have duration 0. Up to 256
  shots and one hour. The same edit always gives the same frames, events and interchange.
- **Events.** Dialogue (score lines and subtitle changes from camera keys, including director
  cues), action (clip changes of actor keys and the clip active at each in point), effects and
  transitions are mapped to program frames and `HH:MM:SS:FF` timecode.
- **Mix.** `mix.path` is your own existing PCM WAV (integer 8/16/24/32-bit, 1-8 channels,
  8-192 kHz, at most 1 GiB) inside the project; `offset` places its start on the program
  (negative skips its beginning). It is only analysed (duration, peak, RMS, clipped samples,
  silences below -50 dBFS lasting 0.5 s) and muxed by FFmpeg as AAC, cut to the picture. Without
  `mix` the export has no audio track. Score voices, music, ambience and effects of the source
  scenes are not mixed in this mode, and no audio is generated or altered.
- **QA.** `trim_exceeds_source` and `missing_source` are errors and block export. Warnings:
  `empty_frame`, `camera_clearance` (camera within 0.6 m of an actor), `interpenetration`
  (actor origins within 0.35 m), `position_jump` (over 0.5 m across a cut of the same scene),
  `screen_direction` (two actors swap screen sides across a cut), `mix_starts_late`,
  `mix_ends_early`, `clipping`, `dialogue_in_silence`. Info: `speaker_off_screen`,
  `repeated_action`, `mix_head_skipped`, `mix_trimmed`, `long_silence`.
- **Interchange.** `format: "luro.edit"`, `version: 1`, `fps`, `frames`, `duration`,
  `timecode_out`, `shots` (scene, source in/out, record in/out in seconds, frames and
  timecode, transition and its frames), `events`, `audio` (path, offset, duration, rate,
  channels, bits) and `issues`. Every path is project-relative, so the file travels with the
  project to an external editor or a custom conform script. Output files are never
  overwritten and must go to an existing project folder.

Limitations: transitions are composited in 8-bit display space (no linear-light dissolve) and
only cut, crossfade and dip to black exist. QA uses actor origins and the 16:9 camera; it does
not ray-cast meshes, so occlusion, ground contact and hand contacts are not detected, and
vertical crops are not checked. Continuity checks only compare consecutive shots from the
same scene. There is no EDL, AAF, OTIO or XML writer; the interchange is JSON only. Export needs
FFmpeg with libx264 and AAC and is not exercised by the automated tests.

## Combined workflow for camera moves to final cut

1. **Cast and sets.** Put manifests in `assets/library`, run `assets_validate`, then
   `assets_apply` characters (variants, worn props) and environment sets into a scene.
2. **Block and shoot.** Direct each scene with `luro_direct_3d`: `camera_move` or cameras,
   `lens` focus and handheld, `dialogue` or `director` coverage, `acting`, `lipsync`,
   `secondary` and `lighting`. Preview with `times`, then save with `preview:false`.
3. **Sound (optional, local).** Use `luro_score_3d` for baked scene audio in single-scene
   exports, or prepare your own final mix outside Luro as a PCM WAV.
4. **Cut.** Write an edit of trimmed shots, `assemble` it, read `issues`, adjust blocking or
   trims, and `preview` the transitions.
5. **Deliver.** `export` the program with the mix, and hand the interchange JSON, the edit
   and the project scenes to post-production.
