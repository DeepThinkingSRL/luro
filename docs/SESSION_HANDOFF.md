# Luro Engine — Session Handoff (Checkpoint de Progreso)

> **Última actualización:** 2026-12-05  
> **Rama base:** `main`  
> **Estado del workspace:** Limpio, compila con 0 warnings, `32/32` tests en verde (`cargo test --workspace`) incluyendo validación `naga` de `shaders.wgsl`.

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
  - **Skybox físico procedural** (dispersión Mie/Rayleigh alineada al sol + estrellas nocturnas) + **IBL especular/hemisférico** (Fresnel Schlick) + Sombras suaves PCF 2048×2048 + Normal Maps procedurales + HDR Bloom + agua animada + partículas 3D + anillo de colocación estilo *The Sims*.
  - Gizmos XYZ arrastrables, **arrastre libre en el suelo estilo *The Sims*** (`ray_terrain_hit`, *grab offset*, conformado al terreno, snap `Shift`/`Alt`, rotación 45° `Q`/`E`/`,`/`.`), cámara Unreal Fly (`RMB + WASD/QE`) y escultor de terreno en vivo (`terrain.rs`).
- **Motor de AI Tool-Calling JSON + World Dressing Determinista (`crates/luro-ai/src/agent.rs`, `crates/luro-ai/src/lib.rs`):**
  - Protocolo tipado `AiToolCall` / `ToolCallPlan` con 9 herramientas atómicas (`spawn_entity`, `sculpt_terrain`, `dress_biome`, `set_atmosphere`, `spawn_water`, `spawn_light`, `tune_player`, `attach_script`, `delete_entities`) conectado a `OllamaProvider` y `OpenAiCompatibleProvider`.
  - **AI World Dressing determinista (`BiomeSpec` + `dress_biome_deterministic`):** distribución Poisson con distancia mínima, filtrado por pendiente del terreno, despeje automático del camino central, alineación a altura del terreno y relieve compatible con `LiveAiSession` (0 tokens en presets locales).
  - Conectado al Copiloto en vivo (`LiveAiSession`) con **Terminar Ya / Aceptar / Revertir** y fallback automático a 0 tokens si el LLM no responde.
- **Pathfinding A\* (`NavGrid`) + Física Rapier con Wall Sliding (`crates/luro-physics/src/lib.rs`, `crates/luro-stdlib/src/lib.rs`):**
  - `NavGrid` dinámico 8-direccional A\* con prevención de corner-cutting, marcado de obstáculos estáticos y filtrado por pendiente del terreno.
  - `PhysicsWorld::move_character_3d` con `rapier3d::control::KinematicCharacterController` (`slide = true`, `autostep`) + `resolve_horizontal_collision_3d` para colisiones reales y deslizamiento en paredes.
  - Enemigos (`luro.ai.patrol_enemy`) siguiendo rutas A\* alrededor de muros y obstáculos en Play Mode (`tick_with_physics`).
- **Prefabs (`.lprefab`) y UI Canvas (`crates/luro-core/src/scene.rs`, `crates/luro-core/src/world.rs`):**
  - Formato serializable `.lprefab` (RON) con `PrefabDocument`, herencia de hijos anidados y `PrefabOverride` por instancia (`extract_prefab`, `instantiate_prefab`, `instantiate_prefab_with_undo`).
  - Esquema completo de `UiCanvas`, `UiWidget`, `UiWidgetKind` (`Panel`, `Label`, `Button`, `ProgressBar`, `TouchJoystick`, `TouchButton`) y `UiAnchor` dentro de `SceneDocument` con `#[serde(default)]` (100% retrocompatible con `.lscene` previos).
- **Editor Visual Pro (`crates/luro-editor/src/main.rs`, `crates/luro-editor/src/lib.rs`):**
  - **Docking libre (`egui_dock`)** con 15 pestañas reordenables/acoplables.
  - **Jerarquía colapsable en árbol**: carpetas colapsables por categoría, subárboles padre-hijo con `▸`/`▾`, Colapsar/Expandir todo y reparentado arrastrando entidades dentro de la Jerarquía.
  - **UI Canvas Designer (WYSIWYG)** (`EditorTab::UiDesigner`): vista previa interactiva con drag de widgets en resoluciones **PC 16:9**, **Steam Deck 16:10**, **Android** e **iOS**, más **overlay vivo e interactivo en Play Mode**.
  - **Content Browser con Drag & Drop**: arrastrar prefabs `.lprefab`, modelos `.glb` y assets directamente al Viewport 3D (con raycast al terreno) o Jerarquía, y guardar cualquier entidad seleccionada como `.lprefab` con soporte Undo/Redo.
  - **Animación esquelética `.glb`** (`skeleton.rs`), **Shader Graph visual con `naga`** (`shader_graph.rs`), **Generador multimodal PBR/3D** (`multimodal.rs`), **Live AI Preview**, **Luau Editor**, **Profiler & QA** y **Export Manager**.

---

## 2. Bloque Completado en Esta Sesión (5/5 Pasos ✅)

- [x] **Paso 1:** Motor de AI Tool-Calling JSON tipado (9 herramientas atómicas) + World Dressing determinista (`crates/luro-ai/src/agent.rs`, `crates/luro-ai/src/lib.rs`).
- [x] **Paso 2:** `NavGrid` A\* dinámico + colisiones reales Rapier `KinematicCharacterController` con wall sliding + persecución A\* en enemigos (`crates/luro-physics/src/lib.rs`, `crates/luro-stdlib/src/lib.rs`).
- [x] **Paso 3:** Prefabs `.lprefab` con hijos/overrides y esquema `UiCanvas` retrocompatible en `luro-core` (`crates/luro-core/src/scene.rs`, `crates/luro-core/src/world.rs`, `crates/luro-core/src/lib.rs`).
- [x] **Paso 4:** UI Canvas Designer WYSIWYG + overlay en Play Mode + Drag & Drop de prefabs/assets + conexión de LLM Tool-Calling a `LiveAiSession` + `tick_with_physics` en `luro-editor`.
- [x] **Paso 5:** Verificación completa (`29/29` tests, 0 warnings, `cargo build -p luro-editor`), actualización de `PRO_ENGINE_MASTERPLAN.md` y `SESSION_HANDOFF.md`, commit y push a `origin/main`.

---

## 3. Siguiente Backlog (Sprints Restantes hacia `v1.0`)

Los siguientes hitos de [`docs/PRO_ENGINE_MASTERPLAN.md`](./PRO_ENGINE_MASTERPLAN.md) son:
- **Escalabilidad gráfica avanzada (`luro-render`):** SSAO (Screen-Space Ambient Occlusion), Cascaded Shadow Maps (3–4 cascadas), Skybox HDRI `.hdr`/`.exr` con cubemaps prefiltrados y MSAA 4x.
- **Luro Vault v2 (`luro-vault`):** SQLite FTS5 + embeddings ONNX locales + sincronización con registro comunitario `.lpkg`.
- **Producción & Exportación Comercial (`luro-cli` / `luro-runtime`):** Asset Cooker (compresión BC7 Desktop / ASTC-ETC2 Mobile, auto-LOD, bytecode Luau, `.lpak` streaming), integración real `steamworks-rs` y exportación One-Click Android (`cargo-ndk` + Gradle) e iOS (Metal + Xcode).
