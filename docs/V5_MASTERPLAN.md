# Luro Engine — Plan Maestro v5.0
## Arquitectura Comercial para Juegos de Cartas (CCG), Estrategia por Turnos y Live-Ops Autoritativo

> **Creado:** 2026-12-07  
> **Estado verificado:** `16 crates Rust` · `110/110 tests en verde` · `0 warnings` · **PLAN MAESTRO v5.0 COMPLETADO AL 100% ✅ (8/8 Sprints v5.0)**.  
> **Proyecto ancla de validación:** *Eternum: The War of Realms* ([Eternum_Game_Design_Document.docx](../Eternum_Game_Design_Document.docx)), diseñado como caso de prueba real para elevar **Luro Engine** a un motor capaz de construir **cualquier CCG, Roguelike de mazos, Auto Battler o juego táctico por turnos con UI compleja y multijugador autoritativo**.

---

## 1. Filosofía Arquitectónica: Addons Genéricos en Luro, Reglas como Datos por Juego

En lugar de programar *Eternum* a medida dentro del motor, cada capacidad nueva entra a **Luro Engine como un módulo/addon genérico y reutilizable** sobre el cual cualquier juego define sus propias reglas, facciones, cartas, pantallas y tableros mediante datos declarativos versionados:

```
┌─────────────────────────────────────────────────────────────────────────┐
│                    PROYECTO DE JUEGO (ej. Eternum)                      │
│   rules_config.ron · cards/*.json · factions/ · boards/*.lscene · i18n  │
└──────────────┬───────────────────────────────────────────┬──────────────┘
               │ (Datos declarativos + 0 código arbitrario)│
┌──────────────▼────────────────────┐     ┌────────────────▼──────────────┐
│  Addon #1: `luro-rules` (Crate 15)│     │  Addon #2: `luro-ui` (Crate16)│
│  Motor determinista puro (0 GPU)  │     │  Pantallas, Router, RichText  │
│  · Zonas, turnos, recursos, stack │     │  · Scroll virtual 1000+ items │
│  · 26 ops atómicas + triggers     │     │  · Drag&Drop, Tooltips, i18n  │
│  · Ventanas de reacción táctica   │     │  · Accesibilidad & Daltonismo │
│  · Proyección parcial antitrampas │     └────────────────┬──────────────┘
│  · RNG auditable + Replays        │                      │
│  · Bot IA (6 niveles) + Simulador │     ┌────────────────▼──────────────┐
└──────┬─────────────────────┬──────┘     │  `luro-render` + `luro-stdlib`│
       │                     │            │  · Event Timeline / Tweens    │
       ▼                     ▼            │  · Curvas Bézier mano/flecha  │
┌──────────────────┐  ┌──────────────────┐│  · Shaders cartas (foil/hielo)│
│ Servidor Online  │  │ `luro-net` v2    ││  · Tablero 2.5D/3D PBR + VFX  │
│ Autoritativo WSS │◄─┤ WebSocket TLS +  ├┴───────────────────────────────┘
│ + REST API v1    │  │ HTTP + Reconexión│
└──────────────────┘  └──────────────────┘
               ▲
               │  `luro-editor` (Card/Rules Editor + Simulador Balance + Replay Viewer)
               │  `luro-mcp`    (+5 Tools MCP para diseño/balance/pruebas asistidas por IA)
```

**Ventaja clave:** El mismo crate `luro-rules` corre:
1. **En el servidor autoritativo** (Rust nativo, cero GC, `<10 ms` por acción, antitrampas total).
2. **En simulaciones masivas de balance** (miles de partidas bots/minuto en CPU).
3. **En el cliente Luro** (modo offline PvE, tutoriales, previsualización de objetivos legales y reproducción de replays).
4. **En tests deterministas CI** (`estado + semilla + comandos → mismos eventos exactos`).

---

## 2. Roadmap Ejecutable v5.0 (8 Sprints)

