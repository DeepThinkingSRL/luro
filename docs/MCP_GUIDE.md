# Luro Engine MCP Server (`luro-mcp`) — Guía de Conexión

Conecta **Antigravity**, **Claude Desktop**, **Claude Code**, **Cursor** o **ChatGPT** directamente a **Luro Engine** mediante **Model Context Protocol (MCP · JSON-RPC 2.0 sobre `stdio`)** para diseñar, esculpir, programar, inspeccionar visualmente (capturas PNG reales en GPU), probar y exportar juegos 2D/3D completos sin reinventar el motor.

---

## 1. Instalación rápida (1 comando)

Compila el binario optimizado de `luro-mcp` una sola vez:

```bash
cargo build --release -p luro-mcp
```

El binario quedará en:
- Windows: `C:\projects\luro\target\release\luro-mcp.exe`
- Linux/macOS: `./target/release/luro-mcp`

También puedes invocarlo vía CLI con `luro mcp` (`cargo run -p luro-cli -- mcp`).

---

## 2. Configuración para tu cliente IA

Copia esto en la configuración MCP de **Antigravity**, **Claude Desktop** (`claude_desktop_config.json`), **Claude Code** (`.mcp.json`) o **Cursor** (`.cursor/mcp.json`):

```json
{
  "mcpServers": {
    "luro-engine": {
      "command": "C:/projects/luro/target/release/luro-mcp.exe"
    }
  }
}
```

*(O usando `cargo run` como en [`mcp_config.example.json`](../mcp_config.example.json).)*

---

## 3. Modo Live-Link con el Editor 3D

1. Abre el Editor visual normalmente:
   ```bash
   cargo run -p luro-editor
   ```
2. Verás el indicador **`MCP: ON`** en la barra superior (escuchando en `127.0.0.1:7799`).
3. Guarda primero los cambios manuales con **Ctrl+S**. El MCP edita el archivo en disco. Al recargar la misma escena en modo de edición, el visor mantiene el encuadre, la selección de objetos existentes y el historial de **Ctrl+Z**. Para conservar en disco lo que deshagas, vuelve a guardar. Un proyecto distinto inicia su propio historial.
4. Detén **Play** antes de editar en vivo. Si el editor está jugando, el servidor puede guardar cambios en disco y devolver `editor_live_synced: false`. Reabre la escena tras detener la partida.
5. Si el Editor está cerrado, `luro-mcp` funciona igualmente en modo **headless** directo sobre los archivos del proyecto.

---

## 4. Crear un juego 3D en dos llamadas

Pídele a tu agente «Muéstrame un FPS de neón con semilla 42. Cuando elija la variante, crea un proyecto nuevo». El servidor entiende palabras clave en español e inglés. No necesita descargar modelos ni llamar a una API para generar el mundo.

**Primero**, llama a `luro_preview_3d` con estos argumentos. Recibirás una imagen PNG de 960 × 540 renderizada en wgpu y los ajustes del mundo. La vista previa no guarda el proyecto ni modifica el editor.

```json
{"prompt":"FPS de neón","name":"Umbral","seed":42}
```

**Después**, llama a `luro_create_game_3d` con los mismos argumentos y una carpeta nueva. También puedes ir directamente a este paso si no tienes un adaptador gráfico compatible.

```json
{"prompt":"FPS de neón","name":"Umbral","seed":42,"project_dir":"juegos/umbral"}
```

| Parámetro | Uso |
| --- | --- |
| `prompt` | Frase obligatoria. Por defecto se elige aventura en un bosque, o neón si se pide FPS sin ambiente. |
| `style` | `forest`, `oasis`, `alpine` o `neon`. Tiene prioridad sobre el texto. |
| `gameplay` | `adventure` o `fps`. Tiene prioridad sobre el texto. |
| `seed` | Entero de 0 a 4294967295. Si se omite, se deriva de la frase. Una misma combinación de estilo, modo y semilla reproduce el relieve y la distribución. Los identificadores se crean de nuevo. |
| `name` | Título opcional. |
| `project_dir` | Solo para crear. Si la ruta ya existe, la herramienta se detiene sin sobrescribirla. |

La creación incluye una auditoría y 60 fotogramas de simulación. Devuelve rutas, controles, ajustes y resultado de la auditoría. Para revisar el proyecto guardado, usa `luro_render_screenshot` con `scene_path` y `view: "player"`. La vista de aventura en la previsualización encuadra el conjunto y la de jugador sigue al héroe. Las capturas muestran el mundo sin el HUD del runtime.

La escena queda disponible para editar en Live-Link. Puedes reutilizar los modelos con `luro_spawn_entity` mediante `builtin://halo_gate`, `builtin://spire`, `builtin://basalt`, `builtin://summit`, `builtin://desert_palm` y `builtin://meadow`. Su origen está a nivel del suelo. Para modificar una escena existente usa las herramientas de edición.

### Arte 3D con Blender

Para generar modelos instala Blender. En Windows el servidor busca en `Program Files/Blender Foundation`, en macOS busca en Aplicaciones y también admite el comando `blender` en el PATH. Puedes indicar la ruta del ejecutable con `LURO_BLENDER` al iniciar el MCP. La prueba local usó Blender 5.0. El editor y el jugador leen los GLB directamente.

