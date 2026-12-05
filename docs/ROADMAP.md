# Luro Engine — Plan Maestro y Roadmap por Fases

Este documento define el plan ejecutable para construir **Luro Engine** (**Lu**au + **R**ust + **O**pen), un motor open source moderno **2D/3D**, con editor visual manual, exportación a **Steam y Móviles (Android/iOS)** e **IA de mínimo consumo** basada en el **Luro Vault**.

---

## Resumen de Fases

| Fase | Nombre | Hito Verificable ("Demo") |
| :--- | :--- | :--- |
| **Fase 0** | Cimientos, Migración y Workspace | Cargo workspace `luro` compilando, prototipo Go archivado en `legacy/`, formato `.lscene` definido. |
| **Fase 1** | Core ECS + Renderer Unificado 2D/3D (`wgpu`) | Ventana nativa renderizando una escena 2D (sprites/tilemap) y una escena 3D (modelo `.glb` con luz PBR y sombras) a 60+ FPS. |
| **Fase 2** | Editor Visual Manual v1 (`egui`) | Editor acoplable estilo Unity: Hierarchy, Viewport 2D/3D con Gizmos (Move/Rotate/Scale), Inspector editable con Undo/Redo, guardar/cargar `.lscene` y Play/Stop. |
| **Fase 3** | Física 2D/3D, Input, Audio y Scripting Luau | Juego jugable creado con scripts Luau hot-reload, colisiones Rapier 2D/3D, audio espacial y controles por InputMap (teclado + gamepad + touch). |
| **Fase 4** | Biblioteca Determinista (`luro-stdlib`) | Templates jugables sin IA: Platformer 2D, Top-Down 2D y Tercera Persona 3D con cámaras, combate, HUD y generadores procedurales listos. |
| **Fase 5** | Luro Vault & Motor Resolve-Before-Generate | Buscador semántico 100% local (SQLite FTS5 + ONNX) dentro del Editor; arrastrar y reutilizar scripts/prefabs con `manifest.toml` y paquetes `.lpkg`. |
| **Fase 6** | IA en el Editor + Pipeline Zero-to-100 | Prompt contextual (reutilizar → adaptar → generar una vez) + Wizard Zero-to-100 (Prompt → GDS → Escena jugable editable a mano con smoke test). |
| **Fase 7** | Exportación Profesional (Steam + Android + iOS) | `luro build` generando binarios standalone ligeros (`.lpak`) con integración Steamworks + Workshop, APK/AAB Android y proyecto Xcode iOS. |

---

## Detalle por Fase

### Fase 0: Cimientos, Migración y Entorno (Semana 1)
**Objetivo:** Preparar el terreno técnico limpio y reproducible.
- Instalar toolchain Rust (`rustup`, `cargo`, `clippy`, `rustfmt`).
- Archivar el prototipo original (`Luengo v0.1`, Go + Ebiten) en `legacy/go-ebiten/` (y crear tag Git `v0.1-luengo-go`) conservando `assets/` y referencia de `mod/`.
- Crear el Cargo Workspace con la estructura modular (`luro-core`, `luro-render`, `luro-physics`, `luro-audio`, `luro-input`, `luro-scripting`, `luro-stdlib`, `luro-vault`, `luro-ai`, `luro-editor`, `luro-runtime`, `luro-cli`).
- Definir formatos oficiales del proyecto:
  - `luro.toml` (manifiesto de proyecto, targets, plugins, configuración de física 2D/3D).
  - `.lscene` y `.lprefab` (serialización legible con `serde` + RON/TOML).
- Configurar pruebas automatizadas básicas (`cargo test`) y GitHub Actions CI (Windows/Linux/macOS).

**Criterio de Éxito:** `cargo check --workspace` y `cargo test --workspace` pasan en verde.

---

### Fase 1: Core ECS + Renderer 2D/3D Unificado sobre `wgpu` (Semanas 2–4)
**Objetivo:** Tener un motor gráfico real y rápido que domine tanto 2D como 3D desde el primer día.
- **`luro-core`:**
  - ECS con `Entity`, `Name`, `Tag`, `Transform3D` / `Transform2D`, `Parent` / `Children`, `GlobalTransform`.
  - `Scene` cargable/guardable desde disco, `Time` con `FixedTimestep` y `EventBus`.