### Sprint v5.1 — Crate #15: `luro-rules` (Núcleo Determinista Genérico de Cartas y Turnos) ✅ COMPLETADO
*Motor de reglas 100% independiente de GPU, UI, red y sistema de archivos (`State + Command → NewState + Vec<RuleEvent>`).*
- [x] **Esquema configurable de reglas (`RulesetConfig`):** número de jugadores (2 o 2v2/co-op), salud inicial, tamaño de mazo, copias ordinarias/legendarias, slots de tablero ordenados (`N=7`), límite de mano, progresión de energía (natural + temporal + **reserva de reacción**), reloj de turno, fatiga progresiva y compensación al segundo jugador.
- [x] **Zonas y entidades genéricas (`ZoneKind`, `EntityInstance`):** `Deck`, `Hand`, `Board(ordered slots)`, `Graveyard`, `Exile`, `Weapon`, `Artifacts`, `Traps`, `Quest`, `GlobalTerritory`, `Sovereign/Hero`.
- [x] **Catálogo declarativo de cartas y efectos (`CardDefinition`, JSON/RON versionado):** sin código arbitrario ejecutable; validación estricta de esquema, IDs estables, rarezas, facciones, tribus, palabras clave y límites de uso (`OncePerTurn`, `OncePerMatch`).
- [x] **Las 26 operaciones atómicas del motor:** `DealDamage`, `Heal`, `Summon`, `Destroy`, `Exile`, `DrawCard`, `DiscardCard`, `CreateCard`, `CopyCard`, `ModifyStats`, `ApplyStatus`, `RemoveStatus`, `Silence`, `Transform`, `Resurrect`, `ModifyEnergy`, `ModifyCost`, `EquipWeapon`, `ShuffleIntoDeck`, `ChooseOne`, `SelectRandomTarget`, `ScheduleEffect`, `PreventDamage`, `RedirectDamage`, `PreventDeath`, `CheckWinCondition`.
- [x] **Pipeline formal de resolución en 6 fases + Ventanas de Reacción Táctica:**
  1. Validación estricta (propietario, estado, objetivos, recursos).
  2. Pago de coste y declaración de acción pendiente.
  3. Apertura de **ventana de reacción** (máximo 1 respuesta por acción, tope por turno, auto-pase sin opciones legales, sin cadenas manuales).
  4. Revalidación de objetivos (cancelación limpia si el objetivo desapareció).
  5. Resolución de daño simultáneo, palabras clave (`Guard`, `Shield`, `Assault`, `Charge`, `Stealth`, `Poison`, `Drain`, `Freeze`, `Burn`, `Silence`, `Reborn`, `Deathrattle`, `Battlecry`, etc.), muertes y triggers en orden determinista con **límite duro anti-bucles infinitos**.
  6. Evaluación de victoria/empate y emisión de `Vec<RuleEvent>` numerados.
- [x] **RNG determinista auditable + Proyección Parcial Antitrampas (`PlayerView`):** oculta mano rival, trampas, mazo y semilla en cualquier snapshot enviado al cliente.
- [x] **Replays deterministas (`MatchReplay`):** guarda versión de reglas/catálogo, semilla, mazos iniciales, comandos y eventos resueltos para reproducción exacta y auditoría.
- [x] **Suite de pruebas de bordes (Cap. 25):** tablero lleno, mano llena, fatiga, veneno vs. escudo, silencio, destrucción simultánea, muerte simultánea, reacción que cancela objetivo, comando duplicado e idempotencia.

---

### Sprint v5.2 — Bot IA Táctico y Simulador Masivo de Balance (`luro-rules::ai` + `luro-rules::sim` + `luro-rules::deck`) ✅ COMPLETADO
*Validar diversión, ritmo y balance antes de pintar 100 pantallas.*
- [x] **Evaluador heurístico genérico de tablero:** pondera salud, amenaza letal, ventaja de cartas, presencia en tablero, energía disponible, `Guard`/`Shield`/`Stealth` y curvas de reacción, respetando siempre información oculta (`PlayerView`).
- [x] **6 perfiles de dificultad (`Beginner` → `Legendary`):** desde jugadas válidas con errores controlados hasta búsqueda de secuencias multi-acción en el turno (Beam Search sobre estado shadow sin LLM, `<5 ms` por decisión).
- [x] **Simulador headless paralelo (`BalanceSimulator`):** corre decenas/miles de partidas entre arquetipos (`Aggro`, `Control`, `Midrange`, `Combo`) con `std::thread::scope`, generando **matriz de enfrentamientos**, tasa de victoria del jugador inicial (meta 48–52%), duración media en turnos y alertas automáticas de balance.
- [x] **Validación de mazos + Códigos compartibles (`DeckCode`):** validación de legalidad por formato (`Standard`, `Eternal`, `Singleton`, `CommonOnly`), analítica de curva de energía e importación/exportación `LURO1-...` con checksum SHA-256.

