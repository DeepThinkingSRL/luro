# Luro Engine — Plan Maestro Profesional (v0.3 → v1.0)
## De Motor Prototipo a Competidor Directo de Unity y Unreal Engine (AI-Native & Open Source)

---

## 1. Diagnóstico Honesto: Por Qué Hoy Se Siente Básico vs. Unity / Unreal

Hoy (`v0.2-alpha`) tenemos una base arquitectónica excelente en Rust (12 crates, `wgpu`, `egui`, `rapier`, `piccolo`, `Luro Vault`), pero todavía estamos lejos de la sensación visual y productividad de Unity 6 o Unreal Engine 5 por **6 brechas concretas**:

| Dimensión | Estado Actual (`v0.2-alpha`) | Estándar Unity 6 / Unreal 5 | Ventaja Injusta de Luro (AI-Native + Vault) |
| :--- | :--- | :--- | :--- |
| **Gráficos 3D/2D** | 1 shader simple, sin sombras reales, sin texturas PBR, modelos procedurales básicos, sin post-procesado. | PBR completo (Albedo/Normal/Roughness/AO), Cascaded Shadows, IBL HDRI, Bloom, SSAO, partículas GPU, agua, instancing masivo. | **AI Material/Shader Copilot** (valida WGSL con `naga` y guarda en Vault) + generación PBR seamless + auto-LOD móvil/Steam. |
| **Editor Visual** | Paneles básicos, sin gizmos arrastrables con mouse, sin thumbnails de assets, sin timeline, sin editor de código/nodos. | Docking libre, gizmos 3D/2D manipulables con snapping, Content Browser visual, Material Graph, Animation Timeline, Terrain Sculptor, UI Designer. | **Copiloto IA con Tool-Calling Atómico** integrado en cada editor (escena, terreno, shader, animación, UI, profiler) con Undo/Redo total. |
| **Assets y Arte** | Primitivas y 10 modelos low-poly procedurales sin texturas ni rigging. | Ecosistema masivo de glTF/FBX con esqueletos, animaciones, materiales PBR y tiendas (Asset Store / Fab). | **Pipeline Multimodal + Luro Vault Semántico**: genera texturas PBR, meshes `.glb`, sprites y audio **una sola vez**, auto-optimiza y reutiliza en **0 tokens**. |
| **Gameplay & Física** | Controlador cinemático simple, patrulla sinusoidal, sin colisión contra terreno real ni NavMesh. | Character Controller físico real, terreno heightfield, NavMesh + Behavior Trees, Animación esquelética + IK, Audio 3D con reverb. | **Biblioteca `luro-stdlib` AAA** + **AI World Dressing** (WFC/biomas deterministas guiados por 1 spec de IA) + **AI QA Playtester**. |
| **Scripting** | VM Lua básica sin editor interno ni autocompletado ni debugger. | C# / Blueprints con hot-reload, breakpoints, profiler y Visual Scripting. | **Luau estricto + Visual Behavior Graph** con generación por **deltas/parches** desde el Vault (90% menos tokens que generar código desde cero). |
| **Exportación** | Scaffolds de Steam/Android/iOS + `.lpak` básico. | One-click builds optimizados con compresión de texturas (BC7/ASTC), perfiles de calidad y SDKs nativos. | **Auto-Optimizer por Plataforma**: perfiles automáticos Steam Deck / PC / Android / iOS + validación headless de FPS y memoria antes de exportar. |

---

## 2. Los 7 Pilares Técnicos para Superar a Unity y Unreal

### Pilar 1 — Motor Gráfico AAA Modular (`luro-render` v2 sobre `wgpu`)
El salto visual más importante para que un juego hecho en Luro luzca profesional desde el minuto 1:
1. **PBR Real + IBL (Image-Based Lighting):**
   - Materiales completos `.lmat`: `BaseColor Map`, `Normal Map`, `Metallic-Roughness Map`, `Ambient Occlusion Map`, `Emissive Map`, `Alpha Mode (Opaque/Mask/Blend)`.
   - Skybox HDRI (`.hdr` / `.exr`) con mapas prefiltrados de irradiancia y reflejos especulares (IBL) + cielo físico procedural (Rayleigh/Mie según hora del día).
   - Importador **glTF 2.0 / GLB completo**: jerarquía de nodos, múltiples sub-mallas/materiales, texturas embebidas, tangentes (para normal maps), **esqueletos y animación con GPU Skinning**.
