# Eternum: The War of Realms — Vertical Slice (Luro Engine v5.0)

Vertical Slice jugable y verificable de **Eternum: The War of Realms** construido **100% mediante datos declarativos versionados** sobre los addons genéricos de **Luro Engine v5.0** (`luro-rules`, `luro-ui`, `luro-stdlib::tabletop`, `luro-net` v2, `luro-runtime::cdn_packs`, `luro-editor` Rules & Cards Studio y `luro-mcp`).

![Eternum Dark Fantasy Tabletop Arena](preview.png)

## Contenido Verificado
- **60 cartas declarativas (`rules/catalog.json`)** y **2 Soberanos**:
  - **Orden Celestial (30 cartas)** — Soberana *Aurelia* (Poder: Curar 2 HP) · *Guard, Shield, Assault, DoubleAttack, Exile, PreventDeath (Aurelius)*.
  - **Legión de los Condenados (30 cartas)** — Soberano *Malachar* (Poder: Infligir 2 daño) · *Charge, Drain, Poison, Stealth, Reborn, Resurrect, Freeze*.
- **2 mazos competitivos de 30 cartas (`decks/`)** con códigos compartibles `LURO1-...` (`decks/deck_codes.json`).
- **Balance Matemático Verificado (`BalanceSimulator`, 100 partidas bot vs. bot):**
  - *Alba de Aurelia (Orden Celestial)*: **47.0%**
  - *Cenizas de Malachar (Legión Condenada)*: **53.0%**
  - *Jugador Inicial (P0)*: **49.0%** (dentro de la banda objetivo **48%–52%**) · **0 alertas de balance**.
- **Replay Determinista (`replays/eternum_sample_match.json`):** verificado bit a bit con `RuleEngine::replay_from_scratch`.
- **4 Pantallas Declarativas `luro-ui` (`ui/screens/`)** + **Localización ES/EN (`ui/i18n.json`)**.
- **Tablero 2.5D/3D PBR (`scenes/main.lscene`):** Obsidiana, Oro Fundido, Cristal Arcano y Carmesí · QA **`A+ (100/100)`** · Smoke Test 60 frames aprobado.
- **Pack Modular CDN `.lpak` v3 (`packs/eternum_core_v1.lpak` + `packs/content_manifest.json`):** verificado con SHA-256.

## Cómo Jugar, Probar o Regenerar
```powershell
# JUGAR AHORA MISMO 1v1 interactivo contra Bot IA (6 niveles, Mulligan, reacciones, flecha Bézier, audio):
cargo run --bin luro-ccg

# Verificar toda la integración E2E (reglas, online 1v1 autoritativo, UI, CDN .lpak v3 y QA/Smoke):
cargo test -p luro-mcp --test eternum_vertical_slice

# Abrir el tablero y el Rules & Cards Studio en el Editor visual:
cargo run -p luro-editor -- examples/eternum_vertical_slice/scenes/main.lscene

# Regenerar el catálogo, re-simular 100 partidas y renderizar preview.png en GPU:
cargo run -p luro-mcp --example build_eternum_slice
```