---

### Sprint v5.3 — Crate #16: `luro-ui` (UI In-Game Comercial, Rich Text, Pantallas e i18n) ✅ COMPLETADO
*Resuelve el mayor cuello de botella actual de Luro para juegos con decenas/cientos de vistas.*
- [x] **Motor de UI In-Game listo para `luro-runtime` y `luro-editor` (`render_egui`):** temas personalizables (`GameUiTheme::dark_fantasy_obsidian()` y `modern_slate()`), fuentes escalables y renderizado vectorial nítido sobre `wgpu`/`egui`.
- [x] **Screen Router & Modal Stack (`ScreenRouter`, `ModalSpec`, `UiScreenDocument`):** pila declarativa de pantallas (`Splash → Login → MainMenu → ModeSelect → DeckBuilder → Matchmaking → CombatBoard → Results`) + modales reutilizables (confirmaciones, inspección ampliada de carta, historial, cementerio/exilio, pausa, reconexión) y persistencia JSON/RON.
- [x] **Componentes complejos nativos:**
  - **Rich Text Engine (`parse_rich_text`):** `<b>`, `<i>`, `<color=#RRGGBB>`, `<icon=...>` y `<kw=...>` con *tooltips* localizados automáticos al *hover*.
  - **Virtual Scroll Grid (`VirtualGridWindow` + `CatalogFilter`):** calcula en `O(1)` el rango visible para renderizar catálogos de 1.000+ cartas a 60 FPS con filtros en tiempo real.
  - **Gráficas UI integradas:** curva de energía del mazo (`render_energy_curve_chart`) y reloj visual de turno/reacción (`render_turn_clock`).
  - **Interacción accesible:** soporte de alternativa clic-clic (`click_to_target_alternative`) y escalado de texto (`0.8..=1.6`).
- [x] **Sistema de Localización (`I18nCatalog`) y Accesibilidad (`AccessibilitySettings`):** tablas versionadas con interpolación `{var}`, cambio de idioma en caliente, 4 modos de daltonismo + Alto Contraste (`remap_color_for_accessibility`) y modo de movimiento reducido.
- [x] **Narrativa/Campaña y Modo Streamer (`StorySequenceRunner`):** escenas de diálogo/campaña con retrato de Soberano, *typewriter* respetuoso de `reduced_motion`, subtítulos, opciones ramificadas, cues de voz/`CinematicTrack` y ofuscación de nombres/códigos en Modo Streamer.

---

### Sprint v5.4 — Secuenciador de Animaciones Tween, Curvas Bézier y Shaders de Cartas (`luro-render` + `luro-stdlib` + `luro-audio` v2) ✅ COMPLETADO
*El "Game Feel" táctil y espectacularidad visual desacoplados del reloj lógico.*
- [x] **Motor de Tweening (`TweenTrack` + `Easing`):** interpolación fluida de posición, rotación 3D, escala con curvas `Linear`, `EaseOutCubic`, `EaseInOutCubic`, `EaseOutBack`, `Elastic` y `Spring`.
- [x] **Cola Secuenciadora de Eventos Visuales (`VisualEventQueue`):** traduce eventos a animaciones encadenadas con modos de velocidad **`Full` / `Fast` / `ReducedMotion` / `Competitive`** sin alterar nunca las reglas ni el reloj lógico (`ReducedMotion` anula sacudidas de cámara).
- [x] **Layout físico 2.5D/3D de tablero de cartas (`Tabletop25DLayout` / `luro.cards.tabletop_25d`):**
  - Arco dinámico en abanico para mano propia y rival (`compute_hand_fan` con elevación y zoom al *hover*).
  - **Flecha curva Bézier (`QuadraticBezier` + `sample_polyline`)** con tangentes para objetivos y trayectorias de hechizos.
  - **7 slots compactables ordenados (`compute_board_slots`)** con apertura automática de hueco al arrastrar una criatura.
