# Luro Engine

**Luro Engine** (**Lu**au + **R**ust + **O**pen) es un motor de desarrollo de videojuegos moderno, **Open Source**, **2D y 3D**, diseñado con flujo de trabajo profesional estilo Unity, exportación multiplataforma (**Steam** y **Móviles Android/iOS**), editor visual manual completo e **IA integrada de mínimo consumo** basada en reutilización determinista (*Generate Once, Reuse & Adapt*).

---

## Principios Clave

- **2D y 3D de Primera Clase (`Rust` + `wgpu`)**: Rendimiento nativo sin pausas de Garbage Collector sobre Vulkan, DirectX 12, Metal y OpenGL ES 3.
- **Editor Visual Manual Completo (`egui`)**: Jerarquía de escenas, viewport 2D/3D con Gizmos, Inspector editable con Undo/Redo, Play/Pause/Stop en vivo y archivos legibles (`.lscene`, `.lprefab`, `luro.toml`).
- **Scripting Moderno con Luau**: Rápido, con tipado gradual `--!strict`, sandbox seguro para mods/Steam Workshop y hot-reload.
- **Mínimo Consumo de IA ("Generate Once, Reuse & Adapt")**:
  - `luro-stdlib`: Sistemas deterministas profesionales incrustados (controladores 2D/3D, cámaras, física, combate, inventario, controles táctiles móviles, generación procedural) — **0 tokens**.
  - **Luro Vault**: Store semántico local-first (SQLite FTS5 + embeddings locales) que reutiliza o adapta antes de generar nada nuevo.
  - **AI Director (Zero-to-100)**: De un prompt a un proyecto jugable **100% editable a mano** en el editor.
- **Un Proyecto, Múltiples Tiendas**: Exportación standalone (`luro-runtime`) a **Steam (Windows/Linux/macOS + Steamworks)** y **Móviles (Android/iOS)**.

---

## Estructura del Workspace

```text
Luro/
├── Cargo.toml                  # Workspace Rust
├── crates/
│   ├── luro-core/              # ECS, Transform 2D/3D, .lscene, luro.toml, Clock, Events
│   ├── luro-render/            # Pipeline 2D/3D unificado (wgpu) + Headless backend
│   ├── luro-physics/           # Física 2D/3D (Rapier)
│   ├── luro-audio/             # Audio espacial 2D/3D + SFX procedurales
│   ├── luro-input/             # Action InputMap (PC, Gamepad, Touch móvil)
│   ├── luro-scripting/         # Runtime Luau sandbox + reflexión para Inspector
│   ├── luro-stdlib/            # Biblioteca determinista embebida (0 tokens IA)
│   ├── luro-vault/             # Semantic Asset & Capability Store
│   ├── luro-ai/                # Orquestador agnóstico + Resolve-Before-Generate
│   ├── luro-editor/            # Editor visual nativo (egui + viewport)
│   ├── luro-runtime/           # Runtime standalone ligero + smoke tester headless
│   └── luro-cli/               # CLI (`luro new`, `luro vault search`, `luro smoke`, ...)
├── docs/
│   ├── ARCHITECTURE.md         # Arquitectura técnica maestra
│   └── ROADMAP.md              # Plan maestro por fases (Fase 0 a Fase 7)
├── GENERATIVE_ARCHITECTURE.md  # Diseño detallado de Luro Vault y Resolve-Before-Generate
└── legacy/go-ebiten/           # Prototipo histórico original (Luengo v0.1 en Go + Lua)
```

---

## Inicio Rápido

Requisitos: [Rust (`rustup` / `cargo`)](https://rustup.rs/).

```bash
# Compilar y ejecutar todas las pruebas del workspace
cargo test --workspace

# Ver información del motor y la biblioteca determinista embebida
cargo run -p luro-cli -- info

# Buscar en el Luro Vault local (0 tokens de IA)
cargo run -p luro-cli -- vault search "mover personaje en mundo 3d"

# Ejecutar smoke test headless de 120 frames
cargo run -p luro-cli -- smoke --3d

# Crear un nuevo proyecto Luro
cargo run -p luro-cli -- new mi_juego --3d
```

---

## Documentación

- [Arquitectura Técnica Maestra](docs/ARCHITECTURE.md)
- [Arquitectura Generativa (Luro Vault & Resolve-Before-Generate)](GENERATIVE_ARCHITECTURE.md)
- [Plan Maestro y Roadmap por Fases](docs/ROADMAP.md)

---

## Licencia

Open Source bajo licencia [MIT](License).