2. **Sombras Reales & Oclusión Ambiental:**
   - **Cascaded Shadow Maps (CSM)** de 3–4 cascadas con filtrado PCF suave para luz direccional (sol/luna).
   - Luces puntuales y focos (*Point / Spot Lights*) con renderizado *Clustered / Forward+* (docenas de luces dinámicas para escenas neon/interiores!).
   - **SSAO** (Screen-Space Ambient Occlusion) para contacto realista entre objetos, esquinas y suelo.
3. **Post-Procesado Cinematográfico (Render Graph HDR):**
   - Pipeline en `Rgba16Float` con **Bloom** multi-mip (glow real en cristales, neón, magia), **ACES Filmic Tone Mapping**, **Color Grading / LUTs**, **Anti-Aliasing (MSAA 4x / FXAA)**, niebla volumétrica por altura y viñeta opcional.
4. **Escalabilidad de Mundos Abiertos:**
   - **GPU Instancing** automático por par `(Mesh, Material)` (permite 50,000 árboles, rocas y briznas de hierba con viento en vertex shader a 120 FPS).
   - **Frustum Culling** y sistema **LOD (Level of Detail)** automático por distancia.
   - **Terreno Profesional & Agua:** Terreno esculpible con heightmap + splatmap de 4 texturas (pasto, tierra, roca, nieve) sincronizado con `rapier3d::HeightField`, y shader de agua estilizada/realista con olas, Fresnel y espuma de orilla.
   - **Sistema de Partículas (VFX):** Emisores 2D/3D (fuego, humo, lluvia, magia, chispas, trails).
5. **Motor 2D de Primera Clase (sin ser un ciudadano de segunda):**
   - **Sprite Batching** con atlases, **9-Slice UI**, **Tilemap Engine** (con auto-tiling y colisiones compuestas), **Iluminación 2D con Normal Maps y sombras 2D**, y animación por sprite sheets / huesos 2D.

---

### Pilar 2 — Editor Visual Profesional (`luro-editor` v2)
Que abrir Luro se sienta al nivel de Unity/Unreal/Blender — rápido, limpio y sin fricción:
1. **Workspace Docking Real (`egui_dock`):**
   - Arrastrar, separar, apilar y guardar layouts (*Default*, *Level Design*, *2D*, *Animation*, *AI Studio*).
2. **Viewport Interactivo de Nivel Profesional:**
   - **Gizmos 3D/2D manipulables con el mouse** (arrastrar flechas X/Y/Z, planos XY/XZ/YZ, anillos de rotación y cubos de escala, espacio Local vs. World, snapping a grid y rotación por incrementos de 15°).
   - **Cámara Fly estilo Unreal** (clic derecho mantenido + `WASD`/`Q`/`E` + rueda para controlar velocidad) + Orbit + vistas rápidas (`Top`, `Front`, `Side`, `2D/3D`).
   - **Modos de Renderizado del Viewport:** *Lit*, *Unlit*, *Wireframe*, *Normals*, *Physics*, *Shadow Cascades*.
   - **Multi-selección** (`Shift+Click`, caja de selección), `Ctrl+D` duplicar, `F` enfocar, **Undo/Redo completo** sobre cualquier cambio (entidades, componentes, terreno, materiales y acciones de la IA).
3. **Content Browser Visual (Asset Manager):**
   - Explorador con **thumbnails renderizados en GPU** de modelos `.glb`, materiales `.lmat`, prefabs `.lprefab`, texturas y sprites.
   - Drag & drop directo desde Windows/macOS/Linux al Viewport para importar y colocar en la superficie con raycast automático.
4. **Editores Especializados Embebidos:**
   - **Terrain Sculpt & Foliage Brush Tool** (elevar, bajar, suavizar, aplanar, pintar texturas y brocha de árboles/hierba).
   - **Material & Shader Graph (Nodos Visuales → WGSL en vivo)** + **Embedded Luau Code Editor** con syntax highlighting, autocompletado de API de Luro y hot-reload instantáneo.
   - **Animation Timeline & State Machine Editor** (clips, keyframes, transiciones `Idle ↔ Run ↔ Jump ↔ Attack`).
   - **WYSIWYG UI Canvas Designer** con vista previa en vivo de resoluciones PC (16:9), Steam Deck (16:10), iPhone y Android.
   - **Live Profiler:** Gráfica de ms por subsistema (Render, Física, Scripts, Audio, UI), draw calls, triángulos y memoria VRAM.

---