- [x] **Shaders WGSL de Cartas y Estados (validados con `naga`):** 5 presets nuevos en `ShaderGraph` (`CardGoldenFoil`, `CardPrismaticHolo`, `CardShieldAura`, `CardFrozenIce`, `CardBurnEmbers`) compilando a PBR + Live Scene WGSL.
- [x] **Audio Adaptativo y Cola de Voces (`luro-audio` v2 — Cap. 15.3):** streaming `.ogg` (Vorbis) / `.wav` con `play_audio_file`, **cola priorizada no superpuesta (`AdaptiveAudioDirector` + `VoicePriority`)** y **música adaptativa por capas (*stems*)** según salud restante y turno de combate.

---

### Sprint v5.5 — Red Autoritativa WebSocket TLS + HTTP REST + Servidor de Partidas (`luro-net` v2) ✅ COMPLETADO
*Extiende `luro-net` (hoy UDP LAN) hacia infraestructura competitiva segura.*
- [x] **Transporte Cliente/Servidor WebSocket RFC 6455 (`crates/luro-net/src/ws.rs`):** handshake `Sec-WebSocket-Accept` (verificado con vector oficial RFC 6455 §1.3), framing `Text`/`Ping`/`Pong`/`Close` con masking y protocolo tipado `ClientWireMessage`/`ServerWireMessage`.
- [x] **Protocolo de Reconexión Automática y Resiliencia (`ReconnectPolicy`):** backoff exponencial, presupuesto acumulado de ausencia y resincronización exacta de deltas desde `last_confirmed_event_seq`.
- [x] **Servidor Autoritativo de Partidas (`AuthoritativeMatchServer` en `crates/luro-net/src/match_server.rs`):** aloja múltiples salas `LiveMatchRoom` corriendo `RuleEngine` de `luro-rules`, deriva identidad estrictamente del token de sesión (anti-spoof), aplica *rate limiting*, idempotencia y exporta `MatchReplay` al finalizar.
- [x] **Puente de Plataforma HTTP (`/api/v1/...` en `crates/luro-net/src/platform_api.rs`):** `PlatformApiClient` tipado sobre `ureq` (HTTPS + Bearer JWT + `X-Idempotency-Key`) cubriendo perfil, catálogo, mazos, matchmaking, replays, compras y manifiesto CDN.
- [x] **Modo Espectador Diferido (`SpectatorView`) y Telemetría Cliente (`crates/luro-runtime/src/telemetry.rs`):** buffer histórico configurable (`spectator_delay_secs`) para evitar *stream sniping* en directo + `ClientTelemetryTracker` (FPS, frame p95, latencia p95, desconexiones/reconexiones y errores).

---

### Sprint v5.6 — Streaming Remoto de Contenido CDN y `.lpak` v3 (`luro-runtime`) ✅ COMPLETADO
*Actualizaciones de cartas, balance, cosméticos y expansiones sin reinstalar el cliente.*
- [x] **Manifiesto de Contenido Versionado (`ContentManifestV3` en `crates/luro-runtime/src/cdn_packs.rs`):** descarga diferencial por versión desde S3/CDN (`download_https_pack` con `ureq` TLS o fetcher inyectable), verificación criptográfica SHA-256 (`sha256_hex`) antes de commit atómico y caché persistente en disco (`CdnPackCache`).
- [x] **`.lpak` v3 Modular por Expansión / Idioma / Tablero (`pack_modular_lpak_v3` + `ContentPackKind`):** empaquetado modular comprimido para `CoreCatalog`, `Expansion`, `Locale`, `BoardCosmetic` y `AudioVoices` con lectura directa `read_entry` desde caché verificada.
- [x] **Versionado Seguro de Partidas Activas (`pin_active_match` / `unpin_active_match`):** protege los packs en uso por partidas abiertas durante parches en vivo y purga automáticamente versiones obsoletas solo cuando ya no quedan partidas activas ancladas.

