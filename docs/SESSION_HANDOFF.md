# Luro Engine — Session Handoff (Checkpoint de Progreso)

> **Última actualización:** 2026-12-08  
> **Rama base:** `main`  
> **Estado del workspace:** Limpio, compila con 0 warnings, `117/117` tests en verde (`cargo test --workspace`), **16 crates Rust**, **Planes Maestros v1.0–v6.0 COMPLETADOS AL 100% ✅ (incluye Etapa 3 Online 1v1 + Replays 3D)**: `luro-rules`, `luro-ui`, `luro-stdlib::tabletop`, shaders de cartas, `luro-audio` v2 (banco dark-fantasy + música adaptativa 3 capas), `luro-net` v2 (`LiveMatchHost` WebSocket full-duplex push 2P, salas privadas/LAN, `AsyncMatchWsClient` con reconexión automática), `.lpak` v3 CDN streaming, `Rules & Cards Studio`, `luro-mcp` (22 tools), y **Vertical Slice AAA de *Eternum* (`luro-ccg`)** con UI esculpida, tablero PBR MSAA 4x/Bloom/SSAO, bestias 3D articuladas GPU-skinned + `.glb`, constructor `LURO1-...`, Lobby Online 1v1, Espectador diferido y Visor de Replays 3D determinista.

---

## Cómo retomar en otra PC

1. Clonar o actualizar el repositorio:
   ```bash
   git pull origin main
   ```
2. Verificar build/tests rápidos:
   ```bash
   cargo test --workspace
   cargo run -p luro-editor
   ```

---

## 1. Lo que YA está implementado y funcionando

- **Arquitectura base (12 crates Rust):** `luro-core`, `luro-render`, `luro-editor`, `luro-physics`, `luro-audio`, `luro-input`, `luro-scripting`, `luro-stdlib`, `luro-vault`, `luro-ai`, `luro-runtime`, `luro-cli`.
- **Renderer 2D/3D PBR + Escalabilidad (`crates/luro-render/src/wgpu_renderer.rs`, `shaders.wgsl`, `lib.rs`):**
  - **GPU Instancing automático** por `(Mesh, Material)` (instancing vertex buffer en sombra y pase principal) + **Frustum Culling** de 6 planos por esfera envolvente + métricas en vivo en Profiler (`Instanced Batches`, `Culled`, `Triángulos`).
  - **Cascaded Shadow Maps (CSM 3 cascadas de 2048×2048)** con filtro **12-tap Poisson PCF rotado** + **Cook-Torrance GGX PBR real** (`GGX + Smith-GGX + Schlick Fresnel + Roughness IBL`) + **Skybox 3D físico con nubes volumétricas FBM + Skybox HDRI equirectangular `.hdr`/`.png` (`Rgba16Float` + 3 presets de estudio HDR)** + **GPU Hardware Skeletal Skinning (64 huesos en vertex shader + sombras)** + **hasta 128 Point Lights dinámicas vía GPU Storage Buffer** + **Hardware MSAA 4x toggleable (con Depth Resolve para SSAO + Bloom simultáneos)** + **Viento en Vertex Shader para árboles (`pine_tree` + sombras CSM animadas)** + **Splatting procedural multi-capa del terreno (pradera + estratos de roca en pendientes + nieve alpina)** + **Auto-LOD por distancia según `GraphicsQuality` (`lod_swaps` en Profiler)** + **FXAA 3.11** + **texturas procedurales PBR 256×256** + **terreno suavizado 64×64** + agua animada + partículas 3D + anillo de colocación estilo *The Sims*.
  - Gizmos XYZ arrastrables, **arrastre libre en el suelo estilo *The Sims*** (`ray_terrain_hit`, *grab offset*, conformado al terreno, snap `Shift`/`Alt`, rotación 45° `Q`/`E`/`,`/`.`), cámara Unreal Fly (`RMB + WASD/QE`) y escultor de terreno en vivo (`terrain.rs`).
