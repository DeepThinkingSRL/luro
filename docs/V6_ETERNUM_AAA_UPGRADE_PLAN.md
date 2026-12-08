# Plan Maestro v6.0 — Upgrade Profesional AAA de *Eternum* & Cliente CCG 3D (`luro-ccg`)

> **Estado:** Aprobado para ejecución por fases jugables (`cargo run --bin luro-ccg`)  
> **Base actual:** Plan Maestro v5.0 completado 100% (`8/8` sprints) + Etapa 1 jugable 1v1 con Cartas Vivas, Bestias 3D en tablero, layout referencia Hearthstone y colocación interactiva en los 7 recuadros físicos (`a39bc6c`).  
> **Referentes de calidad:** *Hearthstone* (claridad táctil y siluetas), *Legends of Runeterra* (cinemática de invocación y game feel), *Yu-Gi-Oh! Master Duel* (arena 3D PBR y presencia de criaturas en mesa).  
> **Principio Luro Engine:** Cada mejora de renderizado, UI texturizada, VFX, audio y pipeline `.glb` se diseña de forma reutilizable para cualquier juego creado con Luro Engine.

---

## 1. Diagnóstico Técnico: Capacidades AAA Ya Presentes en Luro Engine

El motor ya cuenta con infraestructura de alto nivel lista para activarse y alimentarse con assets de producción dentro de `luro-ccg`:

| Subsistema | Capacidad existente en Luro Engine | Estado actual en `luro-ccg` |
| :--- | :--- | :--- |
| **Render 3D (`luro-render`)** | HDR `Rgba16Float`, **MSAA 4x**, **Bloom HDR**, **SSAO**, **ACES Filmic**, **CSM 2048px (3 cascadas)**, 128 Point Lights, mapas PBR (`Albedo`/`Normal`/`Roughness`), shaders WGSL custom y **GPU Skinning `.glb` (64 huesos)**. | `msaa_4x: false`, primitivas lisas sin texturas PBR, sin cartas 3D texturizadas ni modelos `.glb` riggeados. |
| **UI & Arte (`luro-ui` + `ccg_vfx`)** | Atlas de texturas PNG con override automático (`assets/cards/<id>.png`), Foil shimmer, flechas Bézier, temas oscuros. | Marcos HUD y cartas dibujados con rectángulos/círculos planos de `egui` + retratos procedurales básicos. |
| **VFX & Game Feel (`ccg_vfx`)** | Motor 60–144 FPS de partículas, shockwaves, proyectiles curvos, lunges 3D, trauma de cámara y rituales de invocación. | Partículas circulares sólidas sin sprites aditivos, sin *hit-stop* ni cámara dinámica en jugadas épicas. |
| **Audio (`luro-audio`)** | Reproducción hardware `rodio` (`.wav`/`.ogg`), 6 buses (`Master`, `Music`, `Sfx`, `Ui`, `Ambience`, `Voice`), **`AdaptiveAudioDirector`** (3 stems por intensidad) y cola priorizada de voces con subtítulos (`VoiceCueRequest`). | Solo presets sintéticos retro (`Jump`, `CoinPickup`, `LaserHit`) y música ambiental básica. |

---

## 2. Dirección de Arte & Propuesta en 5 Pilares

### Pilar 1 — Dirección de Arte & UI Esculpida (*"Obsidian & Sacred Gold"*)
- **Sistema de Marcos PNG de alta resolución** (`assets/ui/`) sustituyendo las formas geométricas planas:
  - **Marcos de carta por rareza**: Hierro forjado (Común), Zafiro cincelado (Rara), Amatista rúnica (Épica) y **Filigrana dorada con corona/alas en relieve (Legendaria)**.
  - **Retratos de Soberanos**: Arco gótico metálico texturizado, orbe de vida con efecto de cristal/líquido carmesí, escudo de armadura forjada y medallón de Poder de Soberano con bisel giratorio y gema superior de coste.
  - **Bandeja de Energía / Maná**: Barra de piedra tallada con cristales facetados luminosos y ranuras arcanas púrpuras para la Reserva de Reacción.
  - **Botón `END TURN` mecánico**: Emblema esculpido de piedra/oro que brilla en ámbar cuando hay jugadas disponibles, cambia a verde esmeralda cuando ya no quedan acciones posibles, y rota con animación táctil al cerrar turno.
  - **Cajas de Mazo & Menú Principal**: Mazos físicos texturizados en perspectiva + pantalla de inicio cinematográfica flotando sobre la arena 3D viva.
- **Tipografía & Micro-UX**:
  - Tipografía serif de fantasía épica (estilo *Cinzel / Trajan*) para títulos, nombres y estadísticas con contorno oscuro y alto contraste.
  - Iconos gráficos propios por Keyword (`Guard`, `Shield`, `Drain`, `Poison`, `Charge`, `Assault`, `Stealth`, `DoubleAttack`) tanto en el tablero como en tooltips.

