# La tercera luz

[![La tercera luz, un corto de Luro](portada.jpg)](La-tercera-luz.mp4)

[Horizontal 16:9](La-tercera-luz.mp4) · [Vertical 9:16](La-tercera-luz-vertical.mp4) · [Versión ligera](La-tercera-luz-720p.mp4) · [Subtítulos en español](La-tercera-luz.srt)

Dos destellos cortos y uno largo. Hace un año que Iris desapareció y Kaze acaba de reconocer su señal. Para seguirla necesita la ayuda del hombre que cerró la puerta.

El corto dura cinco minutos a 24 fotogramas por segundo. Las versiones incluyen audio estéreo en español, subtítulos opcionales y cinco capítulos. Si tu reproductor muestra los subtítulos dos veces, desactiva la carga del archivo SRT externo.

## Abrir una escena

En Windows abre la carpeta del capítulo y haz doble clic en `Editar.cmd`. En Luro puedes ajustar cámaras, personajes, efectos y sonido. Cada capítulo tiene su propia línea de tiempo de 60 segundos. Por ejemplo, el segundo 29 del cuarto capítulo corresponde a 03:29 en la película.

| Inicio | Capítulo | Escena de Luro | Argumentos MCP |
| --- | --- | --- | --- |
| 00:00 | [Los golpes en la puerta](01/Editar.cmd) | [Santuario](../scenes/luz-1.lscene) | [Dirección](01/direccion.json) · [Sonido](01/sonido.json) |
| 01:00 | [El pozo sin fondo](02/Editar.cmd) | [Desierto](../scenes/luz-2.lscene) | [Dirección](02/direccion.json) · [Sonido](02/sonido.json) |
| 02:00 | [La voz bajo el hielo](03/Editar.cmd) | [Montaña](../scenes/luz-3.lscene) | [Dirección](03/direccion.json) · [Sonido](03/sonido.json) |
| 03:00 | [El tercer golpe](04/Editar.cmd) | [Torre](../scenes/luz-4.lscene) | [Dirección](04/direccion.json) · [Sonido](04/sonido.json) |
| 04:00 | [Al otro lado](05/Editar.cmd) | [Río](../scenes/luz-5.lscene) | [Dirección](05/direccion.json) · [Sonido](05/sonido.json) |

Los archivos de escena guardan las voces sintetizadas localmente y la sincronización facial. Para abrir el primer capítulo desde la raíz del repositorio usa el siguiente comando.

```powershell
cargo run --locked -p luro-editor -- examples/world3d/sanctuary/scenes/luz-1.lscene --studio
```

## Modificar y volver a exportar

Guarda tus cambios en el editor. También puedes enviar el contenido de `direccion.json` a `luro_direct_3d` y el de `sonido.json` a `luro_score_3d` desde la raíz del repositorio. Los JSON son una copia del montaje original. Volver a aplicarlos sustituye los ajustes manuales de esas pistas. Para generar voces nuevas consulta la [guía del estudio](../../../../docs/ESTUDIO_AUDIO.md).

El render de cada capítulo se hace con `luro_export_video`. La mezcla adicional de cuerdas, percusión y campanas se genera en [montaje.py](montaje.py). Los tiempos de las campanas están en la función `score`. Si mueves los destellos en Luro, ajusta también esos tiempos. FFmpeg reúne las escenas e incorpora la [cabecera animada](titulo.ass), los fundidos, los capítulos y los subtítulos.

Para regenerar el MP4 Full HD y el SRT desde la raíz, usa Python 3.10 o superior con NumPy, FFmpeg con libass y el binario MCP de depuración. Guarda una copia si quieres conservar la exportación anterior.

```powershell
cargo build --locked -p luro-mcp
.luro/voices/env/Scripts/python.exe examples/world3d/sanctuary/La-tercera-luz/montaje.py
```

Para crear la versión vertical de cinco minutos ejecuta el montaje con `--vertical`. Genera un MP4 de 1080 × 1920 con una cabecera específica y su propio archivo SRT. Conserva el montaje horizontal. Las cachés de los dos formatos son independientes.

```powershell
.luro/voices/env/Scripts/python.exe examples/world3d/sanctuary/La-tercera-luz/montaje.py --vertical
```

La opción `--cache` reutiliza los vídeos de `target/tl`. Úsala solo si no has cambiado las escenas desde el último render. Para regenerar también la versión ligera, ejecuta después el siguiente comando sobre una ruta de salida disponible.

```powershell
ffmpeg -v error -xerror -i examples/world3d/sanctuary/La-tercera-luz/La-tercera-luz.mp4 -map 0:v:0 -map 0:a:0 -map 0:s:0 -map_chapters 0 -vf scale=1280:720 -c:v libx264 -crf 22 -maxrate 2200k -bufsize 4M -preset veryfast -threads 6 -c:a aac -b:a 128k -c:s copy -disposition:s:0 0 -movflags +faststart -n examples/world3d/sanctuary/La-tercera-luz/La-tercera-luz-720p.mp4
```