- **Motor de AI Tool-Calling JSON + World Dressing Determinista (`crates/luro-ai/src/agent.rs`, `crates/luro-ai/src/lib.rs`):**
  - Protocolo tipado `AiToolCall` / `ToolCallPlan` con 9 herramientas atómicas (`spawn_entity`, `sculpt_terrain`, `dress_biome`, `set_atmosphere`, `spawn_water`, `spawn_light`, `tune_player`, `attach_script`, `delete_entities`) conectado a `OllamaProvider` y `OpenAiCompatibleProvider`.
  - **AI World Dressing determinista (`BiomeSpec` + `dress_biome_deterministic`):** distribución Poisson con distancia mínima, filtrado por pendiente del terreno, despeje automático del camino central, alineación a altura del terreno y relieve compatible con `LiveAiSession` (0 tokens en presets locales).
  - Conectado al Copiloto en vivo (`LiveAiSession`) con **Terminar Ya / Aceptar / Revertir** y fallback automático a 0 tokens si el LLM no responde.
- **Pathfinding A\* (`NavGrid`) + Física Rapier con Wall Sliding (`crates/luro-physics/src/lib.rs`, `crates/luro-stdlib/src/lib.rs`):**
  - `NavGrid` dinámico 8-direccional A\* con prevención de corner-cutting, marcado de obstáculos estáticos y filtrado por pendiente del terreno.
  - `PhysicsWorld::move_character_3d` con `rapier3d::control::KinematicCharacterController` (`slide = true`, `autostep`) + `sync_terrain_heightfield` (colisionador real `ColliderBuilder::heightfield` sincronizado con `EditableTerrain` al entrar en Play Mode para que cajas y cuerpos dinámicos rueden y reposen sobre montañas esculpidas) + `resolve_horizontal_collision_3d` para colisiones reales y deslizamiento en paredes.
  - Enemigos (`luro.ai.patrol_enemy`) siguiendo rutas A\* alrededor de muros y obstáculos en Play Mode (`tick_with_physics`).
- **Prefabs (`.lprefab`), Materiales PBR (`.lmat`) y UI Canvas (`crates/luro-core/src/scene.rs`, `crates/luro-core/src/world.rs`):**
  - Formato serializable `.lprefab` (RON) con `PrefabDocument`, herencia de hijos anidados y `PrefabOverride` por instancia (`extract_prefab`, `instantiate_prefab`, `instantiate_prefab_with_undo`).
  - Formato serializable `.lmat` (RON) con `MaterialDocument` (guardar desde el Inspector, tarjetas con muestra de color en Content Browser, drag & drop directo desde Windows y aplicación con Undo).
  - Esquema completo de `UiCanvas`, `UiWidget`, `UiWidgetKind` (`Panel`, `Label`, `Button`, `ProgressBar`, `TouchJoystick`, `TouchButton`) y `UiAnchor` dentro de `SceneDocument` con `#[serde(default)]` (100% retrocompatible con `.lscene` previos).
