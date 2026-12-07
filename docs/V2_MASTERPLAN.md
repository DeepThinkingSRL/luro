# Luro Engine — Re-Evaluación v1.0 & Plan Maestro v2.0
## De Motor Completo Single-Player a Plataforma Comercial Multiplayer, Cinemática & Web/Steam/Mobile

> **Auditoría realizada:** 2026-12-07  
> **Estado base verificado:** `13 crates Rust` · `75/75 tests en verde` · `0 warnings` · CI/CD multiplataforma + Release Pipeline · Campaña demo jugable de 2 niveles (`examples/luro_chronicles`) · **PLAN MAESTRO v2.0 COMPLETADO AL 100% (6/6 Sprints ✅)**.

---

## 1. Diagnóstico Honesto de Nuestro Estado Actual (v1.0)

### Lo que YA superamos con creces
- **Pipeline Gráfico AAA (`luro-render`):** GGX PBR real, CSM 3 cascadas 2048px, SSAO, HDR Bloom, FXAA, MSAA 4x, HDRI IBL `Rgba16Float`, 128 luces SSBO, GPU Instancing, Frustum Culling, Auto-LOD, GPU Skinning 64 huesos, cargador glTF 2.0 con jerarquía y texturas PBR embebidas, partículas GPU por entidad, clima GPU en vivo (Lluvia/Nieve/Brasas) y ciclo Día/Noche.
- **Editor UE5-Class (`luro-editor`):** 16 pestañas dockeables, Visual Blueprints → Luau `--!strict` (`.lblueprint`), Shader Graph + `naga`, UI Canvas Designer, Animador Esquelético, Escultor de Terreno con persistencia `.lscene`, Brochas de Follaje y Tilemap 2D, Content Browser con miniaturas 3D GPU, Audio Mixer + música procedural, Controles Reasignables, Cámara Turntable + Bookmarks, Autosave y Menú de Pausa `ESC`.
- **Gameplay & IA Local-First:** Rapier 2D/3D + HeightField + NavGrid A\*, Combate (melee, plasma iluminado, Hit-Flash, Nova del Jefe, Dodge Dash `[C]`, Cajas destructibles), Behavior Trees multifase, Diálogos con Tienda `[1]/[2]/[3]`, Inventario/Pociones `[Q]`, Misiones, Portales Multinivel, Checkpoints, Plataformas Móviles, Trampolines, Copiloto IA con Tool-Calling JSON + World Dressing + Luro Vault v2 + Asset Cooker v2.

### Las 6 Brechas Reales Detectadas en el Código Actual (Por Qué Necesitamos v2.0)

| # | Brecha Real Detectada en Auditoría | Impacto Actual | Solución v2.0 |
| :--- | :--- | :--- | :--- |
| **1** | **Standalone Runtime sin HUD GPU ni Gamepad real (`luro-runtime`)** | `UiCanvas`, barra de Jefe, diálogos, tienda, minimapa y controles táctiles solo se dibujan en el Editor (`egui`), mientras `luro play` solo muestra texto en el título de la ventana. | **GPU HUD Renderer nativo en `luro-runtime`** (dibuja `UiCanvas` + diálogos + controles táctiles en `wgpu` sin `egui`) + soporte nativo de **Gamepad** (Xbox/PS5/Switch/Steam Deck). |
| **2** | **Archivos monolíticos grandes (`luro-editor/src/main.rs` = 368 KB / 7,300+ líneas; `luro-stdlib` = 140 KB)** | Ralentiza la compilación incremental y dificulta que contribuidores open source naveguen o extiendan el motor. | **Refactor modular limpio** dividiendo `luro-editor` en `panels/*` y `luro-stdlib` en `combat.rs`, `ai_bt.rs`, `world_systems.rs`, `templates.rs` (sin romper ni 1 test). |
| **3** | **Sin Multiplayer / Co-Op (`luro-net` no existe aún)** | Hoy Luro solo hace juegos 100% single-player; el 70% de los éxitos indie en Steam/Mobile tienen Co-Op o PvP. | **Crate `luro-net` (13º crate):** replicación autoritativa UDP/LAN/Direct-IP + interpolación de snapshots + predicción + botones **Host / Join** en Editor y `luro play`. |
| **4** | **Shaders custom (`ShaderGraph`) aún no se enlazan en vivo sobre entidades 3D + falta Spot Lights / Emissive Mask** | `ShaderGraph` compila y valida WGSL con `naga`, pero no aplica ese shader compilado al material GPU de una entidad seleccionada. | **Hot-compile live `.lshader` en `wgpu_renderer.rs`** + **Spot Lights** con cono de luz + mapa **Emissive/AO** real + **PostFX cinematográfico** (Vignette, Chromatic Aberration, DOF). |
| **5** | **Animaciones con corte duro + sin Secuenciador Cinemático** | El animador salta en seco entre `Idle`/`Run`/`HeroSlash` y no permite dirigir cinemáticas de cámara/diálogo. | **Cross-fade Skeletal Blending** + **Foot IK básico en pendientes** + **Cinematic Sequencer** (keyframes de cámara, FOV, clima y diálogos para intros/boss reveals). |
| **6** | **Sin Exportación Web (WebGPU/WASM) ni Mod Loader `.lpkg` en Runtime** | No se puede publicar un juego en 1 clic a itch.io / navegador ni cargar mods `.lpkg` comunitarios en caliente dentro de `luro play`. | **Target `luro build --target web` (WASM + WebGPU)** + **Runtime Mod Loader `.lpkg`** integrado en `luro-runtime` / `SteamPlatform` Workshop. |

