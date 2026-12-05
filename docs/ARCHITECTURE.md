# Luro Engine — Arquitectura Técnica Maestra

> **Misión:** Construir **Luro** (**Lu**au + **R**ust + **O**pen), un motor de desarrollo de videojuegos moderno, **Open Source**, **2D y 3D**, con flujo de trabajo profesional estilo Unity, exportación nativa a **Steam (PC/Linux/macOS)** y **Móviles (Android/iOS)**, editor visual manual completo e **IA integrada de mínimo consumo** basada en ingeniería determinista y reutilización semántica (*Generate Once, Reuse & Adapt*).

---

## 1. Principios Rectores de Diseño

1. **Motor Profesional Primero, IA Como Copiloto:** El 100% de cualquier juego creado en Luro Engine debe poder abrirse, editarse, depurarse y exportarse **sin IA**. Los archivos de escena (`.lscene`), prefabs (`.lprefab`), scripts (`.luau`) y materiales (`.lmat`) son formatos abiertos, legibles y compatibles con Git.
2. **Determinismo Antes que Generación:** La física, cámaras, controladores de personajes, pathfinding, máquinas de estado, audio, UI y pipelines de renderizado son código nativo profesional mantenido en el motor (`luro-stdlib`), **nunca** regenerado por un LLM.
3. **Generate Once, Reuse & Adapt:** Antes de invocar un modelo generativo, el motor consulta el **Luro Vault** (local + catálogo Open Source comunitario) mediante búsqueda híbrida local (texto + embeddings). Si algo ya existe, se reutiliza o adapta con cambios mínimos. Si se genera algo nuevo, se valida y se almacena en el Vault para uso futuro.
4. **Rendimiento Nativo Sin Pausas de GC:** El core corre en **Rust** con renderizado moderno sobre **`wgpu`** (Vulkan, DirectX 12, Metal, OpenGL ES 3), logrando alto rendimiento constante tanto en PC/Steam Deck como en smartphones de gama media.
5. **Un Solo Proyecto, Múltiples Plataformas:** Abstracciones unificadas para entrada (teclado/mouse/gamepad/touch), escalado de UI, perfiles gráficos y empaquetado de assets para compilar a Desktop (Steam) y Mobile (Android/iOS) desde el mismo proyecto.

---

## 2. Stack Tecnológico Definido

| Capa | Tecnología Elegida | Justificación |
| :--- | :--- | :--- |
| **Lenguaje Core** | **Rust** (Edition 2024 / Cargo Workspace) | Rendimiento tipo C++, seguridad de memoria, sin Garbage Collector, excelente soporte cross-compile (Windows, Linux, macOS, Android NDK, iOS). |
| **Gráficos 2D/3D** | **`wgpu` + `winit`** | API moderna multiplataforma sobre Vulkan, DX12, Metal y GLES3. Permite un pipeline unificado 2D y 3D con shaders WGSL portables. |
| **ECS & Escenas** | **`hecs` / ECS Data-Oriented propio + `serde`** | Ligero, rápido, serializable en `.lscene` / `.lprefab` (RON/TOML), fácil de inspeccionar desde el editor y exponer a scripts. |
| **Física 2D y 3D** | **`rapier2d` y `rapier3d`** | Física determinista en Rust puro, rigid bodies, character controllers, raycasts, triggers, joints y excelente rendimiento móvil. |
| **Scripting** | **Luau vía `mlua`** | Evolución moderna de Lua (tipado gradual, sandbox seguro, rendimiento muy alto, hot-reload). Conserva el legado Lua del prototipo original (`Luengo v0.1`). |
| **Audio** | **`kira` + `cpal`** | Audio 2D y espacial 3D, mixers/buses, streaming OGG/WAV/MP3, crossfades, y soporte móvil/desktop. |
| **Editor UI** | **`egui` + `egui_dock` + `egui-wgpu`** | Editor nativo embebido directamente sobre el mismo renderer `wgpu`: arranque instantáneo, 60+ FPS, paneles acoplables estilo Unity/Godot. |
| **Asset Store / Índice Local** | **SQLite (`rusqlite` + FTS5) + Embeddings ONNX locales** | Búsqueda semántica y por palabras clave **100% local, offline y gratuita** para el Luro Vault. |
| **IA Orquestador** | **Agnóstico Local-First** (Ollama, `llama.cpp`, BYOK Gemini/Claude/OpenAI, ComfyUI/Procedural) | Sin vendor lock-in; permite trabajar 100% local o combinar con modelos cloud solo cuando aporta valor creativo. |
| **Steam & Mobile** | **`steamworks-rs`**, **`cargo-ndk` (Android)**, **Xcode/Metal (iOS)** | Exportación real lista para tiendas (Steam, Google Play, App Store). |