### Pilar 3 — Gameplay, Física, Animación y Audio AAA (`luro-physics`, `luro-stdlib`, `luro-audio`)
- **Character Controller Físico Real (`rapier3d::KinematicCharacterController` & `rapier2d`):** Colisiones reales contra terreno heightfield, muros, rampas, escaleras, plataformas móviles y empuje de cajas físicas.
- **Animación Esquelética & IK:** Reproducción y blending de animaciones glTF + Foot IK sobre pendientes.
- **Navegación e IA de NPCs:** Generación automática de **NavMesh 3D** y grid A* 2D + **Behavior Trees** (Patrol, Chase, Cover, Attack, Flee).
- **Audio Espacial 3D Real:** Posicionamiento 3D, atenuación por distancia, zonas de reverb, buses (Master/Music/SFX/Voice/UI) y música adaptativa por capas.
- **Sistema de Prefabs con Herencia y Overrides (`.lprefab`):** Igual que Unity Nested Prefabs.

---

### Pilar 4 — Donde Luro SUPERA a Unity y Unreal: IA Nativa Integrada en Todo el Motor (con Mínimo Consumo)

En vez de cobrar créditos por cada prompt o generar código desechable, Luro aplica **4 principios de IA superior**:

1. **Agente de Proyecto con Tool-Calling Real y Transaccional (`luro-ai` v2):**
   - No es solo un generador de scripts: tiene **herramientas tipadas del motor** (`create_entity`, `sculpt_terrain`, `paint_biome`, `set_lighting`, `create_material_wgsl`, `attach_vault_behavior`, `edit_luau_patch`, `build_ui_hud`, `run_smoke_test`, `profile_scene`).
   - Cada turno del Copiloto se agrupa en **1 transacción de Undo** (`Ctrl+Z` revierte todo lo que hizo la IA si no te gustó).
   - Muestra siempre un **Plan + Presupuesto de Tokens** antes de tareas pesadas y prioriza **Resolve-Before-Generate** (0 tokens cuando existe en `stdlib` o el `Luro Vault`).

2. **Pipeline de Generación de Assets Multimodales + Auto-Optimización (Generate Once → Vault):**
   - **Texturas PBR Seamless:** Genera Albedo + deriva/genera Normal, Roughness y AO (vía ComfyUI/Flux local o BYOK) y las indexa en el Luro Vault por material (`"piedra musgosa estilizada"`).
   - **Modelos 3D (`.glb`) + Auto-Pipeline:** Conecta generadores 3D locales (Hunyuan3D/TripoSR/InstantMesh) o APIs BYOK (Tripo/Meshy) → el motor automáticamente normaliza escala (1u = 1m), pivote en la base, genera **LODs**, calcula **colisionador convexo**, aplica compresión y guarda el `.lpkg` en el Vault.
   - **Sprites 2D & Sprite Sheets:** Generación con recorte automático de fondo alfa y empaquetado en atlas.
   - **Audio & Música:** Sintetizador procedural nativo (0 IA) + catálogo CC0 en Vault + generación opcional de música/SFX.

3. **AI World Dressing & Biome Rules (Mundos Ricos sin Gastar Tokens):**
   - El LLM **no** coloca 500 árboles uno por uno: genera únicamente una **Regla de Bioma JSON (200 tokens)** (densidad por pendiente/altura, paletas, caminos, puntos de interés), y **Rust ejecuta colocación determinista** (Poisson Disk Sampling + A* para caminos + alineación a la normal del terreno + GPU Instancing) creando un mapa rico de nivel comercial en < 100 ms.

4. **AI Shader / Material Copilot + AI QA Playtester:**
   - **Shader Copilot:** Escribe/adapta shaders WGSL, los valida instantáneamente con **`naga`** (el compilador oficial de `wgpu`), corrige errores automáticamente y los guarda en el Vault.
   - **AI QA Playtester:** Corre bots en modo headless sobre tu nivel para verificar navegabilidad, colisiones, errores Luau y presupuesto de rendimiento móvil/Steam Deck, entregándote un reporte accionable en el Editor.

5. **Luro Vault Federado (Local SQLite/ONNX + Registro Comunitario Open Source):**
   - Búsqueda semántica real 100% local y offline (embeddings ONNX + BM25) + sincronización con un catálogo Open Source comunitario de paquetes `.lpkg` (shaders, prefabs, rigs, materiales PBR, scripts Luau verificados).

---

## 3. Roadmap Ejecutable por Sprints (De `v0.2` a `v1.0`)

Cada sprint entrega una mejora visual y funcional enorme, compilando y pasando pruebas al final de cada etapa:

