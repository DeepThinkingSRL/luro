# Luro Engine — Plan Maestro v3.0
## De Motor v2.0 Completo a Estudio AAA de Producción, Terreno Pintable, Combate Next-Gen & Hardware Real

> **Creado:** 2026-12-07  
> **Estado verificado:** `13 crates Rust` · `82/82 tests en verde` · `0 warnings` · **PLANES v1.0, v2.0 y v3.0 COMPLETADOS AL 100% (4/4 Sprints v3.0 ✅)**.

---

## 1. Visión v3.0: De "Funciona Todo" a "Calidad Visual, Tacto y Producción AAA"

Con v1.0 y v2.0 ya tenemos los 13 pilares arquitectónicos funcionando (`wgpu` GGX PBR + CSM + HDRI + Live ShaderGraph + GPU HUD, Rapier 2D/3D + HeightField, Blueprints → Luau, `luro-net` Co-Op UDP, Cross-Fade + Foot IK + Cinemáticas, WebGPU/WASM + Steam/Android/iOS).  
El salto **v3.0** se enfoca en **calidad de acabados, herramientas de artista y profundidad de juego/hardware real**:

---

## 2. Roadmap Ejecutable v3.0 (4 Sprints)

### Sprint v3.1 — Calidad Visual UE5, Terreno Splatmap Pintable, Depth of Field & Cero Glifos Rotos ✅ COMPLETADO
- [x] **Limpieza Total de Tipografía UE5 (0 emojis sueltos):** eliminados los 45 emojis residuales en `crates/luro-editor/src/` y `panels/*.rs` (verificado `Count = 0`).
- [x] **Brocha Splatmap de 4 Capas en Terreno (`Pasto` / `Camino de Tierra` / `Piedra` / `Nieve`):**
  - Persistencia en `.lscene` mediante `TerrainHeightData.splat_weights` (`#[serde(default)]`, 100% retrocompatible) restaurada en `luro-editor` y `luro-runtime`.
  - Pintura interactiva en tiempo real sobre el Viewport 3D (`TerrainBrush::PaintGrass/PaintDirt/PaintStone/PaintSnow` + anillo de brocha coloreado por capa + botón `Limpiar Pintura`).
- [x] **Depth of Field (DOF) Cinematográfico en Post-Procesado:** bokeh rotado 8-tap guiado por Depth Buffer (`dof_strength`, `dof_focus_distance`, `dof_focus_range` en `PostProcessSettings` y `fs_composite`) con sliders en vivo en `Sky/AA`, desactivado automáticamente en `LowMobile`.
- [x] **Shader de Agua 3D Mejorado:** olas multi-direccionales con micro-ondas de ruido, cáusticas submarinas animadas, absorción por ángulo/profundidad, reflejo Fresnel del cielo/HDRI, espuma orgánica e integración con niebla de horizonte.

### Sprint v3.2 — Combate & Física Next-Gen ("AAA Game Feel") ✅ COMPLETADO
- [x] **Combo Melee de 3 Golpes (`1.0x -> 1.25x -> 1.75x Finisher`) + Escudo / Parry Perfecto (`V` / `RMB` / `L1`):** ventana de parry de `0.28s` que anula 100% del daño (incluyendo Nova del Jefe), dispara `ProceduralSfxPreset::ShieldParry` y aturde al atacante durante `2.2s`; escudo sostenido mitiga 70% del daño.
- [x] **Target Lock-On de Cámara (`Tab` / `R3`):** fija el enemigo o Jefe más cercano (`<=22m`), enfoca la cámara suavemente entre héroe y objetivo en Editor y Standalone, y dibuja retícula diamante 3D proyectada en vivo (`viewport.rs` + `hud_renderer.rs`).
- [x] **Destrucción Física por Fragmentos (`DebrisFragment`):** cajas destructibles estallan en 5 astillas físicas 3D con gravedad, rebote sobre el terreno, giro, sonido `CrateBreak` y auto-limpieza, verificado con tests deterministas en `luro-stdlib`.

### Sprint v3.3 — Multiplayer Co-Op v2 (Descubrimiento LAN + Enemigos & Proyectiles Sincronizados) ✅ COMPLETADO
- [x] **LAN Discovery automático (`LanBrowser` + `UDP Broadcast` puerto `7778`):** el Host emite `LanBeacon` y responde a `LanDiscover`; el menú **Co-Op** del Editor incluye **Buscar LAN** con lista en vivo (`Host | Escena | Jugadores`) y botón **Unirse** en 1 clic sin escribir IPs.
- [x] **Sincronización autoritativa de Enemigos y Proyectiles (`NetEnemyState`, `NetProjectileState`):** `poll_and_sync_full` replica posiciones, rotación, HP y bajas de enemigos/Jefe + proyectiles activos a 30 Hz desde el Host hacia Clientes tanto en `luro-runtime` (`luro play`) como en `luro-editor` Play Mode.

### Sprint v3.4 — Hardware Real, Compilación WASM Real & Luau Live Debugger ✅ COMPLETADO
- [x] **Polling Nativo de Gamepads Físicos USB/Bluetooth (`HardwareGamepadPoller` en `luro-input`):** carga dinámica de XInput (`xinput1_4.dll`/`xinput1_3.dll`/`xinput9_1_0.dll`) sin dependencias externas, mapeo completo de sticks analógicos + D-pad + botones de combate (A/B/X/Y/LB/RB/LT/RT/L3/R3), conectado tanto a `luro-editor` Play Mode como a `luro-runtime` (`luro play`).
- [x] **Inspector / Live Debugger Luau & Blueprints en Vivo (`ScriptHost` + Inspector):** inspección, edición en caliente e inyección de variables `get_state`/`set_state` por entidad durante Play Mode + telemetría de mando conectado.
- [x] **Puente WebGPU/WASM en Memoria (`WebRuntimeBridge` en `luro-runtime/src/wasm.rs`) + Job CI `wasm32-web-check`:** carga `.lscene` RON desde memoria sin `std::fs`/`std::net` y job dedicado de verificación `wasm32-unknown-unknown` en `.github/workflows/ci.yml`.