- **`luro-render` (`wgpu` + `winit`):**
  - Inicialización multi-backend (Vulkan / DX12 / Metal) con manejo de resize y VSync.
  - **Pipeline 2D:** Sprite batcher con texturas PNG/WebP, tint, flip, UV rect (sprite sheets), ordenamiento por Z/capa, cámara ortográfica 2D con zoom y pan.
  - **Pipeline 3D:** Cargador **glTF 2.0 / GLB** (`gltf` crate), mallas indexadas, materiales PBR (albedo, metallic, roughness, normal map), cámara en perspectiva 3D, luz direccional + shadow map básico + skybox/color ambiente.
  - Primitivas 3D integradas (cubo, esfera, plano, cápsula) para prototipado inmediato sin assets externos.
  - Líneas y grid debug (grid infinito en plano XZ para 3D o XY para 2D).

**Criterio de Éxito:** Ejecutar dos escenas de ejemplo (`demo_2d.lscene` y `demo_3d.lscene`) renderizando fluidamente a 60+ FPS en la misma arquitectura.

---

### Fase 2: Editor Visual Manual v1 (`luro-editor`) (Semanas 5–7)
**Objetivo:** Un editor donde puedas construir y editar escenas 2D y 3D cómodamente a mano, estilo Unity.
- Integrar `egui` + `egui_dock` + `egui-wgpu` renderizando la escena a una textura de viewport dedicada (render-to-texture).
- **Paneles base:**
  - **Scene Hierarchy:** Crear/eliminar/renombrar entidades, drag & drop para emparentar padre-hijo, crear desde primitivas/prefabs.
  - **Viewport 2D/3D:** Cámara de editor (orbit/fly en 3D, pan/zoom en 2D), selección con clic (raycasting), **Gizmos interactivos** (Translate, Rotate, Scale con snap opcional a grid).
  - **Inspector:** Edición en vivo de Transform, cámara, luces, sprites, materiales y componentes; añadir/quitar componentes.
  - **Asset Browser:** Navegar carpetas del proyecto, arrastrar `.png` / `.glb` / `.lprefab` al viewport.
  - **Console:** Logs filtrables por nivel (`Info`, `Warn`, `Error`).
- **Sistema de Comandos (Undo / Redo):** `Ctrl+Z` / `Ctrl+Y` sobre movimientos, ediciones de propiedades y creación/borrado de entidades.
- **Play / Pause / Stop en Editor:** Clona el estado de la escena en memoria al pulsar *Play* y lo restaura intacto al pulsar *Stop* (exactamente como Unity).

**Criterio de Éxito:** Crear una escena 3D o 2D desde cero usando solo el editor, mover/escalar objetos con gizmos, guardarla en `.lscene`, cerrarla y volverla a abrir idéntica.

---

### Fase 3: Física 2D/3D, Input, Audio y Scripting Luau (Semanas 8–10)
**Objetivo:** Dar vida e interactividad completa a las escenas.
- **`luro-physics`:**
  - Integración de `rapier2d` y `rapier3d` con sincronización automática al ECS en `FixedUpdate`.
  - Componentes: `RigidBody` (Dynamic, Static, Kinematic), `Collider` (Box, Circle/Sphere, Capsule, Mesh/Heightfield), `CharacterController`, `Trigger`.
  - API de Raycast y eventos de colisión (`on_collision_enter`, `on_trigger_enter`).
  - Visualización wireframe de colisionadores en el Editor.
- **`luro-input`:**
  - `InputMap` basado en acciones configurables en `luro.toml` (soporte teclado, mouse, gamepad vía `gilrs`, y eventos touch).
  - Emulador de pantalla táctil (Virtual Joystick + botones) previsualizable dentro del Editor.
- **`luro-audio`:**
  - Reproducción 2D y espacial 3D con `kira`, buses (`Master`, `Music`, `SFX`, `UI`) y sintetizador procedural de SFX básicos.