### Sprint 1 (`v0.3`) — Salto Visual 3D: Sombras Reales (CSM), PBR con Texturas, glTF Completo & Post-Procesado (Bloom + SSAO)
- [x] Pipeline HDR (`Rgba16Float`) + **Bloom** + **ACES Tone Mapping** + **SSAO real sobre depth buffer**.
- [x] **Cascaded Shadow Maps (CSM)** de 3 cascadas (`texture_depth_2d_array`) con PCF suave + luces Point dinámicas + vista debug *CSM Cascades*.
- [x] **Materiales PBR** con Albedo + Normal Maps procedurales y generador multimodal cacheado en Luro Vault.
- [x] **Importador glTF 2.0 / GLB + GPU Instancing automático por `(Mesh, Material)` + Frustum Culling** (1 draw call por batch instanciado, culling por esfera envolvente y métricas en vivo en Profiler).
- [x] **Skybox físico procedural + IBL hemisférico y especular (Fresnel)** + **Agua animada con reflejo IBL** + **Sistema de Partículas 3D**.
- **Demo verificable:** Una escena 3D con sombras suaves en tiempo real, materiales con relieve (normal maps), reflejo/bloom en cristales, agua animada, partículas y 5,000+ instancias a 120 FPS.

### Sprint 2 (`v0.4`) — Editor Profesional v2: Gizmos 3D Arrastrables, Docking, Cámara Fly, Content Browser & Terrain Sculptor
- [x] Integrar **`egui_dock`** con layouts guardables y paneles separables (15 pestañas acoplables).
- [x] **Gizmos 3D/2D interactivos reales + Arrastre libre estilo *The Sims*** (agarrar cualquier objeto directamente con el mouse sobre el terreno con *grab offset*, seguimiento automático de altura, snap a cuadrícula `Shift`/`Alt`, rotación rápida 45° `Q`/`E` o `,`/`.` y anillo verde/rojo de colocación, conservando flechas XYZ para eje/Y).
- [x] **Jerarquía colapsable en árbol** (carpetas colapsables por categoría, subárboles padre-hijo con `▸`/`▾`, Colapsar/Expandir todo y drag-and-drop para reparentar).
- [x] **Cámara Fly estilo Unreal** (`RMB + WASD/QE`), **multi-selección (`Shift+Click` + Marquee Box + arrastre/duplicado/borrado en grupo)**, `Ctrl+D`, `F`, modos de vista (*Lit/Unlit/Normals/Shadows/CSM Cascades*).
- [x] **Content Browser visual estilo Unreal Content Drawer** con **thumbnails 3D renderizados en GPU (`96×96` offscreen PBR)**, **Drag & Drop** interno y **arrastre directo desde Windows (`.glb`, `.gltf`, `.lprefab`, `.lscene`)** al Viewport 3D y Jerarquía.
- [x] **Brochas de Esculpido de Terreno + Brocha de Follaje 3D (`🌲 Follaje`)** en vivo (`EditableTerrain`, elevar/bajar/suavizar/aplanar + pintura de pinos/rocas/cristales con espaciado Poisson, anillo 3D proyectado en el relieve y Undo atómico).
- [x] **Undo/Redo completo** transaccional (entidades, prefabs y acciones del Copiloto IA con **Live AI Preview**).
- **Demo verificable:** Construir un nivel 3D desde cero esculpiendo montañas, pintando caminos/bosques, arrastrando modelos `.glb` y ajustándolos con gizmos interactivos.

### Sprint 3 (`v0.5`) — Gameplay AAA: Física Real con Terreno, Animación Esquelética glTF, NavMesh, Audio 3D y Editor Luau/UI
- [x] **Character Controller físico real** de Rapier 3D (`KinematicCharacterController` con colisión real, autostep y **wall sliding**) + muestreo de terreno.
- [x] **Animación Esquelética `.glb`** + **Animation Timeline & State Machine visual** (`Idle ↔ Run ↔ HeroSlash` con scrubber de keyframes por hueso y ataque `F` en Play Mode).
- [x] **NavGrid A\* dinámico** (evasión de obstáculos estáticos y pendientes del terreno) integrado con IA de enemigos en Play Mode.
- [x] **UI Canvas Designer visual (WYSIWYG)** con vista previa de **PC 16:9**, **Steam Deck 16:10**, **Android** e **iOS** + overlay vivo e interactivo (controles táctiles) en Play Mode.
- [x] **Editor de código Luau integrado** con validación `--!strict` + sistema de **Prefabs (`.lprefab`)** con herencia de hijos y overrides.
- **Demo verificable:** Juego de acción 3D y platformer 2D con personajes animados glTF, enemigos navegando alrededor de obstáculos, combate, HUD responsive y audio 3D.