### Pilar 2 — Arte de Cartas & *Living Cards*
- **Ilustraciones pintadas dark-fantasy** en `assets/cards/<id>.png`, retratos oficiales de Soberanos (`assets/cards/sovereign_aurelia.png`, `assets/cards/sovereign_malachar.png`) y reverso grabado de Eternum (`assets/ui/card_back.png`).
- **Parallax 2.5D + Foil/Holográfico dinámico**: Al pasar el cursor o arrastrar una carta en mano, la ilustración se desplaza en profundidad respecto al marco y un destello dorado/iridiscente recorre las cartas Épicas y Legendarias según el ángulo del cursor.
- **Carta 3D real en el tablero**: Sustituir el bloque liso debajo de cada bestia por una placa de carta 3D texturizada con la ilustración real de la criatura y marco emisivo metálico apoyada exactamente sobre su recuadro de obsidiana.

### Pilar 3 — Escenario 3D PBR & Modelados de Bestias
- **Arena 3D PBR cinematográfica**:
  - Activar **MSAA 4x + Bloom HDR calibrado + SSAO + ACES Filmic** en `luro-ccg`.
  - Aplicar mapas PBR (*Albedo + Normal + Roughness*) de obsidiana tallada, oro envejecido, mármol celestial y grieta arcana central.
  - **7 recuadros físicos reactivos**: Runas grabadas en cada losa que se encienden físicamente en 3D con iluminación dinámica cuando el jugador arrastra o selecciona una criatura para invocar.
- **Bestias 3D de siguiente nivel (arquitectura híbrida)**:
  1. **Esculturas articuladas multi-parte con emisivos** (alas batientes, armas/ojos/runas con brillo Bloom, postura de preparación antes del golpe, retroceso al recibir daño y disolución al morir) como estándar inmediato para todas las criaturas.
  2. **Cargador automático de modelos `.glb` riggeados (`assets/models/<card_id>.glb`)**: Aprovechando el GPU Skinning ya existente en `luro-render`, cualquier carta con un `.glb` dedicado carga automáticamente su malla y clips (`Idle`, `Summon`, `Attack`, `Hit`, `Death`).

### Pilar 4 — VFX Cinematográficos & *Game Feel* ("Juice")
- **Texturas de partículas aditivas** (`assets/vfx/`): chispas, humo volumétrico, sellos rúnicos giratorios, destellos solares, brasas y fragmentos de cristal en vez de círculos planos.
- **Hit-Stop & Cámara Dinámica**:
  - Micro-pausa de impacto (**40–60 ms**) + destello de `PointLight` 3D temporal en golpes fuertes y ataques letales.
  - Ligero *zoom-in* / enfoque cinematográfico de cámara 3D en invocaciones Legendarias y golpes definitivos al Soberano.
- **VFX diferenciados por arquetipo y keyword**:
  - *Invocación*: Sello rúnico 3D giratorio en el recuadro elegido + columna de energía + onda expansiva de polvo.
  - *Shield*: Domo hexagonal translúcido que **estalla en fragmentos de cristal** al absorber daño.
  - *Seraph / Drain / Poison / Behemoth*: Rayo solar descendente, orbes de alma con estela curva hacia el Soberano, neblina venenosa persistente y fractura ardiente en el impacto.

### Pilar 5 — Diseño Sonoro Customizado (Cero Beeps Retro)
Sustituir todos los presets sintéticos retro por un **banco de audio dark-fantasy real (`.wav`/`.ogg`)** en `assets/audio/`:
- **Foley táctil de cartas (`sfx/card_*.wav`)**: roce de pergamino al hacer hover, *whoosh* aéreo al arrastrar, golpe de piedra/pergamino al materializar en recuadro, barajado al robar.
- **Combate y magia (`sfx/combat_*.wav`)**: impactos escalados por magnitud de daño (ligero / medio / masivo con *sub-bass*), choque metálico, cristal quebrándose (*Shield*), campana y coro celestial para Legendarias, crepitar oscuro para la Legión, chispa de cristal al ganar energía.
- **Música adaptativa en 3 capas (`music/eternum_*.wav|.ogg`)**: conectada en vivo a `AdaptiveAudioDirector` (`CalmMenu` → `Opening` → `MidBattle` → `ClimaxLowHp` < 35% HP → `Victory`).
- **Sistema de Voces & Subtítulos**: Cues de entrada/poder/victoria para Aurelia y Malachar enlazados a `VoiceCueRequest` con subtítulos elegantes no intrusivos.

---

## 3. Fases de Implementación Verificables

