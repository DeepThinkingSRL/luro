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
3. Cada vez que tu chat IA cree o edite una escena con `luro-mcp`, el Viewport 3D del Editor se actualiza en tiempo real con **Undo (`Ctrl+Z`) atómico**.
4. Si el Editor está cerrado, `luro-mcp` funciona igualmente en modo **headless** directo sobre los archivos del proyecto.

---

## 4. Las 17 Herramientas MCP Disponibles

| Tool | Qué hace |
| :--- | :--- |
| `luro_new_project` | Crea proyecto nuevo (`luro.toml` + `scenes/main.lscene`) desde 7 plantillas jugables |
| `luro_inspect_scene` | Lee toda la escena (entidades, scripts, clima, terreno, UI) en JSON estructurado |
| `luro_spawn_entity` | Crea entidades 3D/2D con mesh/sprite, PBR, física Rapier, luces, partículas GPU y scripts |
| `luro_edit_entity` | Modifica transform, material PBR, tag o scripts de una entidad existente |
| `luro_delete_entities` | Elimina entidades por nombre, tag o subcadena |
| `luro_apply_ai_tools` | Ejecuta un lote de `AiToolCall` (`dress_biome`, `sculpt_terrain`, `spawn_water`, etc.) |
| `luro_sculpt_or_paint_terrain` | Esculpe colinas/valles o pinta caminos/piedra/pasto/nieve (Splatmap 4 capas) |
| `luro_set_environment` | Ajusta hora solar (0–24h), clima GPU (`clear`/`rain`/`snow`/`embers`) y ciclo día/noche |
| `luro_create_material` | Crea un material PBR `.lmat` reutilizable y lo aplica opcionalmente |
| `luro_create_blueprint` | Genera un Blueprint visual `.lblueprint`, lo compila a Luau `--!strict` validado y lo adjunta |
| `luro_write_luau_script` | Valida un script Luau `--!strict` en sandbox, lo guarda y lo adjunta |
| `luro_validate_wgsl` | Valida shaders WGSL personalizados o presets de `ShaderGraph` con `naga` |
| `luro_search_vault_and_stdlib` | Busca mecánicas ya existentes en `Luro Vault` y `luro-stdlib` (0 código extra) |
| `luro_render_screenshot` | Renderiza la escena en GPU (`wgpu` PBR / 2D) a PNG y devuelve la imagen al chat |
| `luro_generate_2d_sprite` | Sintetiza sprites 2D estilo caricatura en PNG transparente (`prehistoric_bg`, `flintstone_cart`, `stone_wheel`, `cannon_barrel`, `dino_egg`, `bomb`, `bird_sheet`, `cloud`) |
| `luro_run_qa_and_smoke` | Ejecuta auditoría AI QA + simulación headless determinista de 60+ frames |
| `luro_export_game` | Cocina `.lpak` v2 y exporta build listo para `steam-windows`, `steam-linux`, `steam-macos`, `android`, `ios` o `web` (itch.io) |

### Recursos MCP (`resources/read`)
- `luro://stdlib/capabilities` — Lista completa de scripts nativos `luro.*` y sus parámetros.
- `luro://vault/catalog` — Catálogo del Luro Vault local.
- `luro://templates/list` — Plantillas jugables disponibles.
- `luro://editor/status` — Estado en vivo del puente Live-Link del Editor.

---

## 5. Estándares de Calidad para Futuros Proyectos (2D y 3D)

1. **Proyectos 100% limpios y aislados:** Inicia siempre desde `blank_2d` (2D) o `blank_3d` (3D) dentro de su propia carpeta (`luro.toml` + `scenes/main.lscene` + `assets/sprites/` o `assets/models/`). El Editor detecta automáticamente el modo 2D/3D, aísla el Content Browser al proyecto abierto y oculta herramientas del modo contrario.
2. **Encuadre 2D exacto y cámara fija en Play Mode:** El lienzo ortográfico 2D estándar 16:9 cubre `x ∈ [-7.11, +7.11]` y `y ∈ [-4.0, +4.0]` (`ortho_size = 8.0`). Para juegos 2D de pantalla fija, etiqueta una entidad con `FixedCamera` (o usa controladores arcade como `luro.arcade.cannon_defense_2d`) para que Play Mode mantenga la cámara centrada en `(0, 0)` con auto-encuadre 16:9 sin seguir al jugador.
3. **Capas 2D deterministas (`sorting_layer`):** Asigna siempre `sorting_layer` explícito (fondo `-10`, decoración `-5`, entidades `2..7`) y guarda los sprites PNG en `<proyecto>/assets/sprites/`.
4. **Verificación obligatoria antes de entregar:** Renderiza siempre una captura real en GPU con `luro_render_screenshot`, inspecciónala visualmente y valida `luro_run_qa_and_smoke` + `luro_export_game` (`web` / `steam-windows` / móvil).
