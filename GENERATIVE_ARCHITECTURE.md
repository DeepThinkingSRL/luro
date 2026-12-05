# Luro Engine — Arquitectura Generativa Eficiente ("Generate Once, Reuse & Adapt")

> **Tesis Central:** Un motor con IA verdaderamente profesional **NO** usa modelos de lenguaje ni generadores para reinventar la rueda en cada proyecto. Usa **ingeniería de software determinista** para el 80% estructural, **reutilización semántica local (Luro Vault)** para el 15% combinatorio, y reserva la **IA generativa** estrictamente para el 5% de imaginación, dirección creativa, adaptación puntual y creación de assets verdaderamente inéditos.

---

## 1. El Problema que Resolvemos

Las herramientas actuales de "crear juegos con IA" fallan en producción por cuatro razones:
1. **Desperdicio masivo de tokens y dinero:** Cada usuario le pide a un LLM que vuelva a escribir un controlador WASD 3D, física de salto, cámara orbital o inventario desde cero.
2. **Código frágil y no determinista:** El código generado desde cero suele tener bugs sutiles de física, colisiones o rendimiento móvil.
3. **Efecto "Caja Negra":** Cuando la IA genera un monolito difícil de entender, el desarrollador no puede afinar el juego a mano.
4. **Cero memoria acumulativa:** El conocimiento generado en un proyecto se pierde al empezar el siguiente.

**Luro Engine invierte el paradigma:** cada cosa que la IA crea con éxito se valida, se normaliza con un manifiesto de capacidades y pasa a formar parte del **Luro Vault** reutilizable para siempre (consumo futuro = **0 tokens**).

---

## 2. El Pipeline "Resolve-Before-Generate" (RBG)

Cada vez que el desarrollador (desde la barra de prompts del Editor) o el **AI Director** (en modo Zero-to-100) solicita una mecánica, script, prefab, shader o asset, el motor ejecuta obligatoriamente estos **4 niveles en cascada**:

```mermaid
flowchart TD
    Req["Solicitud del Usuario / AI Director<br/>(ej. 'Movimiento 3D tercera persona con dash')"] --> L0

    L0{"Nivel 0: ¿Existe en<br/>luro-stdlib (Core)?"}
    L0 -- "Sí (Match exacto)" --> Reuse0["Instanciar componente/script nativo<br/>⚡ 0 tokens IA"]

    L0 -- "No" --> L1
    L1{"Nivel 1: Búsqueda Local en<br/>Luro Vault (FTS5 + Embeddings ONNX)"}

    L1 -- "Similitud >= 0.85" --> Reuse1["Reutilizar Asset/Script del Vault<br/>Solo ajustar Config JSON/TOML<br/>⚡ 0 tokens IA"]
    L1 -- "Similitud 0.60 - 0.84" --> Adapt["Nivel 2: Adaptación (Patch/Delta)<br/>Pasar asset base + requerimiento al LLM<br/>Generar solo diff o parámetros<br/>💰 ~5-15% de tokens"]
    L1 -- "Similitud < 0.60" --> Gen["Nivel 3: Generate Once<br/>Generar asset/script nuevo<br/>(Procedural primero, luego Local/BYOK)"]

    Adapt --> Val["Validación Automática<br/>(Luau Typecheck + Sandbox + Budgets)"]
    Gen --> Val

    Val -- "Falla" --> Fix["Auto-reparación acotada<br/>(máx. 2 intentos con error exacto)"]
    Fix --> Val

    Val -- "Pasa ✅" --> Promote["Promover al Luro Vault<br/>Generar manifest.toml + indexar vector local<br/>(Reutilizable para siempre)"]
    Promote --> Apply["Aplicar a la Escena Editable (.lscene)"]
    Reuse0 --> Apply
    Reuse1 --> Apply
```

### Ejemplo Concreto: *"Quiero mover mi personaje en un mundo 3D con dash"*
1. **Consulta al RBG:** Se descompone en capacidades: `["movement_3d", "third_person", "character_controller", "dash"]`.
2. **Nivel 0 / 1:** El motor detecta que `stdlib::movement_3d_tps` ya existe y soporta caminar, correr, saltar y rampas en Rapier3D, pero aún no tiene `dash`.
3. **Nivel 1 (Vault):** Busca `ability_dash_3d` en el Vault local/comunitario.
   - Si ya se creó una vez antes → lo conecta por composición (0 tokens).
   - Si nunca existió → entra a **Nivel 2/3**: pide al LLM **únicamente** un módulo composable `ability_dash_3d.luau` de ~40 líneas que usa el `CharacterController` existente (en lugar de regenerar 400 líneas de movimiento 3D).