- **Editor Visual Pro (`crates/luro-editor/src/main.rs`, `crates/luro-editor/src/lib.rs`):**
  - **UI & UX estilo Unreal Engine 5 / Unity 3D + Tipografía Nativa OS**: carga automática de fuentes del sistema (`Segoe UI`, `Segoe UI Symbol`, `Segoe UI Emoji`, `Consolas` en Windows con fallbacks macOS/Linux) + interfaz limpia sin emojis rotos (`□`) con indicadores vectoriales de color en la Jerarquía, panel derecho amplio (`37%` en Default / `46%` en `AI Studio`) para Copiloto IA e Inspector, menú **`+ Crear`** y **menú contextual clic derecho** en Jerarquía, **`+ Añadir Componente`** (Mesh/Luz/Física/Scripts/Tag) y **Física editable** en Inspector, **Gizmos 3D diferenciados** (flechas+planos / anillos 3D / cubos), **Post-Procesado & Color Grading en vivo** (4 presets + 7 sliders en `Sky/AA`), **Brocha Tilemap 2D**, **Snippets Luau 1-clic** y **Consola filtrable**.
  - **Audio Espacial 3D (`luro-audio`) + Steamworks Runtime (`crates/luro-runtime/src/steam.rs`)**: `play_procedural_3d` con panning estéreo equal-power y atenuación por distancia; `SteamPlatform` con lectura de `steam_appid.txt`, Achievements, Rich Presence y Steam Cloud local-first.
  - **Copiloto IA espacioso y rediseñado (`ui_ai_copilot` + Layout `✨ AI Studio`)**: panel derecho ampliado (`29%` en Default, `40%` en `AI Studio` con botón `⤢ Amplio`), acciones rápidas categorizadas en 1 fila (`Biomas | Mundo | Ambiente`), burbujas modernas con padding generoso y composer de 3 líneas.
  - **Multi-selección completa**: `Shift+Click` (Viewport y Jerarquía), **Marquee Box** en el Viewport, resaltado múltiple en GPU, **arrastre libre estilo Sims en grupo**, `Ctrl+D` y `Delete` en 1 transacción Undo.
  - **Animation Timeline & State Machine visual** (`EditorTab::Animator`): grafo interactivo `Idle ↔ Run ↔ HeroSlash`, scrubber de keyframes por hueso y ataque `F` en Play Mode.
  - **Biblioteca de Templates jugables en 1 clic (`🎮 Templates` y `luro new --template`)**: *Aventura RPG 3D*, *Arena Shooter Neon 3D*, *Plataformas 2D* y *Dungeon Top-Down 2D* (0 tokens).
  - **Jerarquía colapsable en árbol**: carpetas colapsables por categoría, subárboles padre-hijo con `▸`/`▾`, Colapsar/Expandir todo y reparentado arrastrando entidades dentro de la Jerarquía.
  - **UI Canvas Designer (WYSIWYG)** (`EditorTab::UiDesigner`): vista previa interactiva con drag de widgets en resoluciones **PC 16:9**, **Steam Deck 16:10**, **Android** e **iOS**, más **overlay vivo e interactivo en Play Mode**.
  - **Content Browser estilo Unreal Content Drawer con Miniaturas 3D GPU (`96×96` PBR)**, filtro instantáneo, Drag & Drop interno y **Drag & Drop nativo desde Windows Explorer** (`.glb`, `.gltf`, `.lprefab`, `.lscene`).
  - **Brocha de Follaje 3D (`🌲 Follaje`) + Anillo 3D en Terreno + Modo `Wireframe` real**: pinta pinos, rocas, cristales o bosque mixto sobre el relieve con espaciado mínimo y 1 paso Undo, anillo 3D visual bajo el cursor en Esculpir/Follaje y modo `RenderDebugMode::Wireframe` universal.
  - **Animación esquelética `.glb`** (`skeleton.rs`), **Shader Graph visual con `naga`** (`shader_graph.rs`), **Generador multimodal PBR/3D** (`multimodal.rs`), **Live AI Preview**, **Luau Editor**, **Profiler & QA** y **Export Manager**.

---

## 2. Bloque Completado en Esta Sesión (5/5 Pasos ✅)

- [x] **Paso 1:** Motor de AI Tool-Calling JSON tipado (9 herramientas atómicas) + World Dressing determinista (`crates/luro-ai/src/agent.rs`, `crates/luro-ai/src/lib.rs`).
- [x] **Paso 2:** `NavGrid` A\* dinámico + colisiones reales Rapier `KinematicCharacterController` con wall sliding + persecución A\* en enemigos (`crates/luro-physics/src/lib.rs`, `crates/luro-stdlib/src/lib.rs`).
- [x] **Paso 3:** Prefabs `.lprefab` con hijos/overrides y esquema `UiCanvas` retrocompatible en `luro-core` (`crates/luro-core/src/scene.rs`, `crates/luro-core/src/world.rs`, `crates/luro-core/src/lib.rs`).
- [x] **Paso 4:** UI Canvas Designer WYSIWYG + overlay en Play Mode + Drag & Drop de prefabs/assets + conexión de LLM Tool-Calling a `LiveAiSession` + `tick_with_physics` en `luro-editor`.
- [x] **Paso 5:** Verificación completa (`29/29` tests, 0 warnings, `cargo build -p luro-editor`), actualización de `PRO_ENGINE_MASTERPLAN.md` y `SESSION_HANDOFF.md`, commit y push a `origin/main`.

- **Luro Vault v2 (`crates/luro-vault/src/lib.rs`):**
  - Búsqueda híbrida semántica offline: **Okapi BM25 + expansión bilingüe ES/EN + embeddings vectoriales de 128 dimensiones** (0 tokens).
  - Persistencia en disco (`.luro/vault/vault_index.json`), exportación/sincronización de **Catálogo Comunitario** (`catalog.json`) e importación verificada de directorios `.lpkg` (`workshop_mods/`).
