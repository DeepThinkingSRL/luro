# Luro Engine — Session Handoff (Checkpoint para Continuar en Otra PC)

> **Última actualización:** 2026-12-05  
> **Rama base:** `main` (último commit de código: `afc4843`)  
> **Estado del workspace:** Limpio, compila con 0 warnings, `20/20` tests en verde (`cargo test --workspace`).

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
3. Decirle al agente en la nueva sesión:
   > *"Lee `docs/SESSION_HANDOFF.md` y `docs/PRO_ENGINE_MASTERPLAN.md`, y ejecuta el bloque pendiente de 5 pasos."*

---

## 1. Lo que YA está implementado y funcionando

- **Arquitectura base (12 crates Rust):** `luro-core`, `luro-render`, `luro-editor`, `luro-physics`, `luro-audio`, `luro-input`, `luro-scripting`, `luro-stdlib`, `luro-vault`, `luro-ai`, `luro-runtime`, `luro-cli`.
- **Renderer 2D/3D PBR (`crates/luro-render/src/wgpu_renderer.rs`):**
  - Sombras suaves PCF 2048×2048 (con `shadow_frame_bind_group` separado para evitar conflicto read/write en `luro_shadow_map`).
  - Normal Maps procedurales, HDR Bloom, agua animada con Fresnel, partículas 3D, gizmos XYZ arrastrables, cámara Unreal Fly (`RMB + WASD/QE`) y escultor de terreno en vivo (`terrain.rs`).
- **4 Pilares Unreal 5 + Live AI Preview (`crates/luro-editor/src/main.rs`):**
  - **Docking libre (`egui_dock`)** con 14 pestañas reordenables/acoplables.
  - **Animación esquelética `.glb`** (`crates/luro-render/src/skeleton.rs`): soporte Mixamo/Blender + rig integrado de 6 huesos (*Idle / Run / Slash*) sincronizado en Play Mode.
  - **Shader Graph visual por nodos** (`crates/luro-render/src/shader_graph.rs`): nodos arrastrables, cables Bezier, compilación a WGSL y validación en vivo con `naga`.
  - **Generador multimodal PBR/3D** (`crates/luro-ai/src/multimodal.rs`): modo `ProceduralZeroCost` ($0 local), ComfyUI local (`127.0.0.1:8188`) o BYOK, cacheado en **Luro Vault**.
  - **Live AI Preview (`LiveAiSession`):** el Copiloto IA construye cambios paso a paso en vivo dentro del Viewport 3D con banner de progreso y botones **⏩ Terminar Ya**, **✅ Aceptar** (entra al Undo/Redo) y **↩ Revertir**.
- **Arquitectura IA Local-First (3 niveles de consumo):**
  - **Nivel 0 (default, `0 tokens`, `$0`):** Copiloto determinista (`crates/luro-ai/src/agent.rs`) + `luro-stdlib` + **Luro Vault** (`crates/luro-vault/src/lib.rs`) + texturas procedurales.
  - **Nivel 1 (IA local gratis):** Ollama (`http://localhost:11434`, default `qwen2.5-coder:7b`) + ComfyUI (`http://127.0.0.1:8188`).
  - **Nivel 2 (opcional BYOK):** OpenAI / Gemini / DeepSeek / Groq (compatible OpenAI) con presupuesto configurable (`AiBudgetMode`) y promoción automática al Vault para reutilizar a `0 tokens`.
- **Rebrand finalizado:** `Luengo` → `Luro Engine` en `License`, `README.md` y crates.

---

## 2. Siguiente Bloque Planificado (Listo para Ejecutar — 5 Pasos)

Alineado con [`docs/PRO_ENGINE_MASTERPLAN.md`](./PRO_ENGINE_MASTERPLAN.md) y [`docs/ROADMAP.md`](./ROADMAP.md). **Ninguno de estos 5 pasos ha sido modificado todavía en código:**

### Paso 1 — Motor de AI Tool-Calling + World Dressing Determinista
- **Archivos clave:** `crates/luro-ai/src/agent.rs`, `crates/luro-ai/src/lib.rs`
- **Objetivo:**
  - Definir un protocolo de **tool-calling JSON tipado** para conectar LLMs reales (Ollama local o BYOK OpenAI-compatible/Gemini) además del parser determinista de 0 tokens.
  - Herramientas atómicas: `spawn_entity`, `sculpt_terrain`, `dress_biome`, `set_atmosphere`, `spawn_water`, `spawn_light`, `tune_player`, `attach_script`, `delete_entities`.
  - **AI World Dressing determinista:** dada una especificación compacta de bioma (JSON o preset local de 0 tokens), generar distribución espacial (Poisson / spacing mínimo, respeto a pendientes del terreno y despeje de caminos) y emitir pasos compatibles con `LiveAiSession`.