---

### Sprint v5.7 — Editor Visual de Cartas/Reglas + Nuevas Herramientas en `luro-mcp` (`luro-editor` + `luro-mcp`) ✅ COMPLETADO
*Productividad x10 para diseñar, probar y balancear cientos de cartas.*
- [x] **Pestaña `Rules & Cards Studio` en `luro-editor` (`crates/luro-editor/src/rules_studio.rs`):**
  - Editor visual del catálogo de cartas (coste, ataque, salud, facción, rareza, palabras clave, triggers y operaciones atómicas) con vista previa 2.5D en vivo (`luro-ui`) y curva de energía.
  - **Botón "Simular Partidas" (20 / 100 / 500)** dentro del Editor con tabla visual de matriz de *winrates* por arquetipo, winrate de jugador inicial y alertas automáticas de balance.
  - **Visor de Replays (`Replay Viewer`)** con línea de tiempo paso a paso, reconstrucción de tablero/soberanos y verificación 100% de determinismo (`RuleEngine::replay_from_scratch`).
- [x] **+5 Tools MCP en `luro-mcp` (de 17 → 22 tools en `crates/luro-mcp/src/rules_ui_tools.rs`):**
  - `luro_rules_define_card` — crea/actualiza y valida una carta (y Soberano opcional) declarativa en el catálogo `.json`/`.ron` del proyecto.
  - `luro_rules_validate_catalog` — audita consistencia, referencias de assets, curva de energía, anomalías de balance y legalidad de mazos.
  - `luro_rules_simulate_matches` — corre simulaciones paralelas deterministas bot vs. bot, devuelve `MatchupMatrix` JSON y guarda un `MatchReplay` de muestra opcional.
  - `luro_rules_inspect_replay` — inspecciona un replay determinista paso a paso, verifica determinismo bit a bit y devuelve snapshot exacto del tablero en cualquier comando.
  - `luro_ui_generate_screen` — genera/edita pantallas declarativas `UiScreenDocument` (`.json`/`.ron`) de `luro-ui` con 8 presets comerciales y catálogo `I18nCatalog` opcional.

---

### Sprint v5.8 — Validación Real: Vertical Slice de *Eternum* + Preparación Móvil/Comercial ✅ COMPLETADO
*Criterio de éxito del Capítulo 36 del GDD: validar la experiencia real de juego antes de escalar a 300 cartas y 118 pantallas.*
- [x] **Vertical Slice jugable de *Eternum* en `examples/eternum_vertical_slice/` (generado reproduciblemente con `crates/luro-mcp/examples/build_eternum_slice.rs` y verificado E2E en `crates/luro-mcp/tests/eternum_vertical_slice.rs`):**
  - 2 facciones completas (*Orden Celestial* + *Legión de los Condenados*), 2 Soberanos con poderes (*Aurelia* + *Malachar*), **60 cartas declarativas (`rules/catalog.json`)** y reacciones tácticas completas.
  - **Balance Matemático Validado (`BalanceSimulator`, 100 partidas):** *Orden Celestial* **47.0%** vs. *Legión Condenada* **53.0%**, Jugador Inicial **49.0%** (dentro de la banda 48%–52%), **0 alertas de balance** y replay determinista (`replays/eternum_sample_match.json`) verificado bit a bit.
  - Tablero 2.5D/3D PBR oscuro de fantasía épica (`scenes/main.lscene` + captura GPU `preview.png` inspeccionada visualmente, QA **`A+ 100/100`**, Smoke 60 frames aprobado), 4 pantallas declarativas `luro-ui` + `ui/i18n.json` ES/EN, 2 mazos competitivos de 30 cartas con `LURO1-...` `DeckCode`, duelo 1v1 en `AuthoritativeMatchServer` con reconexión y `SpectatorView` diferido, y pack modular `.lpak` v3 CDN verificado con SHA-256 (`packs/eternum_core_v1.lpak`).