Cada fase deja `cargo run --bin luro-ccg` 100% jugable, compilando con **0 warnings** y listo para probarse en vivo antes de pasar a la siguiente.

### Fase 6.1 — UI Esculpida + Arte PNG + Tablero PBR + MSAA/Bloom ✅ COMPLETADA
- [x] Activar **MSAA 4x**, **Bloom HDR**, **SSAO** y perfil **ACES** (*"Obsidian & Sacred Gold"*) en `luro_ccg.rs`.
- [x] Generar e integrar **texturas PBR (Albedo + Normal Map)** en `ccg_ui_assets.rs` + `WgpuSceneRenderer::register_pbr_rgba` para la arena 3D (`pbr://obsidian_board`, `pbr://sacred_gold`, `pbr://arcane_rift`, `pbr://plinth_celestial`, `pbr://plinth_legion` y `pbr://plinth_active` reactivo al invocar en los 7 recuadros).
- [x] Generar e integrar **sprites PNG esculpidos de UI** (`UiSpriteAtlas` reutilizable en `examples/eternum_vertical_slice/assets/ui/`):
  - Marcos de carta con ventana alfa perfecta (`frame_common.png`, `frame_rare.png`, `frame_epic.png`, `frame_legendary.png`), reverso dark-fantasy pintado (`card_back.png`).
  - Arco gótico de Soberano (`sovereign_frame_celestial.png` / `sovereign_frame_legion.png`), orbe cristalino de HP (`hp_orb.png`), cristales facetados de energía/reserva y botón mecánico `END TURN` (ámbar con jugadas disponibles / verde esmeralda sin jugadas).
- [x] Generar e integrar **12 ilustraciones dark-fantasy pintadas en alta resolución** para Soberanos (`sov_aurelia.png`, `sov_malachar.png`), las 6 Legendarias y cartas clave en `examples/eternum_vertical_slice/assets/cards/`.
- [x] Renderizar **carta 3D texturizada (`card3d://<id>`)** sobre el recuadro físico debajo de cada bestia invocada + iconos gráficos vectoriales propios de Keywords (`paint_keyword_badges_row`) y tipografía serif con contorno oscuro.

### Fase 6.2 — Banco de Audio Dark-Fantasy Customizado & Música Adaptativa
- [x] Crear/integrar el banco completo `.wav` en `examples/eternum_vertical_slice/assets/audio/` (`sfx/` + `music/`, 15 SFX dark-fantasy acústicos + 3 stems musicales sincronizados a 120 BPM en Re menor vía `luro_audio::ensure_dark_fantasy_audio_bank`, sin sobrescribir grabaciones de artista).
- [x] Extender `AudioEngine` (`play_audio_file_pitched` con caché en memoria + variación orgánica de pitch/volumen) y `luro_ccg.rs` (`DarkSfx`) para reproducir clips `.wav`/`.ogg` por categoría (hover, drag, place, draw, impactos escalados por daño, shield break, invocación Legendaria/Legión, maná, hechizos, poder de Soberano, fin de turno y fanfarria) con fallback procedural seguro.
- [x] Conectar **música adaptativa en 3 capas** (`start_adaptive_music_stems` + `tick_adaptive` en `AdaptiveAudioDirector`) escalando con el turno y la vida de los Soberanos (`CalmMenu` → `Opening` → `MidBattle` → `ClimaxLowHp`) + cola priorizada no superpuesta de cues de voz de Soberanos (`VoiceCueRequest`) con banner de subtítulos estilizado no intrusivo y soporte de override `.ogg`/`.wav` en `assets/audio/voices/`.

### Fase 6.3 — VFX Cinematográficos, Parallax Foil & Game Feel
- [x] Integrar **sprites de partículas aditivos** (`VfxSpriteAtlas` + `ensure_vfx_sprite_assets` generando PNGs no destructivos en `assets/vfx/`: `vfx_spark.png`, `vfx_smoke.png`, `vfx_rune_ring.png`, `vfx_flash.png`, `vfx_shard.png`) renderizados con quads rotados en `CcgVfxEngine::paint_overlays_with_sprites`.
- [x] Implementar **Hit-Stop (42–60 ms)** en golpes fuertes, rupturas de escudo, muertes e invocaciones Legendarias, **destellos dinámicos de `PointLight` 3D** efímeros (`TempImpactLight3D`) en impactos y **cámara dinámica 3D** con *push-in* suave y zoom de FOV (`44° → 37.5°`) en Legendarias y golpes letales.
- [x] Añadir **Parallax 2.5D** (profundidad UV del retrato + desplazamiento de sombra y orbes frontales) **+ Foil holográfico dual reactivo al cursor** (`paint_foil_shimmer`) en las cartas de la mano y Mulligan.
- [x] Implementar **ruptura de *Shield* en 22 fragmentos de cristal giratorios** (`spawn_shield_shatter`), **sellos rúnicos 3D giratorios** (`pbr://vfx_rune_ring`) bajo cada bestia invocada y VFX diferenciados por arquetipo/habilidad (`seraph`/radiant, `reaper`/shadow, `behemoth`/heavy, `poison`, `death`).