---

## 2. Plan Maestro Ejecutable v2.0 (6 Sprints de Alto Impacto)

### Sprint v2.1 — Paridad Comercial del Standalone Runtime (`luro-runtime` GPU HUD + Gamepad + Mods `.lpkg`) ✅ COMPLETADO
- [x] **Renderer GPU 2D HUD nativo en `wgpu`** dentro de `luro-render`/`luro-runtime` (`hud_renderer.rs`, sin `egui`): renderiza `UiCanvas` (barras de HP, Score, Ammo, Crosshair, Boss Bar, Quest Tracker, Mini-Mapa táctico, Diálogos/Tienda clicables, banners de Pausa/Victoria/Derrota y Controles Táctiles reales) directamente en `luro play` y builds exportados, con test GPU offscreen.
- [x] **Soporte real de Gamepad analógico** en `luro-input` y `luro-stdlib` (ejes `move_x`/`move_y` con deadzone radial configurable `0.15`, rescaling suave y fusión con controles digitales en `InputState::move_vector()`).
- [x] **Mod Loader `.lpkg` en Runtime (`crates/luro-runtime/src/mods.rs`):** escanea y verifica SHA-256 de `workshop_mods/*.lpkg` automáticamente al iniciar `luro play`, rechaza paquetes manipulados o scripts fuera del sandbox `--!strict` y registra mods Luau/materiales en vivo.
- **Hito verificable:** Correr `luro play examples/luro_chronicles/scenes/level1_valley.lscene` y ver HUD completo, tienda, minimapa, diálogo y barra de Jefe dentro de la ventana standalone limpia.

### Sprint v2.2 — Refactor Modular Pro & Velocidad de Compilación (`luro-editor` + `luro-stdlib`) ✅ COMPLETADO
- [x] Modularizar `crates/luro-editor/src/main.rs` (de 7,980 líneas a 2,138 líneas) en módulos cohesivos: `theme.rs` (423 l.), `panels/toolbar.rs` (619 l.), `panels/viewport.rs` (1,728 l.), `panels/hierarchy_inspector.rs` (1,292 l.), `panels/visual_tools.rs` (863 l.) y `panels/assets_ui.rs` (957 l.).
- [x] Modularizar `crates/luro-stdlib/src/lib.rs` (de 3,240 líneas a 1,574 líneas) en `behavior_tree.rs` (120 l.), `procedural.rs` (786 l.), `capabilities.rs` (259 l.) y `tests.rs` (513 l.).
- [x] Verificado con `cargo check --workspace` y `cargo test --workspace`: **0 warnings**, **75/75 tests en verde**, compilación incremental de `luro-editor` en **1.88s**.

### Sprint v2.3 — Shaders Custom en Vivo (`ShaderGraph` → GPU) + Spot Lights & Emissive/PostFX AAA ✅ COMPLETADO
- [x] Enlazar el WGSL generado por `ShaderGraph::compile_live_scene_wgsl()` (validado con `naga`) como pipeline GPU real (`1x` + `4x MSAA` + HDR Bloom + GPU Instancing) en `wgpu_renderer.rs` (`register_custom_shader` / `register_shader_graph`), pre-registrando `shader://VolcanicLava`, `shader://SciFiHologram` y `shader://MagicCrystal` y aplicándolo con 1 clic (**⚡ Aplicar Shader en Vivo**) o desde el Inspector.
- [x] Añadir **Spot Lights** reales (`LightKind::Spot`) con cono interior/exterior (`18°`/`34°`) y atenuación direccional suave en `PointLightGpu` + SSBO GPU (`shaders.wgsl`) + prefab 1-clic **`Foco Direccional (Spot Light)`** en `+ Crear`.
- [x] Añadir materiales **`emissive://glow`** (HDR Bloom Emissive) + control en vivo de **Aberración Cromática** + **Viñeta** en `PostProcessSettings` y `fs_composite`, validado con test GPU offscreen.
- **Hito verificable:** Crear un shader de lava/holograma por nodos en `Shader Graph`, pulsar *"Aplicar a Entidad"* y verlo animándose en el Viewport 3D a 120 FPS.