1. Llama a `luro_model_3d` en un proyecto existente con `luro.toml`. Por ejemplo, para crear una baliza de dos metros usa esta receta.

```json
{
  "project_dir": "projects/valle",
  "name": "Baliza",
  "parts": [
    {"shape":"cylinder","position":[0,0.12,0],"size":[0.85,0.24,0.85],"sides":8,"color":"#243453","bevel":0.03},
    {"shape":"box","position":[0.21,0.74,0],"size":[0.08,1.1,0.08],"color":"#E3A653","repeat":4},
    {"shape":"gem","position":[0,0.82,0],"size":[0.32,0.72,0.32],"color":"#74E6E4"},
    {"shape":"cone","position":[0,1.55,0],"size":[0.95,0.9,0.95],"color":"#BD4039","sides":8}
  ]
}
```

Cada pieza usa el centro como origen, XYZ en metros con Y hacia arriba, `rotation_deg` en grados y color sRGB. Se admiten `box`, `cylinder`, `cone`, `torus`, `gem` y `sphere`. `repeat` distribuye copias alrededor de Y. Se aceptan hasta 96 piezas y 256 objetos en total. Para generar un personaje, usa `rig: "humanoid"` y asigna un `bone` a cada pieza. Obtén una receta completa con `luro_library_3d` y `{"op":"recipe","id":"kaze"}`. Guarda una revisión nueva en `art/blender` con el .blend y la receta, y un GLB en `assets/models`. Para reutilizar una [receta del santuario](../examples/world3d/sanctuary/art/blender), añade `project_dir` al JSON.

2. Usa el valor exacto de `mesh_uri` devuelto en el paso anterior al llamar a `luro_place_model_3d`. Prueba primero con `preview` y después cambia a `false` para guardar.

```json
{"scene_path":"projects/valle/scenes/main.lscene","mesh_uri":"assets/models/Baliza_ID.glb","name":"Baliza","height":2,"points":[[-3,4],[3,4]],"preview":true}
```

Las coordenadas son pares [x,z]. La base se adapta a la altura del terreno, con giro opcional `yaw_deg`. Cada instancia queda seleccionable en el visor. Puedes colocar tanto decoración como actores. Añade los movimientos de estos últimos con `luro_direct_3d` o cambia el protagonista jugable con `luro_set_character_3d`.

3. Llama a `luro_review_3d` con una escena o un paquete .lpak. Compara la cámara del jugador, una vista general y un mapa cenital. El mapa desactiva niebla, viñeta y desenfoque para facilitar la lectura. Revisa `model_errors` y `issues` además de las imágenes.

```json
{"scene_path":"projects/valle/scenes/main.lscene","look":"golden","post_process":{"exposure":0.85,"contrast":1.04}}
```

La revisión no escribe en disco. Para aplicar el resultado envía los mismos argumentos a `luro_set_environment` sobre el .lscene. Puedes elegir `cinematic`, `golden`, `neon`, `noir` o `fantasy` y ajustar los controles del visor. Para reencuadrar una aventura usa `luro_edit_entity` en el jugador con los parámetros del controlador. Por ejemplo, esta es la cámara del santuario.

```json
{"scene_path":"projects/valle/scenes/main.lscene","target_name":"HeroPlayer","attach_script":"luro.movement.tps_3d","script_params":{"camera_shoulder":1.35,"camera_height":1.5,"camera_distance":6,"camera_focus":1.75,"camera_lead":10.5}}
```

4. Ejecuta `luro_run_qa_and_smoke`, exporta localmente con `luro_export_game` y revisa `game.lpak` con `luro_review_3d`. Los GLB referenciados bajo `assets/models/` se incluyen una sola vez. Los originales .blend se quedan en el proyecto.

## 5. Las 34 herramientas MCP

Consulta la [guía de personajes, combate y cine](STUDIO_3D.md) para probar el flujo completo.