- **`luro-scripting` (Luau via `mlua`):**
  - Entorno sandbox seguro con presupuesto de ejecución por frame.
  - Bindings limpios a `Entity`, `Transform`, `Physics`, `Input`, `Audio`, `Scene`, `Events`, `UI`.
  - **Hot-Reload automático** al guardar un `.luau`.
  - Reflexión automática de `Config` de Luau hacia el **Inspector** del Editor.

**Criterio de Éxito:** Un prototipo jugable 3D y uno 2D impulsados 100% por física Rapier + scripts Luau editables con hot-reload y sonidos.

---

### Fase 4: Biblioteca Determinista Profesional (`luro-stdlib`) (Semanas 11–13)
**Objetivo:** Construir el arsenal de ingeniería incrustada que elimina el 80% de la necesidad de generar código con IA.
- **Controladores y Cámaras verificados:**
  - 2D: Platformer (coyote time, jump buffer), Top-Down 8 direcciones, Twin-Stick, Cámara Follow + Screen Shake.
  - 3D: Tercera Persona (TPS + cámara orbital con colisión de muros), Primera Persona (FPS), Cámara Isométrica/RTS.
- **Sistemas de Gameplay composables:**
  - `Health & Damage`, `Hitbox / Hurtbox`, `Inventory`, `Dialogue Tree`, `FSM / AI Patrol-Chase-Attack`, `Collectible / Score`, `Wave Spawner`, `Save / Load JSON`.
- **UI Runtime (In-Game):**
  - Canvas escalable por resolución/aspect ratio (PC 16:9, Ultrawide, Steam Deck, Móvil vertical/horizontal con safe-area).
  - Widgets base: Panel, Texto, Imagen, Botón, Barra de progreso (vida/maná), Grid de inventario, Controles táctiles automáticos.
- **Módulo Procedural (0 IA):**
  - Ruido Perlin/Simplex, generador de heightmaps/terreno 3D, generador de mapas/dungeons 2D, sistema de partículas 2D/3D (fuego, polvo, chispas, lluvia).
- **Plantillas de Proyecto (`luro new --template ...`):** `empty-2d`, `empty-3d`, `platformer-2d`, `topdown-rpg-2d`, `action-tps-3d`, `fps-3d`.

**Criterio de Éxito:** Crear 3 mini-juegos distintos (Platformer 2D, Top-Down 2D, Acción 3D) ensamblando solo componentes de `luro-stdlib`, con **0 líneas escritas por IA**.

---

### Fase 5: Luro Vault & Motor "Resolve-Before-Generate" (Semanas 14–16)
**Objetivo:** Implementar la memoria reutilizable semántica que garantiza mínimo consumo de IA.
- **`luro-vault`:**
  - Esquema `manifest.toml` para scripts, prefabs, materiales, shaders, sprites, modelos 3D y audio.
  - Base de datos local **SQLite + FTS5** + índice vectorial con **embeddings ONNX locales** (100% offline, 0 costo).
  - Búsqueda híbrida (Exact Capability + BM25 + Vector Similarity) con explicación de score.
  - Empaquetado e importación de paquetes `.lpkg` con checksums y dependencias.
  - Auto-indexación de toda `luro-stdlib` y catálogo inicial de assets CC0/MIT.
- **Integración en el Editor:**
  - Pestaña **Luro Vault** en el Editor con búsqueda en lenguaje natural (ej. *"movimiento 3D con cámara orbital"*) y drag & drop directo a la escena o entidad.
  - Botón *"Promover al Vault"* para guardar cualquier prefab/script propio como bloque reutilizable futuro.
- **Registry Open Source Comunitario (v1):**
  - Sincronización ligera con un índice JSON/Git público para descargar paquetes comunitarios verificados bajo demanda.

**Criterio de Éxito:** Consultar una capacidad en lenguaje natural, resolver el script/prefab existente localmente en < 50 ms sin conexión a internet y arrastrarlo a una escena funcionando al instante.

---