---

## 3. Estructura del Cargo Workspace (Arquitectura Modular)

```text
luro/
├── Cargo.toml                  # Workspace raíz
├── crates/
│   ├── luro-core/              # ECS, Transform 2D/3D, Scene, Prefab, Events, Serialization, Time
│   ├── luro-render/            # Renderer wgpu unificado (2D Sprites/Tilemaps + 3D PBR/glTF + Gizmos)
│   ├── luro-physics/           # Integración unificada Rapier 2D y Rapier 3D + Debug Draw
│   ├── luro-audio/             # Motor de audio 2D/3D, buses, streaming y sintetizador procedural SFX
│   ├── luro-input/             # Action Input Map (Teclado, Mouse, Gamepad, Touch + Virtual Controls)
│   ├── luro-scripting/         # Runtime Luau (mlua), Sandbox, Hot-Reload, ECS/Engine Bindings
│   ├── luro-stdlib/            # Biblioteca determinista de sistemas/componentes y scripts Luau base
│   ├── luro-vault/             # Semantic Asset & Capability Store (SQLite + FTS5 + Embeddings + .lpkg)
│   ├── luro-ai/                # Router agnóstico, Resolve-Before-Generate, AI Director Zero-to-100
│   ├── luro-editor/            # Editor visual nativo (egui_dock, Viewport, Gizmos, Inspector, Vault UI)
│   ├── luro-runtime/           # Player standalone ligero (sin código del editor) para builds finales
│   └── luro-cli/               # CLI: luro new, edit, play, vault, build (steam / android / ios)
├── stdlib_assets/              # Scripts Luau, shaders WGSL, materiales y prefabs base incluidos
├── templates/                  # Plantillas de exportación (Steam, Android Gradle, iOS Xcode)
├── docs/                       # Documentación técnica y roadmap
└── legacy/                     # Archivo histórico del prototipo v0.1 (Luengo: Go + Ebiten)
```

---

## 4. Arquitectura de Subsistemas Clave

```mermaid
flowchart TB
    subgraph Editor["luro-editor (egui + Viewport wgpu)"]
        Hierarchy["Scene Hierarchy & Prefabs"]
        Viewport["2D / 3D Viewport + Gizmos"]
        Inspector["Component Inspector (Undo/Redo)"]
        VaultUI["Luro Vault Browser"]
        AIDock["AI Prompt Bar & Zero-to-100 Director"]
    end

    subgraph AI["Capa Inteligente (Costo Mínimo)"]
        RBG["Resolve-Before-Generate Engine"]
        Vault["luro-vault (SQLite FTS5 + Vector Local)"]
        Providers["Model Router (Local Ollama / BYOK Cloud / Procedural)"]
    end

    subgraph Engine["Core del Motor (luro-runtime)"]
        Core["luro-core (ECS, Scenes, Prefabs, Events)"]
        Stdlib["luro-stdlib (Sistemas Deterministas 2D/3D)"]
        Render["luro-render (wgpu 2D + 3D PBR)"]
        Physics["luro-physics (Rapier 2D/3D)"]
        Audio["luro-audio (Kira 2D/3D + Synth)"]
        Input["luro-input (PC / Gamepad / Touch)"]
        Script["luro-scripting (Luau Sandbox + Hot-Reload)"]
    end

    subgraph Targets["Exportación Multiplataforma"]
        Steam["Steam (Win / Linux / macOS + Steamworks)"]
        Mobile["Mobile (Android APK/AAB + iOS Metal)"]
    end

    AIDock --> RBG
    RBG --> Stdlib
    RBG --> Vault
    RBG --> Providers
    VaultUI --> Vault
    Editor --> Engine
    Engine --> Targets
```

### 4.1 Core & ECS (`luro-core`)
- **Modelo de Datos Unificado 2D/3D:**
  - Todas las entidades poseen `Transform3D` (`position: Vec3`, `rotation: Quat`, `scale: Vec3`) y un alias ergonómico `Transform2D` (plano XY + Z como profundidad/layer). Esto evita duplicar el motor en dos motores separados.
  - Jerarquía padre-hijo (`Parent`, `Children`, `GlobalTransform`) con actualización en orden topológico.
- **Escenas y Prefabs:**
  - `.lscene`: Archivo declarativo (RON/TOML) con lista de entidades, componentes, referencias a prefabs, overrides de propiedades y configuración de iluminación/física.
  - `.lprefab`: Sub-árbol reutilizable con herencia de propiedades (si cambias el prefab base, se propaga a instancias salvo propiedades sobrescritas).
- **Game Loop Determinista:**
  - `FixedUpdate` (ej. 60 Hz constantes para física y lógica determinista).
  - `Update(dt)` (animaciones, cámara, input, scripts de presentación).
  - `Render` (interpolación de transforms para fluidez a 120/144Hz).