- **Asset Cooker v2 & Exportadores Comerciales (`crates/luro-runtime/src/cooker.rs`, `luro-cli`, `luro-editor`):**
  - `.lpak` v2 comprimido con `streaming_index.json` (tabla de chunks con prioridades, tamaños y SHA-256), perfiles `BC7`/`ASTC-ETC2`, validación `--!strict` de scripts Luau y auditoría automática de presupuesto móvil/Steam Deck.
  - Exportadores One-Click para **Steam** (`steam_integration.toml`, `depot_build.vdf`, `workshop_mods/`), **Android** (Gradle + `cargo-ndk` `build_android.ps1/.sh`) e **iOS** (`XcodeGen` `project.yml` + `Info.plist` + `build_ios.sh`).

---

## 3. Bloque de Profundidad Gameplay & Producción v1.0 Completado ✅

- [x] **Audio Mixer por Buses + SFX de Combate + Música Procedural (`crates/luro-audio/src/lib.rs`, `crates/luro-input/src/lib.rs`):** volúmenes independientes por bus (`Master`/`Music`/`Sfx`/`Ui`/`Ambience`), 4 nuevos SFX procedurales (`SwordSlash`, `EnemyHit`, `PlayerHurt`, `VictoryFanfare`), sintetizador de banda sonora ambiental en bucle (`Adventure`, `NeonArena`, `Dungeon`, 0 tokens) y acciones `attack` (`F`/LMB/Gamepad/Touch) e `interact` (`E`).
- [x] **Combate Real, HP, Proyectiles Plasma y Loop Victoria/Derrota (`crates/luro-stdlib/src/lib.rs`):** ataque melee (`F`) con knockback, disparos de plasma en `FpsNeonArena3D` con recarga de munición, daño enemigo con i-frames, respawn con `E`/`Espacio`, detección de nivel completado (`Victory`) y sincronización automática del HUD `UiCanvas` (HP/Score/KO/Ammo).
- [x] **API Luau Completa con Estado Persistente y Hot-Reload (`crates/luro-scripting/src/lib.rs`):** estado persistente por entidad (`get_state`/`set_state`), lectura tipada de `params` del Inspector (`get_param`), `rotate`, `set_position`, `set_scale`, `set_color`, `play_sfx`, `spawn_entity`, `destroy_self`, `elapsed`, `input_attack`/`input_interact` y recarga en caliente automática desde disco.
- [x] **Cargador glTF 2.0 / GLB con Jerarquía de Nodos y Texturas PBR Embebidas (`crates/luro-render/src/mesh.rs`, `wgpu_renderer.rs`):** recorrido completo de nodos padre-hijo con matrices de transformación + normales, `base_color_factor`, vertex colors y carga automática de texturas Albedo + Normal embebidas en `WgpuSceneRenderer`.
- [x] **Paridad del Standalone Runtime & Editor Play Mode (`crates/luro-runtime/src/lib.rs`, `crates/luro-editor/src/main.rs`):** cámara de seguimiento suave 3D/2D en `luro play`, terreno + `HeightField` Rapier real, audio 3D + música ambiental, logros automáticos de `SteamPlatform` (`ACH_FIRST_COLLECTIBLE`, `ACH_ENEMY_DEFEATED`, `ACH_LEVEL_CLEAR`), `SaveGameSlot` (`F5` QuickSave / `F9` QuickLoad en Steam Cloud local) y banners de Victoria/Derrota + botones táctiles de ataque en Play Mode.
- [x] **Partículas GPU por Entidad (`ParticleEmitterComponent` en `luro-core` + `luro-render` + Inspector):** 5 presets físicos en GPU (`Fuego`, `Magia`, `Chispas`, `Humo`, `Lluvia`) editables en tiempo real (color, cantidad, tamaño, dispersión, velocidad, altura) + portal mágico con partículas en la escena inicial.
- [x] **Behavior Trees, Jefe Multifase, Inventario, Misiones y Diálogos NPC (`luro-stdlib` + `luro-ai` + `luro-editor`):** motor `BehaviorNode` (`Selector`/`Sequence`/`Condition`/`Action`), jefe `luro.ai.boss_guardian` con fases `Patrol` → `Chase (A*)` → `ChargeDash` → `RadialNova` (<50% HP) y barra de vida en Play Mode, Inventario con pociones `[Q]`, Tracker de Misiones en vivo, diálogos interactivos `[E]` (`luro.npc.dialogue`), Audio Mixer desplegable en el Editor y comandos 0-tokens en el Copiloto IA (*fuego/lluvia/magia*, *jefe/boss*, *aldeano/npc/misión*).
- [x] **Visual Behavior Graph / Blueprints por Nodos (`crates/luro-scripting/src/behavior_graph.rs` + `luro-editor`):** pestaña dockeable `Blueprints` con nodos arrastrables (Eventos verdes / Condiciones ámbar / Acciones azules), cables Bezier, 4 presets jugables (*Patrulla Orbital*, *Impulso Salto*, *Torreta Spawner*, *Cristal Arcoíris*), compilación determinista en vivo a Luau `--!strict` (0 tokens) y botón **Compilar y Aplicar a Entidad** con Undo.
- [x] **Motor 2D de Primera Clase (`luro-core` + `luro-render` + `luro-stdlib` + `luro-editor`):** animación por **Sprite Sheet** (`sheet_cols`, `sheet_rows`, `frame_index`, `anim_fps` con sub-rectángulos UV en GPU + tarjeta editable **Sprite 2D & Sprite Sheet** en el Inspector), auto-flip direccional y colisiones 2D reales en `luro.movement.platformer_2d` (aterrizaje sobre plataformas elevadas + coyote time) y `luro.movement.topdown_2d` (deslizamiento contra muros de mazmorra).
- [x] **Blueprints Interactivos (`.lblueprint`), Portales Multinivel, Game Feel ("Juice") & `luro doctor`:** selección de nodos con edición en vivo de parámetros, conexión/borrado visual y persistencia `.lblueprint`; portales `luro.gameplay.portal` (`TemplePortal` → `Arena Neon 3D` preservando HP/Score/Inventario tanto en Editor como en `luro play`); Camera Trauma/Shake y Popups flotantes 3D proyectados (`-35`, `KO +50!`, `+35 HP`); comando CLI `luro doctor` para diagnosticar entorno Rust/Vault/Steam/Android/Ollama/ComfyUI.
- [x] **Controles Reasignables, Tienda / Diálogos con Opciones & Checkpoints (`luro-input` + `luro-stdlib` + `luro-editor` + `luro-runtime`):** menú desplegable `Controles` en el Editor para capturar teclas en vivo y guardar `controls.json` (cargado automáticamente en `luro play`); diálogos NPC con opciones seleccionables por teclado (`[1]`/`[2]`/`[3]`) o clic (*Comprar Poción*, *Forjar Espada +15 DMG*, *Curar al Máximo*); `luro.gameplay.checkpoint` con guardado de punto de respawn al morir; verificación E2E `luro smoke --3d` + `luro build --target steam-windows` (`Budget Audit: PASSED`, `12/600` batches).
- [x] **CI/CD Multiplataforma, Release Pipeline, Prefabs `+ Crear` y Campaña Demo `examples/luro_chronicles/`:** `.github/workflows/ci.yml` (con librerías Linux audio/windowing, caché Rust, `luro doctor` y `luro smoke`) + `.github/workflows/release.yml` (empaquetado automático de binarios Windows/Linux/macOS en tags `v*`); 5 prefabs gameplay/VFX en 1 clic en `+ Crear` del Editor (`Hoguera`, `Jefe Guardián`, `NPC Tienda`, `Portal`, `Checkpoint`); campaña demo jugable de 2 niveles (`level1_valley.lscene` ↔ `level2_citadel.lscene` + `boss_aura_crystal.lblueprint`) y `README.md` v1.0 actualizado.
- [x] **Persistencia de Terreno Esculpido, VFX de Combate AAA, Mini-Mapa Táctico, QuickSave en Editor & Presets PBR (`luro-core` + `luro-stdlib` + `luro-runtime` + `luro-editor`):** `TerrainHeightData` guardado y restaurado dentro de `.lscene`/`.lpak` y `luro play`; Hit-Flash blanco-naranja en enemigos golpeados con restauración automática de color; Anillo de Choque expansivo con luz y chispas en la Nova Radial del Jefe + `PointLight` cian en disparos de plasma; Mini-Mapa táctico circular en Play Mode (Jugador, Jefe, Enemigos, Cristales, NPCs, Portales); `F5` QuickSave / `F9` QuickLoad directo en Play Mode del Editor; y 9 presets PBR en 1 clic en el Inspector (`Mate`, `Plástico`, `Acero`, `Oro`, `Cristal`, `Obsidiana`, `Esmeralda`, `Piedra`, `Madera`).
- [x] **Clima GPU en Vivo, Ciclo Día/Noche, Dodge Dash `[C]`, Cajas Destructibles, Cámara Cinemática & Selector de Escenas:** `EnvironmentSettings` + `WeatherKind` (`Despejado`, `Lluvia`, `Nieve`, `Brasas`) persistentes en `.lscene` con partículas GPU centradas en cámara y ciclo solar animado en vivo; acción `dodge` (`[C]`) con burst e i-frames; cajas de madera destructibles con chispas y loot (Poción / +20 oro); menú `Clima`, menú `Cámara` (**Turntable 360°** + **Bookmarks `Ctrl+1..4` / `1..4`** con desplazamiento suave) y acceso directo a la campaña en `Archivo`.
- [x] **Copiloto IA de Clima/Trampolines/Plataformas, Plataformas Móviles, Jump Pads, Pausa `ESC` & Autosave:** `AiToolCall::SetAtmosphere` y Copiloto 0-tokens controlan clima GPU, ciclo día/noche, checkpoints, trampolines y plataformas móviles; `luro.gameplay.moving_platform` (transporta al jugador) y `luro.gameplay.jump_pad`; Menú de Pausa `ESC` en Play Mode (`P` en standalone) y backup automático `.luro/autosave.lscene` cada 60s con botón Restaurar.