### Fase 6: Integración IA en el Editor + Modo Zero-to-100 (Semanas 17–20)
**Objetivo:** Habilitar tanto el trabajo artesanal asistido por prompts como la creación de juegos completos Zero-to-100 con mínimo gasto de IA.
- **`luro-ai` (Agnóstico Local-First):**
  - Adaptadores unificados: **Ollama / llama.cpp** (local) + **BYOK** (Gemini, Claude, OpenAI) + hooks para generadores de imagen/3D locales (ComfyUI/Flux) o API.
  - **Motor Resolve-Before-Generate (RBG):**
    - Nivel 0 (`stdlib`) → Nivel 1 (`Vault` reuse, 0 tokens) → Nivel 2 (`Adapt/Patch`, tokens mínimos) → Nivel 3 (`Generate Once` + validación + promoción automática al Vault).
  - **Validador Headless (`Quality Gate`):**
    - Verifica sintaxis y tipos Luau (`--!strict`), ejecuta simulación headless por N frames, detecta errores de runtime y aplica auto-parche acotado (máx. 2 intentos).
- **UX en el Editor:**
  - **AI Prompt Bar contextual:** Selecciona una entidad o carpeta y pide *"añade un efecto de dash con partículas azules"* → el editor muestra el plan RBG (*"Reutilizado: TPS Controller | Generado nuevo: Dash Ability (~350 tokens) | Guardado en Vault"*).
  - **Wizard Zero-to-100 ("AI Director"):**
    1. Prompt del usuario → genera **Game Design Spec** revisable/editable.
    2. Muestra desglose de reutilización (ej. *82% Stdlib/Vault, 18% nuevo*) y presupuesto estimado.
    3. Genera solo deltas y assets faltantes en paralelo.
    4. Ensambla escenas `.lscene`, prefabs y HUD PC+Móvil.
    5. Corre smoke test headless y abre el juego completo listo para jugar y editar manualmente.

**Criterio de Éxito:** Generar un juego 2D o 3D jugable desde 1 prompt, verificar en métricas que la segunda vez que se solicita un género similar el consumo de tokens cae drásticamente gracias al Vault, y editar el resultado manualmente en el Editor.

---

### Fase 7: Empaquetado y Exportación Multiplataforma — Steam & Mobile (Semanas 21–24)
**Objetivo:** Llevar cualquier juego hecho en Luro a tiendas reales con rendimiento comercial.
- **`luro-runtime` (Standalone):**
  - Binario limpio sin `egui` ni herramientas de editor (tamaño reducido y arranque rápido).
- **Asset Cooker & `.lpak`:**
  - Empaquetado comprimido, compilación de bytecode Luau y transcodificación de texturas por target (BC7 para PC, ASTC/ETC2 para móvil).
- **Target Steam (Windows / Linux / SteamOS / macOS):**
  - Integración modular con `steamworks-rs` (Achievements, Cloud Saves, Rich Presence, Steam Input, Workshop para mods `.lpkg`).
  - `luro build --target steam-windows | steam-linux | steam-macos`.
- **Target Mobile (Android & iOS):**
  - Plantilla Gradle + `cargo-ndk` para compilar APK y AAB firmados (`luro build --target android`).
  - Plantilla Xcode + backend Metal (`luro build --target ios`).
  - Activación automática de controles táctiles, safe areas y perfiles de calidad gráfica.
- **Profiler de Producción:** Medición de CPU/GPU frame time, draw calls, memoria RAM/VRAM y batería.

**Criterio de Éxito:** Exportar un mismo juego 3D/2D a un ejecutable listo para Steam (Windows/Linux) y a un APK ejecutable en Android con controles táctiles funcionales.

---

## Plan de Arranque Inmediato (Siguiente Paso tras Aprobación)

Al aprobar este plan, ejecutaremos el **Sprint 1 (Fase 0 + Cimiento de Fase 1)**:
1. Verificar/instalar toolchain de Rust (`rustup` + `cargo`).
2. Archivar el prototipo Go (`Luengo v0.1`) en `legacy/go-ebiten/` sin perder historial.
3. Inicializar el Cargo Workspace (`Cargo.toml` y crates `luro-*`).
4. Implementar `luro-core` (ECS + Transform 2D/3D + Scene `.lscene`) y `luro-render` (ventana `winit` + `wgpu` dibujando grid 3D + primer cubo PBR + sprite 2D).
5. Dejar un comando único `cargo run -p luro-editor` que abra la ventana nativa de **Luro Engine**.
