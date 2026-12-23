# Estudio 3D de Luro

[Ver el duelo en 1080p](../examples/world3d/sanctuary/Duelo-Final.mp4) · [Abrir la escena en Windows](../examples/world3d/Editar%20Duelo.cmd) · [Jugar al Santuario](../examples/world3d/Jugar%20Santuario.cmd)

## Estudio audiovisual

[El último guardián en español](../examples/world3d/sanctuary/Guardian-es.mp4) · [Doblaje en inglés](../examples/world3d/sanctuary/Guardian-en.mp4) · [Editar voces, música y montaje](ESTUDIO_AUDIO.md)

## Dirigir una escena

Abre desde la raíz del repositorio con `cargo run --locked -p luro-editor -- examples/world3d/sanctuary/scenes/duel.lscene`. El [guion del duelo](../examples/world3d/sanctuary/direction.json) contiene dos actores, cuatro planos y 19 efectos. La partida vive en otro archivo, `main.lscene`.

1. En **Animador → Cine y video** pulsa **Previsualizar** o mueve el control de tiempo. En **Planos** ajusta el ángulo de visión, sustituye la cámara por la vista actual o marca un corte.
2. Selecciona un actor en la jerarquía y añade una pose en el momento deseado. Escribe el nombre de un clip, modifica XYZ, giro y velocidad. **Suave** cambia la interpolación del movimiento. Cada actor necesita un nombre único.
3. En **Efectos**, coloca un efecto en el foco de cámara. Ajusta su inicio, duración, radio y color. Para un rayo fija también el destino. Pulsa **Ver** para saltar a ese instante. Las coordenadas del efecto se expresan en el mundo. Las pistas de cine son visuales, sin daño sobre los actores.
4. Guarda con **Ctrl+S**. Elige el formato y exporta junto a la escena. El editor sigue disponible durante el render. Cada secuencia puede durar hasta 10 minutos. Se requiere FFmpeg con libx264 y AAC en PATH o en `LURO_FFMPEG`. El MP4 incluye la mezcla estéreo de la línea de tiempo, con voces, música, ambiente y efectos. La exportación excluye la interfaz, los subtítulos del visor y el audio de la partida que quede fuera de esas pistas.

## Video horizontal y vertical

En **Animador → Cine y video → Formato de video** elige una salida o **Ambos**. Las dos versiones usan la misma línea de tiempo y se renderizan en 3D con cámaras independientes. El ajuste de formato solo afecta a la vista previa y a la exportación. No modifica las claves de cámara guardadas.

| Destino | HD | Full HD |
| --- | --- | --- |
| YouTube horizontal · 16:9 | 1280 × 720 | 1920 × 1080 |
| TikTok, Reels y Shorts · 9:16 | 720 × 1280 | 1080 × 1920 |

1. Selecciona **Ver encuadre** y mueve el tiempo. Con **Ambos** puedes alternar las vistas 16:9 y 9:16. Las **Guías** dejan espacio para texto y controles superpuestos. Los márgenes son orientativos y solo aparecen en el visor.
2. En vertical prueba **Automática** para diálogos. Luro estima el espacio que ocupan los actores visibles y mantiene el mismo factor de apertura hasta el corte siguiente. Revisa los movimientos rápidos, los objetos grandes y los efectos cercanos a los bordes. Usa **Todo el ancho** para conservar los extremos de la toma horizontal o **Nativa** si ya diseñaste la cámara para móvil. Pulsa **Volver al visor** para ajustar las claves manualmente.
3. Elige 24, 30 o 60 fps. Pulsa **Exportar MP4** o **Exportar 2 MP4**. El panel muestra las rutas al terminar. La exportación es local y deja la publicación en tus manos.

## Cambiar de personaje

![Siete personajes de Luro](../examples/world3d/personajes.png)

En **Assets → Biblioteca 3D** selecciona una categoría y filtra por nombre. Haz clic en un personaje para cambiar al protagonista de una aventura o arrástralo al visor para crear otro actor. Inspecciona los clips en **Animador → Personaje**. Los modelos incorporados se distribuyen con el motor y se usan mediante `builtin://` seguido del identificador.

| Categoría | Identificadores |
| --- | --- |
| personajes | `kaze`, `sol`, `iris`, `volt`, `brann`, `yoru`, `sage` |
| campamento | `campfire`, `tent`, `well`, `fence`, `sign`, `bench`, `barrel`, `cart` |
| naturaleza | `mushroom`, `cactus`, `lotus`, `oak`, `reed`, `rouge` |
| fantasia | `pagoda`, `lantern`, `torii`, `obelisk`, `pillar`, `brazier`, `altar`, `flag`, `potion`, `coin`, `ore` |
| tecnologia | `drone`, `reactor`, `terminal`, `beacon`, `pad`, `barrier`, `battery` |

Los siete personajes comparten esqueleto y 12 clips. [Ver los movimientos de Kaze](../examples/world3d/sanctuary/Kaze.mp4).

| Acción | Controles predeterminados | Clips |
| --- | --- | --- |
| Desplazamiento | WASD y Shift | Idle, Walk, Run |
| Salto | Espacio | Jump, Land |
| Combo | Pulsaciones de F | Slash, Backslash, Finisher |
| Defensa | V y C | Guard, Dodge |
| Reacción al daño | Automática | Hit, Death |

### Habilidades en tercera persona

