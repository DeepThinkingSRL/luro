# Cinema Studio

Open luro.toml in the editor. Each scene can also be inspected with luro_direct_3d by passing
its scene_path and times, without editing the saved track. For the authored framing use native
landscape and export at 24 fps. No audio or account is required.

- scenes/cast.lscene: nine seconds, three original built-in humanoids. Check times 1, 4 and 7.
  Uses a camera rail, hard cuts and gentle handheld motion. The same character URIs work with
  luro_set_character_3d or luro_place_model_3d in a game project.
- scenes/contact.lscene: six seconds of a door contact. The StopDoor animation has a baked
  forearm constraint synchronized to the moving panel. This example is not a runtime IK solver.
- scenes/arrival.lscene: six seconds of two actors, with cuts at 1.25 and 3.25 seconds.
  Iris and StopDoor are project variants of the original LuRo library characters.

For game projects use the existing Player entity as the actor target and enable autoplay on
the track to play on entry. Use a working copy before replacing direction. Regular gameplay
does not require cinematic controls.