- [ ] **Hoja de Ruta Móvil Nativa (Fase Post-Validación v5.9+):**
  - Puente nativo de teclado virtual y gestos táctiles Android/iOS sobre `winit`/`luro-runtime`.
  - Adaptadores certificados para **Google Play Billing / Apple StoreKit (IAP)**, **Sign in with Apple / Google (OIDC)** y notificaciones push.
  - Escalamiento del backend Live-Ops (PostgreSQL + Redis + libro contable + Admin React + 6 facciones / 300 cartas / Arena / Expediciones PvE).

---

## 3. Matriz de Reutilización: Qué Gana Luro Engine para Todos tus Próximos Juegos

| Módulo nuevo en Luro | Sirve para *Eternum* (CCG) | Sirve para futuros proyectos |
| :--- | :---: | :--- |
| **`luro-rules`** | Reglas, reacciones, balance, bots, replays | Roguelikes de mazos, RPGs por turnos, Auto Battlers, juegos de mesa |
| **`luro-ui`** | 118 pantallas, constructor, tienda, i18n | Inventarios RPG, menús complejos, árboles de habilidades, HUDs profesionales |
| **Tweening & Event Queue** | Cartas en abanico, flechas, impactos, sobres | Juice en 2D/3D, UI animada, cutscenes, efectos de combate |
| **`luro-net` v2 (WSS + REST)** | Combate autoritativo 1v1/2v2, reconexión | Cualquier juego online competitivo, rankings, perfiles, guardado en nube |
| **`.lpak` v3 CDN** | Expansiones sin reinstalar | DLCs, eventos temporales, mods verificados, descarga progresiva móvil |
| **MCP + Balance Studio** | Diseñar y balancear 300–1000 cartas con IA | Crear y testear sistemas de economía/combate de cualquier género |

---

## 4. Orden Recomendado de Ejecución Inmediata

1. **Bloque 1 (Núcleo jugable sin fricción — Sprints v5.1 + v5.2):** Construir `crates/luro-rules` completo con el pipeline de 6 fases, reacciones tácticas, 26 operaciones, proyección parcial, replays, Bot IA y simulador masivo + suite exhaustiva de pruebas deterministas. *(Aquí ya podemos simular miles de partidas reales de Eternum con 60 cartas y validar el balance matemático en segundos.)*
2. **Bloque 2 (Experiencia visual y táctil — Sprints v5.3 + v5.4):** Construir `crates/luro-ui` + motor de Tweening / curvas Bézier / tablero 2.5D/3D / shaders de cartas. *(Aquí Eternum ya se ve, se arrastra y se siente como un CCG real en PC y WebGPU.)*
3. **Bloque 3 (Online autoritativo + Productividad MCP — Sprints v5.5 + v5.6 + v5.7):** `luro-net` v2 WebSocket TLS + servidor autoritativo + `.lpak` v3 CDN + Editor de Cartas/Balance + 5 tools nuevas en `luro-mcp`.
4. **Bloque 4 (Vertical Slice de *Eternum* — Sprint v5.8):** Armar las 2 facciones, 60 cartas, tablero épico, duelo online 1v1 y pruebas humanas reales; luego pasar a Fase Móvil/IAP y escalado a 300 cartas.

---

## 5. Siguiente Plan Maestro

- **[Plan Maestro v6.0 — Upgrade Profesional AAA de *Eternum* & Cliente CCG 3D (`V6_ETERNUM_AAA_UPGRADE_PLAN.md`)](V6_ETERNUM_AAA_UPGRADE_PLAN.md):** Upgrade completo de UI esculpida PNG, arte pintado dark-fantasy, tablero 3D PBR (MSAA 4x + Bloom + SSAO), banco de audio customizado con música adaptativa, VFX cinematográficos (*hit-stop*, sprites aditivos, Parallax Foil) y bestias 3D articuladas + cargador `.glb` con GPU Skinning.