| Tecla | Habilidad | Efecto en partida | Recarga |
| --- | --- | --- | --- |
| R | Nova | 36 de daño en 5,2 m y 1,25 s de aturdimiento | 4 s |
| Z | Rayo | 27 de daño y 0,55 s de aturdimiento a los tres enemigos más cercanos en 14 m | 3 s |
| X | Escudo | 1,8 s de invulnerabilidad mientras te mueves | 7 s |

Las dos habilidades ofensivas reutilizan el movimiento de remate. Los enemigos se identifican por la etiqueta `Enemy`. Sin objetivos, el rayo se proyecta hacia delante. Los ataques y la esquiva también generan efectos en tiempo real.

## Flujo de trabajo por MCP

Los ejemplos muestran los argumentos de cada herramienta. Las rutas se resuelven desde la raíz del repositorio si el servidor se inicia allí. Usa otro nombre de proyecto o video si ya existe.

### 1. Crear una aventura

Las aventuras creadas desde MCP usan a Kaze si omites `character`. En modo FPS se omite siempre ese parámetro. Llama a `luro_library_3d` con `{"query":"personajes"}`. Para ver el terreno llama a `luro_preview_3d` con los siguientes argumentos, omitiendo `project_dir`. Para guardarlo utiliza `luro_create_game_3d` con todos ellos.

```json
{"prompt":"Una aventura en el bosque","gameplay":"adventure","seed":79,"character":"iris","project_dir":"bosque_iris"}
```

Para colocar una hoguera con `luro_place_model_3d` usa la ruta de escena devuelta por la creación del proyecto.

```json
{"scene_path":"bosque_iris/scenes/main.lscene","mesh_uri":"builtin://campfire","name":"Hoguera","points":[[3,2]]}
```

### 2. Revisar y probar

Con `luro_set_character_3d` usa `{"scene_path":"bosque_iris/scenes/main.lscene","mesh_uri":"builtin://sol","preview":true}` para inspeccionar el cambio. Quita `preview` para aplicarlo. Con `luro_preview_animation_3d` usa `{"scene_path":"bosque_iris/scenes/main.lscene","clip":"Run","frames":4,"view":"side"}`.

`luro_playtest_3d` simula a 60 Hz. Admite de uno a doce pasos, de 1 a 180 fotogramas por paso y hasta cuatro capturas. Cada paso indica todas las teclas sostenidas. El informe devuelve las poses, los efectos activos, las bajas y los segundos de recarga en el orden nova, rayo y escudo.

```json
{
  "scene_path": "examples/world3d/sanctuary/scenes/main.lscene",
  "steps": [
    {
      "frames": 18,
      "hold": [
        "shield"
      ],
      "capture": true
    },
    {
      "frames": 12,
      "hold": [
        "nova"
      ],
      "capture": true
    },
    {
      "frames": 20
    },
    {
      "frames": 6,
      "hold": [
        "lightning"
      ],
      "capture": true
    }
  ]
}
```

### 3. Dirigir y exportar

Para revisar el duelo guardado llama a `luro_direct_3d` con el siguiente argumento.

```json
{"scene_path":"examples/world3d/sanctuary/scenes/duel.lscene","times":[1.5,4.78,5.78,7.33,8.1]}
```

Para modificarlo, copia [direction.json](../examples/world3d/sanctuary/direction.json) como argumentos de la misma herramienta, activa `preview:true` y añade `times` con hasta seis instantes en segundos. Cuando estés conforme, envía la pista completa con `preview:false`. Incluir `cameras` reemplaza la secuencia y descarta las pistas omitidas. Cada corte debe coincidir con una clave de cámara. Las posiciones usan metros, Y hacia arriba y ángulos en grados.

Los efectos admitidos son `slash`, `impact`, `lightning`, `nova`, `shield`, `dash` y `charge`. Cada entrada incluye `time`, `duration`, `kind` y `origin`. Puedes añadir `target`, `radius` y `color` RGB. Por último usa `luro_export_video`.

```json
{"scene_path":"examples/world3d/sanctuary/scenes/duel.lscene","output_path":"mi-duelo.mp4","width":1920,"height":1080,"fps":30}
```

### 4. Reutilizar modelos propios

Para personalizar un personaje, pide `{"op":"recipe","id":"iris"}` a `luro_library_3d`. Edita las piezas conservando `rig` y `bone`. Añade `project_dir` y envía la receta a `luro_model_3d`. Blender solo hace falta para regenerar el modelo. El [original editable de Kaze](../examples/world3d/sanctuary/art/blender/Kaze_17e18b770ef8.blend) ya incluye su esqueleto.

Con `luro_library_3d` ejecuta cada una de estas llamadas por separado. El segundo proyecto debe existir.

```json
{"op":"save","id":"kaze_v1","project_dir":"examples/world3d/sanctuary","mesh_uri":"assets/models/Kaze_17e18b770ef8.glb"}
```

```json
{"op":"install","id":"kaze_v1","project_dir":"bosque_iris"}
```

La copia mantiene el aspecto original hasta que la edites. Usa la URI devuelta en `luro_set_character_3d`. La biblioteca personal guarda copias en `.luro/vault/models`. Para compartirla entre distintas carpetas de trabajo, configura `LURO_MODEL_LIBRARY` con la misma ruta absoluta en el editor y el servidor. Repetir una copia idéntica es seguro. Si el contenido cambia, elige otro identificador.