### Sprint v2.4 — Multiplayer Co-Op Nativo (`crates/luro-net`, 13º Crate) ✅ COMPLETADO
- [x] Crear `luro-net` en Rust puro (`std::net::UdpSocket` no-bloqueante, cero servidor externo): `NetSession` (`Host` / `Client`), `NetPlayerState`, `NetPacket`, snapshots a 30 Hz con interpolación exponencial suave, limpieza de peers inactivos y replicación autoritativa de daño Co-Op (`CoopDamageEvent`), puntuación y vida del Jefe.
- [x] Menú **Co-Op** (Host puerto 7777 / Unirse por IP:Puerto / Desconectar) + avatares Co-Op en vivo en `luro-editor` Play Mode y flags CLI `luro play [escena] --host [puerto]` / `luro play [escena] --join 127.0.0.1:7777`.
- [x] Tests automatizados en `luro-net`: validación determinista del protocolo/interpolación + prueba de integración UDP Loopback (Host + 2 Clientes sincronizando movimiento, daño Co-Op, puntuación compartida y HP del Jefe).
- **Hito verificable:** Abrir 2 instancias locales de `luro play` y jugar `Luro Chronicles` en Co-Op luchando juntos contra el Jefe Titán.

### Sprint v2.5 — Animación Esquelética con Cross-Fade Blending, Foot IK & Secuenciador Cinemático ✅ COMPLETADO
- [x] **Cross-Fade Blending suave (SLERP)** entre clips (`Idle ↔ Run ↔ HeroSlash`) + **Foot IK en pendientes** en `crates/luro-render/src/skeleton.rs` (`evaluate_blended_skin_matrices`, `AnimCrossFadeState`), conectado en vivo al Animador y al Hero del Editor con controles de duración Cross-Fade y Foot IK.
- [x] **Secuenciador Cinemático (`CinematicTrack` / `CinematicKeyframe` en `luro-core` + reproductor en `luro-runtime` y `luro-editor`):** keyframes con interpolación smoothstep de cámara, target, FOV, clima y subtítulos + barras widescreen letterbox + salto instantáneo con `Espacio` + captura de keyframes de cámara con 1 clic.
- [x] **Intro cinemática automática `BossTitanReveal`** integrada en `generate_boss_citadel_scene` y `examples/luro_chronicles/scenes/level2_citadel.lscene`, verificada con `luro smoke` y tests automatizados.

### Sprint v2.6 — Exportador WebGPU / WASM (`luro build --target web`) & Luro Hub CLI ✅ COMPLETADO
- [x] Añadir `ExportTarget::WebWasm` en `crates/luro-runtime/src/cooker.rs` y `luro-cli` (`luro build --target web`): genera `index.html`, `luro_web.js`, `manifest.json` PWA, `build_wasm.sh`/`build_wasm.ps1`, `BUILD_WEB_ITCH.md` y auditoría automática de tamaño Web/WASM (<25 MB) + presupuesto draw-calls, verificado con `cooker_exports_webgpu_wasm_itchio_pwa_scaffold` y prueba E2E.
- [x] **Luro Project Hub** en el Editor (`Hub` en la barra superior + `Archivo -> Luro Project Hub...`): lista persistente de proyectos recientes (`.luro/recent_projects.json`), acceso 1-clic a `Luro Chronicles` y creador visual de proyectos nuevos con 5 plantillas jugables.

---

## 3. Orden de Ataque Recomendado para v2.0

1. **Sprint v2.1 (Standalone GPU HUD + Gamepad + Mod Loader)** — Cierra la brecha más visible al exportar y jugar en `luro play`.
2. **Sprint v2.3 (Live Custom `ShaderGraph` en GPU + Spot Lights)** — El salto visual más espectacular en el Viewport.
3. **Sprint v2.4 (Multiplayer Co-Op `luro-net`)** — Diferenciador comercial gigante frente a motores indie.
4. **Sprint v2.2 (Refactor Modular)** — Podemos hacerlo justo antes o después de v2.1 para acelerar todo el resto del desarrollo.
5. **Sprint v2.5 (Skeletal Blending + Secuenciador Cinemático)** y **Sprint v2.6 (WebGPU/WASM + Project Hub)**.
