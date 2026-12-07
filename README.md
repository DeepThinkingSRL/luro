# Luro Engine

**Luro Engine** (**Lu**au + **R**ust + **O**pen) es un motor de desarrollo de videojuegos moderno, **Open Source**, **2D y 3D**, diseñado con flujo de trabajo profesional estilo Unity / Unreal Engine 5, exportación multiplataforma (**Steam** y **Móviles Android/iOS**) e **IA integrada Local-First de mínimo consumo** basada en reutilización determinista (*Generate Once, Reuse & Adapt*).

---

## Características Principales

- **Renderer AAA 2D & 3D (`Rust` + `wgpu`):**
  - Cook-Torrance GGX PBR real, **Cascaded Shadow Maps (CSM 3 cascadas 2048px con Poisson PCF)**, **SSAO** en depth buffer, **HDR Bloom**, **FXAA 3.11**, **MSAA 4x** con Depth Resolve, **Skybox HDRI `Rgba16Float` IBL** y hasta **128 luces dinámicas (SSBO)**.
  - **GPU Instancing automático** + **Frustum Culling** + **Auto-LOD por distancia** + **Viento en Vertex Shader** + **Splatting multi-capa de terreno** + **Agua animada Fresnel** + **Emisores de Partículas GPU por entidad** (`Fuego`, `Magia`, `Chispas`, `Humo`, `Lluvia`).
  - **Cargador glTF 2.0 / GLB completo** (jerarquía de nodos, materiales PBR, texturas Albedo/Normal embebidas y **GPU Hardware Skeletal Skinning** de 64 huesos).
  - **2D de Primera Clase:** animación por **Sprite Sheet** en GPU (`sheet_cols`/`sheet_rows`/`anim_fps`), brocha Tilemap 2D y colisiones reales para plataformas elevadas y mazmorras top-down.

- **Editor Visual Estilo Unreal Engine 5 (`egui` + `egui_dock`):**
  - **16 pestañas dockeables:** Viewport 2D/3D, Jerarquía en árbol con `+ Crear` de 1 clic, Inspector completo (`+ Añadir Componente`, Materiales `.lmat`, Prefabs `.lprefab`, Partículas GPU, Sprite Sheets), Content Browser con **miniaturas 3D en GPU** y drag & drop desde el sistema, **Visual Blueprints → Luau `--!strict`** (`.lblueprint`), **Shader Graph visual validado con `naga`**, **UI Canvas Designer WYSIWYG** (PC / Steam Deck / Android / iOS), **Animador Esquelético**, Escultor de Terreno + Brocha de Follaje, Editor Luau, Profiler & QA IA, Luro Vault y Export Manager.
  - **Arrastre libre estilo *The Sims***, Gizmos XYZ diferenciados (Translate/Rotate/Scale), multi-selección/Marquee, Cámara Fly Unreal, **Audio Mixer por buses + banda sonora procedural**, y **Controles Reasignables** (`controls.json`).

- **Gameplay AAA Incorporado (`luro-stdlib` + `luro-physics` + `luro-scripting`, 0 tokens IA):**
  - Física **Rapier 2D/3D** con `KinematicCharacterController` (wall sliding) + `HeightField` sincronizado con el terreno esculpido + **NavGrid A\*** dinámico.
  - Combate melee y proyectiles plasma, **Behavior Trees multifase** (`luro.ai.boss_guardian`), **Diálogos interactivos con Tienda de mejoras** (`[1]`/`[2]`/`[3]`), Inventario & Pociones (`[Q]`), Tracker de Misiones, **Portales Multinivel**, **Checkpoints con Respawn**, **Camera Shake** y **Popups flotantes 3D**.
  - **VM Luau sandboxed (`piccolo`)** con estado persistente, hot-reload desde disco y compilador visual de Blueprints.

- **Copiloto IA Local-First (0 tokens por defecto — *Generate Once, Reuse & Adapt*):**
  - **Live AI Preview** paso a paso en el Viewport con **Terminar Ya / Aceptar / Revertir** y Undo atómico.
  - **AI Tool-Calling JSON** (Ollama local `$0` o BYOK OpenAI/Gemini/DeepSeek) + **World Dressing determinista** + **Luro Vault v2** (Okapi BM25 + embeddings 128-d bilingües offline + paquetes `.lpkg` verificados por SHA-256).

- **Un Proyecto, Múltiples Tiendas (`luro-runtime` + `luro-cli`):**
  - **Asset Cooker v2** (`.lpak` v2 con tabla de streaming, perfiles `BC7`/`ASTC-ETC2` y auditoría de presupuesto móvil/Steam Deck), **SteamPlatform** (Achievements, Rich Presence, Steam Cloud QuickSave `F5`/`F9`), y exportadores One-Click para **Steam**, **Android (`cargo-ndk` + Gradle)** e **iOS (`Metal` + XcodeGen)**.

---

## Estructura del Workspace