### Fase 6.4 — Bestias 3D Articuladas + Pipeline `.glb` con GPU Skinning
- [x] Actualizar las 5 familias de bestias 3D (`seraph`, `paladin`, `reaper`, `behemoth`, `stalker`) a **mallas multi-parte articuladas de 7 huesos con GPU Skinning** (`SkinnedAsset::procedural_rigged_beast` + `BeastAnimState`), detalles emisivos HDR (ojos, halos solares, armas, núcleos de magma y espinas) y **6 animaciones independientes** (`Idle`, `Summon`, `Windup`, `Strike`, `Hit`, `Death` con colapso antes de despawnear).
- [x] Implementar carga automática de modelos `.glb` riggeados (o estáticos envueltos en rig) desde `assets/models/<card_id>.glb` o `assets/models/<arquetipo>.glb` (`BeastRigLibrary` reutilizable en `crates/luro-editor/src/ccg_beast_rigs.rs`) usando el pipeline de GPU Skinning de `WgpuSceneRenderer` (`upload_skinned_asset`, `update_skin_pose`, `remove_skinned_asset`).
- [x] Integrar **Etapa 2 de producto** sobre la nueva UI profesional en `luro-ccg`: Menú Principal cinematográfico sobre la arena 3D con cámara orbital y vista previa de Soberanos, Constructor de Mazos visual con galería filtrable, curva de energía en barras, validación legal y códigos `LURO1-...` (import/export al portapapeles + guardado `.json`), selector de idioma **ES/EN en vivo** y panel completo de **calidad gráfica (`Ultra`/`Alta`/`Rendimiento`, MSAA 4x, Bloom, SSAO, Sombras), mezclador de audio y accesibilidad (daltonismo, movimiento reducido, subtítulos, modo streamer)**.

### Fase 6.5 — Etapa 3: Multijugador Online 1v1 Autoritativo, Reconexión & Visor de Replays 3D ✅ COMPLETADA
- [x] **Servidor Full-Duplex Push 2P + Salas Privadas & LAN (`luro-net`):** `LiveMatchHost` sobre WebSocket RFC 6455 con empuje simultáneo de `EventsDelta` (proyección antitrampas individual por jugador `P0`/`P1`), unión dinámica de invitados con su propio Soberano/Mazo (`ClientWireMessage::JoinPrivateRoom`), notificaciones de presencia (`OpponentStatus`), transmisión de `SpectatorSnapshot` diferido anti-sniping, broadcast automático de `MatchReplayReady` y descubrimiento LAN UDP (`CcgLanBrowser` en puerto `7779`).
- [x] **Cliente WebSocket No Bloqueante con Reconexión Automática (`AsyncMatchWsClient`):** hilo dedicado con `decode_ws_frame_try` sin bloqueo de render, `Heartbeat` periódico con medición de RTT en milisegundos y reconexión exponencial automática vía `ReconnectPolicy` + recuperación exacta de deltas (`last_confirmed_event_seq`).
- [x] **Arquitectura View-Driven en `luro-ccg` + Lobby Online 1v1 (`🌐 Online 1v1`):** perspectiva 3D dinámica tanto para Host (`P1`) como para Invitado (`P2`), pantalla de creación de sala privada (código `ETRxxxx`, copiar invitación, retraso de espectador, anuncio LAN), unión por IP/LAN como Jugador o Espectador, HUD en vivo de latencia/estado, espera de Mulligan rival y modal de reconexión automática.
- [x] **Visor Interactivo de Replays 3D (`🎬 Replays 3D`):** catálogo de archivos `replays/*.json` con auditoría automática bit a bit (`RuleEngine::replay_from_scratch`), reproducción cinematográfica completa en la arena 3D PBR (bestias, VFX y audio), barra de control (`⏮`/`◀`/`▶`/`⏸`/`▶|`/`⏭`, scrubber, velocidad `0.5x..4x` y cambio de perspectiva `P1 ↔ P2`).

---

## 4. Criterios de Calidad (Definition of Done)

- **Compilación limpia:** `cargo test --workspace` al 100% y **0 warnings** en todos los crates.
- **Rendimiento:** 60+ FPS estables en 1080p/1440p con MSAA 4x + Bloom + 14 bestias 3D + partículas simultáneas.
- **Retrocompatibilidad del motor:** Todo el sistema de frames PNG, VFX aditivos, audio por eventos y carga `.glb` permanece desacoplado de las reglas de Eternum para reutilizarse en futuros juegos de Luro Engine.