### 4.2 Renderer Unificado 2D/3D (`luro-render`)
Construido sobre **`wgpu`** con un **Render Graph** configurable por proyecto y perfil de plataforma:
- **Modo 2D de Primera Clase:**
  - Sprite Batching automático por atlas/textura (miles de sprites en pocos draw calls).
  - Soporte nativo de **Tilemaps** (LDtk / Tiled / editor interno), **Sprite Sheets / Animaciones**, **Iluminación 2D** y ordenación por capas (`SortingLayer` + `OrderInLayer` / Y-sort).
- **Modo 3D Moderno:**
  - Carga nativa de **glTF 2.0 / GLB** (mallas, materiales PBR Metallic-Roughness, esqueletos, animaciones).
  - Iluminación PBR (Directional + Cascaded Shadow Maps, Point, Spot, Ambient/IBL Skybox).
  - Shaders personalizables en **WGSL** (PBR, Toon/Cel-shading, Unlit, Agua, Follaje).
  - Frustum culling, GPU instancing y LODs para mantener 60 FPS en móvil y Steam Deck.
- **Herramientas de Editor en GPU:**
  - Grid infinito 2D/3D, gizmos de traslación/rotación/escala, outlines de selección y object picking por raycast o ID buffer.

### 4.3 Física, Input y Audio
- **Física (`luro-physics`):**
  - Modo de escena `PhysicsMode::D2` (Rapier2D) o `PhysicsMode::D3` (Rapier3D), seleccionable por escena/proyecto.
  - Incluye `CharacterController` profesional (manejo de rampas, escaleras, autostep, snap-to-ground, coyote time opcional en 2D).
- **Input (`luro-input`):**
  - Mapeo por **Acciones** (`"Move"`, `"Jump"`, `"Attack"`, `"Interact"`), nunca teclas hardcodeadas.
  - Un mismo juego responde automáticamente a Teclado+Mouse, Gamepad (XInput/DualSense/Steam Input) y **Controles Táctiles en Pantalla** (virtual joystick + botones configurables) cuando se ejecuta en Android/iOS.
- **Audio (`luro-audio`):**
  - Canales separados (`Master`, `Music`, `SFX`, `UI`, `Ambience`).
  - Atenuación espacial 3D para juegos 3D.
  - **Mini-sintetizador procedural integrado** (estilo retro/sfxr + ruido filtrado) para generar efectos básicos instantáneos con 0 consumo de IA.

### 4.4 Scripting Luau (`luro-scripting`)
- **Luau** ofrece velocidad superior a Lua 5.1/5.4, anotaciones de tipo opcionales (que ayudan enormemente a validar código generado o adaptado por IA antes de ejecutarlo) y aislamiento seguro para mods y **Steam Workshop**.
- **Hot-Reload en Vivo:** Modificar un `.luau` recarga el comportamiento manteniendo el estado serializable de la escena.
- **Ciclo de Vida Estándar de Script (Component Script):**
  ```luau
  --!strict
  export type Config = {
      speed: number,
      jump_force: number,
  }

  local Controller = {}

  function Controller.on_start(self, ctx) end
  function Controller.on_fixed_update(self, ctx, dt: number) end
  function Controller.on_update(self, ctx, dt: number) end
  function Controller.on_collision(self, ctx, other_entity_id: number) end

  return Controller
  ```
- Las propiedades de `Config` se reflejan automáticamente en el **Inspector visual** del Editor (igual que `[SerializeField]` en Unity o `@export` en Godot).

### 4.5 Biblioteca Determinista Embebida (`luro-stdlib`)
Es la pieza clave para no reinventar la rueda ni gastar tokens de IA en fundamentos:
- **Controladores:** `TopDown2DController`, `Platformer2DController` (coyote time, jump buffer, wall slide), `ThirdPerson3DController`, `FirstPerson3DController`, `VehicleBasicController`, `IsometricController`.
- **Cámaras:** `Follow2DCamera` (smooth damp, deadzone, screen shake), `OrbitTPSCamera` (collision avoidance), `FPSCamera`, `FixedAngleCamera`.
- **Sistemas de Gameplay:** `HealthDamage`, `InventorySlots`, `DialogueRunner`, `QuestTracker`, `StateMachine (FSM)`, `SpawnerWave`, `Collectible`, `CheckpointSaveSystem`, `NavAgent (A* 2D / NavMesh 3D)`.
- **Generadores Procedurales (0 IA):** Ruido Perlin/Simplex/Worley, generador de terreno heightmap 3D, generador de dungeons/salas 2D (BSP / Wave Function Collapse), paleta de colores armónica, texturas procedurales básicas y SFX procedurales.
- **UI Runtime:** HUD (barra de vida, puntaje, minimapa), menú principal, pausa, inventario grid, cuadro de diálogo, controles touch móviles.