```text
luro/
├── Cargo.toml                  # Workspace Rust (12 crates)
├── crates/
│   ├── luro-core/              # ECS, Transform 2D/3D, .lscene, .lprefab, .lmat, ParticleEmitter, UiCanvas
│   ├── luro-render/            # Pipeline 2D/3D wgpu (GGX PBR, CSM, SSAO, HDRI, Skinning, glTF 2.0, Shader Graph)
│   ├── luro-physics/           # Rapier 2D/3D (HeightField, KinematicCharacterController) + NavGrid A*
│   ├── luro-audio/             # Audio espacial 3D, Mixer por buses, SFX de combate y música procedural
│   ├── luro-input/             # Action InputMap reasignable (PC, Gamepad, Touch + controls.json)
│   ├── luro-scripting/         # VM Luau sandbox (piccolo), estado persistente, hot-reload y Visual Blueprints
│   ├── luro-stdlib/            # Controladores 2D/3D, Combate, Behavior Trees, Bosses, Tienda, Portales, Checkpoints
│   ├── luro-vault/             # Luro Vault v2 (BM25 + embeddings 128-d offline + catálogo .lpkg)
│   ├── luro-ai/                # AI Tool-Calling JSON, World Dressing, Multimodal PBR/3D y QA Playtester
│   ├── luro-editor/            # Editor visual UE5-class (egui_dock, 16 pestañas, Live AI Preview)
│   ├── luro-runtime/           # Runtime standalone wgpu + Asset Cooker v2 + SteamPlatform + SaveGameSlot
│   └── luro-cli/               # CLI (`luro doctor`, `new`, `play`, `vault`, `generate`, `smoke`, `build`)
├── examples/
│   ├── luro_chronicles/        # Campaña RPG 3D multinivel (Valle <-> Ciudadela del Titán Boss + Blueprint)
│   ├── adventure_3d/           # Aventura 3D estilizada
│   └── platformer_2d/          # Plataformas 2D con colisiones y HUD móvil
├── docs/
│   ├── ARCHITECTURE.md         # Arquitectura técnica maestra
│   ├── PRO_ENGINE_MASTERPLAN.md # Plan de ingeniería Pro v0.3 -> v1.0
│   ├── ROADMAP.md              # Plan maestro por fases
│   └── SESSION_HANDOFF.md      # Checkpoint de estado técnico actual
└── GENERATIVE_ARCHITECTURE.md  # Diseño de Luro Vault y Resolve-Before-Generate
```

---

## Inicio Rápido

Requisitos: [Rust (`rustup` / `cargo`)](https://rustup.rs/).

```bash
# 0. Verificar entorno (Rust, Luro Vault, Steam, Android NDK, Ollama/ComfyUI)
cargo run -p luro-cli -- doctor

# 1. Abrir el Editor Visual 2D/3D
cargo run -p luro-editor

# Abrir la campaña demo multinivel (Nivel 1 Valle <-> Nivel 2 Ciudadela del Titán)
cargo run -p luro-editor -- examples/luro_chronicles/scenes/level1_valley.lscene

# 2. Jugar en el runtime standalone (ventana wgpu sin editor, F5 QuickSave / F9 QuickLoad)
cargo run -p luro-cli -- play examples/luro_chronicles/scenes/level1_valley.lscene

# 3. Crear un proyecto nuevo (3D, FPS, Ciudadela Boss, Campaña 2 niveles o 2D)
cargo run -p luro-cli -- new mi_rpg --template chronicles

# 4. Buscar o resolver mecánicas en el Luro Vault local (0 tokens de IA)
cargo run -p luro-cli -- vault search "mover personaje en mundo 3d"
cargo run -p luro-cli -- resolve "mover personaje en mundo 3d"

# 5. Generar un juego jugable Zero-to-100 desde un prompt (100% editable en el Editor)
cargo run -p luro-cli -- generate "Aventura 3D en ruinas neon con monedas y enemigos" --out mi_juego

# 6. Exportar paquetes comerciales para Steam, Android e iOS (.lpak v2 + manifests)
cargo run -p luro-cli -- build --target steam-windows --scene examples/luro_chronicles/scenes/level1_valley.lscene
cargo run -p luro-cli -- build --target android --scene examples/luro_chronicles/scenes/level1_valley.lscene
cargo run -p luro-cli -- build --target ios --scene examples/luro_chronicles/scenes/level1_valley.lscene

# 7. Ejecutar toda la suite de pruebas del workspace (72 tests en 13 crates, incluye tests GPU wgpu y Co-Op UDP)
cargo test --workspace
```

---

## Documentación

- [Arquitectura Técnica Maestra](docs/ARCHITECTURE.md)
- [Plan Maestro Pro (v0.3 → v1.0)](docs/PRO_ENGINE_MASTERPLAN.md)
- [Plan Maestro v2.0 (Multiplayer, Shaders GPU en Vivo, HUD Standalone, WebGPU)](docs/V2_MASTERPLAN.md)
- [Arquitectura Generativa (Luro Vault & Resolve-Before-Generate)](GENERATIVE_ARCHITECTURE.md)
- [Plan Maestro y Roadmap por Fases](docs/ROADMAP.md)
- [Estado Actual & Checkpoint](docs/SESSION_HANDOFF.md)

---

## Licencia

Open Source bajo licencia [MIT](License).