4. **Validación & Promoción:** Se verifica tipos con Luau (`--!strict`), se corre una prueba rápida en escena headless, y `ability_dash_3d` se guarda en el Vault. La próxima vez que alguien pida un juego 3D con dash, el costo será **0 tokens**.

---

## 3. Luro Vault: El Store Semántico de Assets y Capacidades

El **Luro Vault** funciona en dos capas sincronizables:
- **Vault Local (`~/.luro/vault/` + `.luro/vault/` del proyecto):** Rápido, privado, offline-first. Guarda todo lo instalado y lo que tú o tu IA generan.
- **Vault Comunitario Open Source (Opcional):** Repositorio público versionado (Git/OCI/JSON Index + paquetes `.lpkg` con licencia MIT/CC0/CC-BY) donde la comunidad comparte scripts, prefabs, shaders, sprites, modelos low-poly y sonidos verificados.

### 3.1 Indexación 100% Local y Gratuita
- **Base de datos:** SQLite embebido con extensión **FTS5** (búsqueda léxica BM25 ultra rápida).
- **Búsqueda Semántica Local:** Modelo de embeddings ligero corriendo en CPU vía ONNX (`all-MiniLM-L6-v2` o `bge-small`, ~25-80 MB) almacenado localmente. Permite encontrar `"controlador de nave espacial"` aunque el script se llame `"arcade_flight_3d"`, **sin gastar un centavo en APIs**.
- **Ranking Híbrido (Reciprocal Rank Fusion):** Combina coincidencia exacta de `capabilities`, FTS5, similitud vectorial, compatibilidad (`2D` vs `3D`), y puntuación de estabilidad/tests.

### 3.2 Formato de Manifiesto (`manifest.toml`)
Cada ítem en el Vault (script, prefab, shader, mesh, sprite, audio, template) declara qué hace y cómo configurarse:

```toml
[asset]
id = "luro.movement.tps_3d"
version = "1.2.0"
kind = "script"                # script | prefab | mesh | sprite | material | shader | audio | template
mode = "3d"                    # 2d | 3d | both
license = "MIT"
origin = "stdlib"              # stdlib | community | ai_generated | manual
verified = true

[semantics]
summary = "Controlador 3D en tercera persona con cámara orbital, salto, pendientes y animación base."
capabilities = [
    "movement_3d",
    "third_person_camera",
    "jump",
    "slope_handling",
    "gamepad_and_touch_ready"
]
tags = ["3d", "tps", "character", "controller", "action", "adventure"]

[interface]
entry = "controller.luau"
requires_components = ["Transform3D", "RigidBody3D", "CharacterController3D"]
emits_events = ["player_jumped", "player_landed"]

[parameters]
walk_speed = { type = "f32", default = 5.0, min = 0.5, max = 30.0 }
run_speed = { type = "f32", default = 9.0, min = 1.0, max = 50.0 }
jump_force = { type = "f32", default = 8.5, min = 1.0, max = 40.0 }
```

Gracias a `[parameters]` y `[interface]`, la IA (o el humano en el Inspector) puede **ensamblar y ajustar comportamientos cambiando solo datos**, sin tocar una sola línea de código.

---

## 4. Pipeline Zero-to-100 ("AI Director")

El modo **Zero-to-100** permite describir un juego completo en un prompt (ej. *"Un roguelike 3D estilizado en tercera persona donde un zorro mecánico explora ruinas flotantes recolectando núcleos de energía, jugable en móvil y PC"*) y obtener un proyecto **jugable, coherente y 100% editable manualmente**.

```mermaid
flowchart LR
    P["Prompt del Usuario"] --> S1["1. Game Design Spec<br/>(JSON/TOML estructurado)"]
    S1 --> S2["2. Deterministic Planner<br/>(Mapeo a Stdlib + Vault)"]
    S2 --> S3["3. Gap Analyzer<br/>(Solo faltantes únicos)"]
    S3 --> S4["4. Asset & Delta Fulfillment<br/>(Procedural / Local / BYOK)"]
    S4 --> S5["5. Scene & UI Assembler<br/>(.lscene + .lprefab + Touch HUD)"]
    S5 --> S6["6. Headless Smoke Test<br/>(Simula 120 frames + Auto-Fix)"]
    S6 --> S7["7. Proyecto Abierto<br/>en el Editor Manual"]
```

### Desglose de Etapas y Control de Costos