### Sprint 4 (`v0.6`) — AI Copilot v2 (Tool-Calling Real + World Dressing + Shader Copilot + Asset Generators + Vault Semántico)
- [x] **Tool-Calling Engine real** en `luro-ai` (JSON tipado con 9 herramientas atómicas para Ollama local + BYOK OpenAI-compatible/Gemini) conectado a **`LiveAiSession`** en 1 transacción Undoable y con fallback automático a 0 tokens.
- [x] **AI World Dressing Determinista:** `BiomeSpec` compacto → colocación Poisson con distancia mínima, filtrado por pendiente, despeje de caminos y relieve compatible con `LiveAiSession` (0 tokens).
- [x] **AI Shader & Material Copilot** con Shader Graph visual por nodos y validación **`naga`** WGSL en vivo.
- [x] **Conectores Multimodales de Assets (Local-First + BYOK):** Texturas PBR Albedo + Normal (`ProceduralZeroCost` $0, ComfyUI local, OpenAI BYOK) cacheadas en Luro Vault.
- [x] **Luro Vault v2:** Motor híbrido offline **Okapi BM25 + embeddings vectoriales 128-d con expansión bilingüe ES/EN**, persistencia automática en disco (`.luro/vault/`) y sincronización de catálogo comunitario `.lpkg` (`catalog.json` + verificación SHA-256).
- **Demo verificable:** Escribir en el chat *"crea una isla volcánica estilizada con templo antiguo, río de lava con shader brillante, 3 guardias patrullando y música ambiental"* → el editor esculpe terreno, genera/reutiliza materiales y shader de lava, coloca assets con biomas y corre **AI QA Playtest** automático.

### Sprint 5 (`v0.8 → v1.0`) — Producción, Profiler y Exportación Comercial (Steam + Android + iOS)
- [x] **Profiler visual CPU/GPU** (FPS, ms, Draw Calls, Instanced Batches, Frustum Culled, Triángulos) integrado en el Editor + **AI QA Playtester** automático.
- [x] **Asset Cooker profesional (`crates/luro-runtime/src/cooker.rs`):** Perfiles por plataforma (`BC7` Desktop / `ASTC-ETC2` Mobile), distancias LOD por plataforma, validación `--!strict` de scripts Luau, bundle **`.lpak` v2 con tabla de streaming (`streaming_index.json`)** y verificación SHA-256.
- [x] **Exportación Comercial Steam** (`steam_appid.txt`, `steam_integration.toml` con Achievements/Cloud Saves/Rich Presence/Steam Input, `depot_build.vdf`, `workshop_mods/` `.lpkg`, `build_steam.sh`).
- [x] **Exportación One-Click Android (`cargo-ndk` + Gradle `compileSdk 35`) e iOS (`Metal` + `XcodeGen` `project.yml`)** con auditoría automática de presupuesto móvil/Steam Deck integrada en CLI y Editor.
- **Demo verificable:** Exportar el mismo juego 3D estilizado y correrlo nativamente en PC/Steam y en un teléfono Android a 60 FPS.

---

## 4. Orden de Ataque Recomendado

Para que notes el salto **más brutal e inmediato** en el Editor al abrirlo:
1. **Primero Sprint 1 (`v0.3` — Gráficos AAA):** Sombras reales (CSM), texturas PBR procedurales con normal maps, Bloom HDR, agua animada, partículas, carga completa de `.glb` con texturas y GPU Instancing. *(Cambiará por completo cómo se ve el motor.)*
2. **Segundo Sprint 2 (`v0.4` — Editor Pro):** `egui_dock`, Gizmos 3D arrastrables con el mouse, Cámara Fly tipo Unreal, Content Browser con drag & drop y Esculpido de Terreno en vivo. *(Cambiará por completo cómo se siente trabajar en el editor.)*
3. **Tercero Sprint 4 (`v0.6` — AI Copilot v2 + Multimodal):** Tool-calling real con LLMs (Ollama/Gemini/OpenAI/Claude), AI World Dressing, AI Shader Copilot validado con `naga` y generación de texturas PBR / modelos 3D `.glb` cacheados en el Luro Vault. *(Esto es lo que pone a Luro por delante de Unity y Unreal.)*
4. **Cuarto Sprint 3 & 5:** Animación esquelética, NavMesh, UI Designer, Profiler y exportación comercial completa a Steam + Android + iOS.