---

## 5. Arquitectura del Editor Manual (`luro-editor`)

Editor nativo acoplable (`egui_dock`) inspirado en la claridad de Unity + Godot:
- **Barra Superior:** Play / Pause / Step / Stop, selector de modo **2D / 3D**, botones de Gizmo (Mover / Rotar / Escalar / Local vs World), botón **Build & Export** y **AI Director**.
- **Panel Izquierdo — Hierarchy:** Árbol de entidades y prefabs de la escena activa, búsqueda rápida, crear/duplicar/agrupar.
- **Centro — Viewport Interactivo:** Renderizado `wgpu` a máxima resolución con selección directa, gizmos manipulables, cámara libre (WASD + clic derecho en 3D, pan/zoom en 2D), toggle de wireframes de física y estadísticas FPS/Draw Calls.
- **Panel Derecho — Inspector:** Edición manual de Transform, componentes nativos, materiales y propiedades exportadas de scripts Luau. Sistema completo de **Undo / Redo (Command Pattern)**.
- **Panel Inferior (Tabs):**
  - **Project / Assets:** Explorador de archivos del proyecto con previsualización.
  - **Luro Vault (Smart Reuse Store):** Buscador semántico local y comunitario. Arrastra un controlador 3D, un enemigo o un material directo a la escena.
  - **AI Studio / Prompt Bar:** Generar o adaptar assets puntuales (mostrando siempre si reutilizó del Vault, adaptó o generó nuevo + consumo exacto de tokens = 0 cuando reutiliza).
  - **Console & Profiler:** Logs de motor/Luau, stack traces clicables, frame time y uso de memoria.

---

## 6. Arquitectura de Exportación (Steam & Mobile)

El binario del editor **nunca** se envía al jugador final. Al exportar, `luro-cli` (`luro build`) compila/empaqueta contra `luro-runtime`:

### 6.1 Empaquetado de Assets (`.lpak`)
- Conversión automática por plataforma:
  - Texturas: PNG/JPG → **BC7** (Desktop) o **ASTC / ETC2** (Android/iOS) con mipmaps precalculados.
  - Audio: WAV → OGG/Opus comprimido según perfil.
  - Escenas/Prefabs: Compilación a formato binario rápido (bincode/postcard) para carga instantánea en producción.
  - Scripts Luau: Compilación a bytecode Luau para arranque veloz.

### 6.2 Steam (Windows, Linux/SteamOS, macOS)
- Integración opcional activable en `luro.toml` (`[export.steam] app_id = ...`):
  - **Steamworks SDK** (`steamworks-rs`): Logros, Steam Cloud, Rich Presence, Leaderboards, Steam Input.
  - **Steam Workshop Nativo:** Los mods son paquetes `.lpkg` (assets + scripts Luau en sandbox) compatibles directamente con el Luro Vault.
  - Generación automática de estructura lista para `steamcmd` / depots.

### 6.3 Mobile (Android & iOS)
- **Android:** Generación de proyecto Gradle + compilación cruzada Rust vía `cargo-ndk` (`arm64-v8a`, `armeabi-v7a`) → APK de prueba o **AAB** firmado para Google Play.
- **iOS:** Generación de proyecto Xcode + compilación a librería estática (`aarch64-apple-ios`) sobre backend **Metal** → IPA para TestFlight / App Store.
- **Adaptación Móvil Automática:**
  - Activación de overlay de controles táctiles mapeados al `InputMap`.
  - Safe areas (notches/islas dinámicas).
  - Perfiles de calidad gráfica (sombras, resolución dinámica, límite 30/60 FPS).

---

## 7. Transición desde el Prototipo Original (`Luengo v0.1` en Go + Ebiten)

El repositorio nació como **Luengo Engine** (Lua + Go), un prototipo funcional 2D en Go (`v0.1`) que validó la visión inicial (entidades, cámara, editor básico, Lua mods). Al evolucionar hacia **Luro Engine** (**Lu**au + **R**ust + **O**pen) para soportar 2D/3D + Steam + Mobile sin limitaciones de un renderer 2D-only ni pauses de GC:
1. Se conservará el prototipo original intacto en `legacy/go-ebiten/` (y etiquetado en Git como `v0.1-luengo-go`) como referencia histórica.
2. Los assets y ejemplos de gameplay (`assets/`, lógica de `mod/`) se migrarán como el primer proyecto de ejemplo en Luau para **Luro Engine**.
3. Todo nuevo desarrollo del motor ocurrirá en el workspace Rust (`crates/`).