| Etapa | ¿Usa IA? | Qué Hace | Costo Relativo |
| :--- | :--- | :--- | :--- |
| **1. Game Design Spec (GDS)** | Sí (1 llamada estructurada) | Convierte el prompt en una especificación estricta: modo `2D/3D`, género, paleta de colores, lista de entidades, mecánicas requeridas, niveles, UI y estilo artístico. El usuario puede aprobar o editar este plan antes de generar nada. | Bajo (1 request) |
| **2. Deterministic Planner** | **No (100% Rust)** | Traduce las mecánicas del GDS a capacidades concretas y ejecuta búsqueda en `luro-stdlib` y `luro-vault`. | **0 tokens** |
| **3. Gap Analyzer** | **No (100% Rust)** | Calcula el conjunto mínimo de piezas faltantes: scripts delta, modelos/sprites temáticos, textos/diálogos o pistas de audio. Muestra al usuario el **presupuesto estimado antes de ejecutar**. | **0 tokens** |
| **4. Fulfillment (Paralelo)** | Solo para los huecos reales | - **Terrenos/Dungeons/Partículas/SFX simples:** Generadores procedurales nativos (**0 IA**).<br>- **Scripts faltantes:** Generación/adaptación Luau estricta.<br>- **Sprites / Texturas / Modelos 3D / Música:** Busca primero en Vault; si no hay, invoca proveedor configurado (ComfyUI/Flux local, API BYOK, o placeholders procedurales estilizados si estás 100% offline). | Mínimo (solo deltas) |
| **5. Scene & UI Assembler** | **No (100% Rust)** | Construye escenas `.lscene`, coloca iluminación, cámaras, colisionadores, spawn points, HUD adaptable (PC + Touch móvil) y conecta eventos. | **0 tokens** |
| **6. Headless Smoke Test** | Solo si hay error | Arranca `luro-runtime --headless` por 120 frames simulados, verifica compilación Luau, referencias de assets y colisiones iniciales. Si hay error de script, dispara un parche puntual. | 0 (o mínimo) |
| **7. Mano del Creador** | **Manual + Asistido** | Se abre directamente en `luro-editor`. Cada objeto se mueve con gizmos, cada parámetro se edita en el Inspector, cada script `.luau` es legible y cada asset generado quedó guardado en el Vault. | **0 tokens** |

---

## 5. Model Router Agnóstico (Local-First + BYOK)

El motor define traits limpios en `luro-ai` para no depender nunca de un único proveedor:

- `EmbeddingProvider`: Local ONNX (por defecto, obligatorio offline).
- `TextCodeProvider`:
  - **Local:** Ollama / llama.cpp / LM Studio (ej. Qwen2.5-Coder, Llama, Gemma, DeepSeek locales).
  - **BYOK Cloud (Opcional):** Gemini, Claude, OpenAI, OpenRouter (el usuario ingresa su propia API Key en configuración local cifrada).
- `Image2DProvider`: Procedural nativo (paletas/tiles/noise) → ComfyUI/Flux local → API opcional.
- `Mesh3DProvider`: Primitivas/Kitbashing procedural nativo (arquitectura modular, terrenos, props low-poly) → Generador local/API opcional (glTF/GLB con presupuesto máximo de triángulos para móvil).
- `AudioProvider`: Sintetizador SFX procedural nativo → Vault CC0 → Generador local/API opcional.

### Enrutamiento por Complejidad (Token Budget Guard)
El usuario puede configurar un **Modo de Presupuesto** en el Editor:
- **`Zero-Cost Local`:** Solo `stdlib` + Vault + Procedural + modelos locales (Ollama/ComfyUI). $0 en APIs.
- **`Balanced` (Recomendado):** Local para búsqueda, embeddings, patches pequeños y procedural; API cloud solo para el Game Design Spec inicial y lógica/arte complejo inédito.
- **`Max Creative`:** Usa los modelos frontier configurados para arte y narrativa, manteniendo siempre el filtro RBG para no regenerar código ya resuelto.

---

## 6. Reglas de Calidad y Seguridad del Contenido Generado

Todo artefacto producido por IA antes de entrar a la escena o al Vault pasa por un **Quality Gate** determinista:
1. **Scripts Luau:** Parsing + type-check `--!strict`, prohibición de APIs fuera del sandbox, verificación de que no crea bucles infinitos (instruction budget por frame) y ausencia de dependencias rotas.
2. **Modelos 3D (`.glb`):** Validación de escala normalizada (1 unidad = 1 metro), pivote en base, límite de triángulos (ej. ≤ 15k para móvil por personaje), generación automática de collider aproximado.
3. **Sprites / Texturas:** Dimensiones potencia de 2 o empaquetado en atlas, verificación de canal alfa para sprites.
4. **Trazabilidad:** Todo asset generado conserva metadata de origen, prompt semilla y licencia para cumplimiento legal en Steam, Google Play y App Store.
