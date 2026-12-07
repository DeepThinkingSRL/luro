# Luro Engine — Plan Maestro v4.0
## Luro MCP Native: El Primer Motor de Juegos 2D/3D Controlable por Agentes IA (Antigravity, Claude, ChatGPT, Cursor)

> **Creado:** 2026-12-07  
> **Estado verificado:** `14 crates Rust` (con `luro-mcp`) · `85/85 tests en verde` · `0 warnings` · **PLAN MAESTRO v4.0 COMPLETADO AL 100% (4/4 Sprints ✅)**.

---

## 1. Visión v4.0: No Reinventes el Motor en Cada Juego

Cuando le pides a Claude, Antigravity o ChatGPT crear un juego desde cero, normalmente desperdicia miles de tokens reescribiendo físicas, cámaras, colisiones, shaders, HUD y empaquetado.

Con **Luro MCP (`crates/luro-mcp`)**, cualquier agente compatible con el **Model Context Protocol (JSON-RPC 2.0 sobre `stdio`)** se conecta directamente a Luro Engine y dispone de:
- **16 herramientas atómicas** para crear proyectos, esculpir/pintar terrenos, vestir biomas, colocar/editar entidades, crear materiales `.lmat`, compilar Blueprints `.lblueprint` → Luau `--!strict`, validar shaders WGSL con `naga`, buscar en `Luro Vault` + `luro-stdlib`, correr auditorías QA + Smoke Tests y exportar builds comerciales (Steam / Android / iOS / WebGPU itch.io).
- **Visión visual real (`luro_render_screenshot`)**: el servidor MCP renderiza la escena en GPU (`wgpu` GGX PBR + CSM + Skybox + Agua + Terreno) a PNG y devuelve la imagen base64 al agente para inspección y autocorrección visual.
- **Puente Live-Link con `luro-editor` (`127.0.0.1:7799`)**: si el Editor está abierto, cada cambio del agente aparece en vivo dentro del Viewport 3D con **Undo (`Ctrl+Z`) atómico**. Si está cerrado, trabaja en modo headless directo sobre disco.

---

## 2. Roadmap Ejecutable v4.0 (4 Sprints)

### Sprint v4.1 — Render GPU Offscreen a PNG (`luro-render`) ✅ COMPLETADO
- [x] `render_world_to_png_bytes` en `luro-render`: renderizado PBR completo (`WgpuSceneRenderer`) a textura `COPY_SRC` → buffer staging → PNG en memoria (y guardado a archivo) con presets de cámara (`isometric`, `front`, `top`, `player`, o coordenadas libres), verificado con `offscreen_gpu_screenshot_outputs_valid_png_bytes`.

### Sprint v4.2 — Crate #14: `crates/luro-mcp` (Servidor MCP Completo) ✅ COMPLETADO
- [x] Protocolo MCP JSON-RPC 2.0 sobre `stdio` (`initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read`) y comando `luro mcp` en `luro-cli`.
- [x] **16 herramientas MCP** de creación, inspección, terreno, materiales, blueprints, Luau, WGSL, Vault/stdlib, screenshot GPU, QA+Smoke y exportación comercial.
- [x] **4 MCP Resources** (`luro://stdlib/capabilities`, `luro://vault/catalog`, `luro://templates/list`, `luro://editor/status`).
- [x] Suite E2E (`mcp_builds_tests_screenshots_and_exports_full_game_from_scratch`) creando un juego jugable desde cero vía JSON-RPC MCP, renderizando PNG en GPU, pasando QA + Smoke y exportando WebGPU itch.io.

### Sprint v4.3 — Puente Live-Link con el Editor (`127.0.0.1:7799`) ✅ COMPLETADO
- [x] Listener TCP local no-bloqueante en `crates/luro-editor/src/live_link.rs` para recibir recargas/ediciones en vivo desde `luro-mcp` con transacción de Undo (`Ctrl+Z`) e indicador `MCP: ON` en la barra superior.
- [x] Notificación automática desde `luro-mcp` hacia el Editor abierto cuando una herramienta modifica una escena.

### Sprint v4.4 — Integración Plug-and-Play para Clientes MCP ✅ COMPLETADO
- [x] Archivo de configuración listo (`mcp_config.example.json`) y guía rápida (`docs/MCP_GUIDE.md`) para conectar **Antigravity**, **Claude Desktop**, **Claude Code**, **Cursor** y **ChatGPT**.
- [x] Validación completa del workspace (`0 warnings`, `85/85` tests en verde).