---

## 4. Plan Activo: Luro Engine v3.0 (`docs/V3_MASTERPLAN.md`)

Planes v1.0, v2.0 y **v3.0 COMPLETADOS AL 100%** (`82/82` tests, 0 warnings):
- [x] **Sprint v3.1:** AI Studio layout por defecto + 0 emojis en Editor + Brocha Splatmap 4 capas en Terreno (`splat_weights` en `.lscene`) + Depth of Field (DOF) Bokeh + Agua 3D con cáusticas y niebla de horizonte.
- [x] **Sprint v3.2:** Combate & Física Next-Gen (Combo melee 3 golpes `1.0x/1.25x/1.75x`, Escudo/Parry Perfecto `V`/`RMB` con aturdimiento `2.2s`, Lock-On de cámara `Tab` + retícula 3D en Editor y GPU HUD, destrucción física en 5 astillas rebotantes + SFX `ShieldParry`/`CrateBreak`).
- [x] **Sprint v3.3:** Multiplayer Co-Op v2 (`LanBrowser` UDP Broadcast + menú **Buscar LAN** 1-clic en Editor + replicación autoritativa de enemigos/HP y proyectiles a 30 Hz en `luro-net`, `luro-runtime` y `luro-editor`).
- [x] **Sprint v3.4:** Hardware Gamepad XInput nativo (`HardwareGamepadPoller`), Live Debugger de variables Luau/Blueprints en el Inspector y `WebRuntimeBridge` + verificación CI `wasm32-unknown-unknown`.

---

## 5. Plan Maestro v4.0 Completado (`docs/V4_MASTERPLAN.md`) ✅

- [x] **Sprint v4.1:** `render_world_to_png_bytes` en `luro-render` (capturas PNG PBR reales en GPU offscreen).
- [x] **Sprint v4.2:** Crate #14 `crates/luro-mcp` + `luro mcp` (JSON-RPC 2.0 `stdio`, **16 tools MCP**, **4 resources**, test E2E de creación/screenshot/QA/smoke/export).
- [x] **Sprint v4.3:** Puente Live-Link TCP (`127.0.0.1:7799`) en `crates/luro-editor/src/live_link.rs` con recarga en vivo en el Viewport 3D, Undo atómico e indicador `MCP: ON`.
- [x] **Sprint v4.4:** `mcp_config.example.json` y `docs/MCP_GUIDE.md` listos para conectar Antigravity, Claude Desktop/Code, Cursor y ChatGPT.