| Tool | Qué hace |
| :--- | :--- |
| `luro_library_3d` | Busca modelos, devuelve recetas y comparte GLB entre proyectos |
| `luro_set_character_3d` | Cambia el personaje de una aventura y comprueba sus acciones |
| `luro_preview_animation_3d` | Inspecciona el esqueleto y devuelve hasta cuatro imágenes del clip |
| `luro_playtest_3d` | Simula controles y devuelve poses, puntuación, recargas y capturas |
| `luro_direct_3d` | Edita la secuencia de cámara, actores y efectos o devuelve hasta seis fotogramas de prueba |
| `luro_score_3d` | [Genera voces, doblaje y mezcla estéreo](ESTUDIO_AUDIO.md). Permite escuchar un WAV de prueba |
| `luro_export_video` | Renderiza la secuencia en MP4 con diálogo, música, ambiente y efectos |
| `luro_model_3d` | Construye modelos en Blender y devuelve una revisión editable y un GLB |
| `luro_place_model_3d` | Previsualiza o coloca hasta 64 instancias de un GLB sobre el terreno |
| `luro_review_3d` | Revisa modelos, auditoría y tres imágenes de la escena o del paquete |
| `luro_preview_3d` | Genera una vista previa en memoria de una aventura o un FPS |
| `luro_create_game_3d` | Crea un proyecto jugable nuevo y devuelve su auditoría y controles |
| `luro_new_project` | Crea proyecto nuevo (`luro.toml` + `scenes/main.lscene`) desde 7 plantillas jugables |
| `luro_inspect_scene` | Lee toda la escena (entidades, scripts, clima, terreno, UI) en JSON estructurado |
| `luro_spawn_entity` | Crea entidades 3D/2D con mesh/sprite, PBR, física Rapier, luces, partículas GPU y scripts |
| `luro_edit_entity` | Modifica transform, material PBR, tag o scripts de una entidad existente |
| `luro_delete_entities` | Elimina entidades por nombre, tag o subcadena |
| `luro_apply_ai_tools` | Ejecuta un lote de `AiToolCall` (`dress_biome`, `sculpt_terrain`, `spawn_water`, etc.) |
| `luro_sculpt_or_paint_terrain` | Esculpe colinas/valles o pinta caminos/piedra/pasto/nieve (Splatmap 4 capas) |
| `luro_set_environment` | Guarda el aspecto visual, hora solar (0–24h), clima GPU (`clear`/`rain`/`snow`/`embers`) y ciclo día/noche |
| `luro_create_material` | Crea un material PBR `.lmat` reutilizable y lo aplica opcionalmente |
| `luro_create_blueprint` | Genera un Blueprint visual `.lblueprint`, lo compila a Luau `--!strict` validado y lo adjunta |
| `luro_write_luau_script` | Valida un script Luau `--!strict` en sandbox, lo guarda y lo adjunta |
| `luro_validate_wgsl` | Valida shaders WGSL personalizados o presets de `ShaderGraph` con `naga` |
| `luro_search_vault_and_stdlib` | Busca mecánicas ya existentes en `Luro Vault` y `luro-stdlib` (0 código extra) |
| `luro_render_screenshot` | Renderiza la escena en GPU (`wgpu` PBR / 2D) a PNG y devuelve la imagen al chat |
| `luro_generate_2d_sprite` | Sintetiza sprites 2D estilo caricatura en PNG transparente (`prehistoric_bg`, `flintstone_cart`, `stone_wheel`, `cannon_barrel`, `dino_egg`, `bomb`, `bird_sheet`, `cloud`) |
| `luro_run_qa_and_smoke` | Ejecuta auditoría AI QA + simulación headless determinista de 60+ frames |
| `luro_export_game` | Cocina `.lpak` v2 y exporta build listo para `steam-windows`, `steam-linux`, `steam-macos`, `android`, `ios` o `web` (itch.io) |
| `luro_rules_define_card` | Define una carta |
| `luro_rules_validate_catalog` | Valida un catálogo de cartas |
| `luro_rules_simulate_matches` | Simula partidas para comprobar el balance |
| `luro_rules_inspect_replay` | Inspecciona la repetición de una partida |
| `luro_ui_generate_screen` | Genera una pantalla de interfaz |

### Recursos MCP (`resources/read`)
- `luro://stdlib/capabilities` — Lista completa de scripts nativos `luro.*` y sus parámetros.
- `luro://vault/catalog` — Catálogo del Luro Vault local.
- `luro://templates/list` — Plantillas jugables disponibles.
- `luro://editor/status` — Estado en vivo del puente Live-Link del Editor.

---

## 6. Estándares de Calidad para Futuros Proyectos (2D y 3D)

1. **Proyectos 100% limpios y aislados:** Para crear desde cero, elige `blank_2d` (2D) o `blank_3d` (3D) dentro de su propia carpeta (`luro.toml` + `scenes/main.lscene` + `assets/sprites/` o `assets/models/`). El Editor detecta automáticamente el modo 2D/3D, aísla el Content Browser al proyecto abierto y oculta herramientas del modo contrario.
2. **Encuadre 2D exacto y cámara fija en Play Mode:** El lienzo ortográfico 2D estándar 16:9 cubre `x ∈ [-7.11, +7.11]` y `y ∈ [-4.0, +4.0]` (`ortho_size = 8.0`). Para juegos 2D de pantalla fija, etiqueta una entidad con `FixedCamera` (o usa controladores arcade como `luro.arcade.cannon_defense_2d`) para que Play Mode mantenga la cámara centrada en `(0, 0)` con auto-encuadre 16:9 sin seguir al jugador.
3. **Capas 2D deterministas (`sorting_layer`):** Asigna siempre `sorting_layer` explícito (fondo `-10`, decoración `-5`, entidades `2..7`) y guarda los sprites PNG en `<proyecto>/assets/sprites/`.
4. **Verificación obligatoria antes de entregar:** Renderiza siempre una captura real en GPU con `luro_render_screenshot`, inspecciónala visualmente y valida `luro_run_qa_and_smoke` + `luro_export_game` (`web` / `steam-windows` / móvil).