### Paso 2 — Pathfinding A\* (`NavGrid`) + Colisiones Físicas Reales
- **Archivos clave:** `crates/luro-physics/src/lib.rs`, `crates/luro-stdlib/src/lib.rs`
- **Objetivo:**
  - Construir un **NavGrid A\*** dinámico que marque celdas transitables/bloqueadas según obstáculos estáticos y pendiente del terreno, con búsqueda de rutas `find_path`.
  - Mejorar el movimiento del jugador y NPCs en `luro-stdlib` / `luro-physics` con **colisión real contra obstáculos y deslizamiento en paredes (wall sliding)** usando Rapier + muestreo del terreno.
  - Permitir que enemigos/NPCs sigan rutas A\* evitando obstáculos en Play Mode.

### Paso 3 — Prefabs (`.lprefab`) y Esquema de UI Canvas en `luro-core`
- **Archivos clave:** `crates/luro-core/src/scene.rs`, `crates/luro-core/src/world.rs`, `crates/luro-core/src/lib.rs`
- **Objetivo:**
  - Añadir formato serializable **`.lprefab` (RON)** con soporte para instanciación y overrides por entidad.
  - Añadir esquema de **UI Canvas** (`UiCanvas`, `UiWidget`, anchors, rectángulos, botones, barras de vida, textos, controles táctiles) dentro de `SceneDocument` con `#[serde(default)]` para mantener compatibilidad total con `.lscene` existentes.

### Paso 4 — Integración en el Editor Visual (`luro-editor`)
- **Archivos clave:** `crates/luro-editor/src/main.rs`, `crates/luro-editor/src/lib.rs`
- **Objetivo:**
  - **UI Canvas Designer (WYSIWYG):** nueva pestaña dockeable para diseñar HUD/menús con vista previa de resoluciones (**PC 16:9**, **Steam Deck 16:10**, **Android**, **iOS**) y overlay vivo en Play Mode.
  - **Drag & Drop en Content Browser / Assets:** arrastrar prefabs, modelos `.glb` y assets directamente al Viewport/Jerarquía y guardar cualquier entidad seleccionada como `.lprefab`.
  - **Conexión de LLM Tool-Calling a `LiveAiSession`:** cuando el usuario elige Ollama o BYOK en Ajustes IA, el chat invoca el motor de tool-calling JSON y reproduce cada acción paso a paso en vivo en el Viewport (con **Terminar Ya / Aceptar / Revertir** y fallback automático local a 0 tokens si el LLM no responde).

### Paso 5 — Verificación, Actualización del Masterplan y Commit
- Correr `cargo test --workspace` y `cargo build -p luro-editor` sin warnings.
- Actualizar los checkboxes de avance en `docs/PRO_ENGINE_MASTERPLAN.md` y este archivo (`docs/SESSION_HANDOFF.md`).
- Hacer commit y push a `origin/main`.

---

## 3. Backlog Posterior (Sprints Restantes hacia `v1.0`)

Una vez completado el bloque anterior, los siguientes hitos de [`docs/PRO_ENGINE_MASTERPLAN.md`](./PRO_ENGINE_MASTERPLAN.md) son:
- **Escalabilidad gráfica (`luro-render`):** GPU Instancing automático por `(Mesh, Material)`, Frustum Culling, SSAO, Cascaded Shadow Maps (3–4 cascadas), Skybox HDRI / IBL.
- **Luro Vault v2 (`luro-vault`):** SQLite FTS5 + embeddings ONNX locales + sincronización con registro comunitario `.lpkg`.
- **Producción & Exportación Comercial (`luro-cli` / `luro-runtime`):** Asset Cooker (compresión BC7 Desktop / ASTC-ETC2 Mobile, auto-LOD, bytecode Luau, `.lpak` streaming), integración real `steamworks-rs` y exportación One-Click Android (`cargo-ndk` + Gradle) e iOS (Metal + Xcode).
